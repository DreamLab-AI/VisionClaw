use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use log::{debug, error, info, warn};

use crate::app_state::AppState;
use crate::utils::validation::rate_limit::{create_rate_limit_response, extract_client_id};

use super::types::{SocketFlowServer, WEBSOCKET_RATE_LIMITER};

const PUBLIC_WS_PROTOCOLS: &[&str] = &["visionclaw", "permessage-deflate"];

/// Check whether insecure defaults are allowed.
///
/// Per ADR-06 §D1 + resolution T2, this is a compile-time gate:
/// - In `debug_assertions` or `--features dev-auth` builds, it returns `true`
///   if the `ALLOW_INSECURE_DEFAULTS` env var is set.
/// - In release builds (no `dev-auth` feature), the function is a const-`false`
///   stub and the env-var read does not appear in the binary. There is no
///   `APP_ENV`/`RUST_ENV` runtime production guard because there is no path
///   by which `true` can be returned outside a dev build.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
fn is_insecure_defaults_allowed() -> bool {
    if std::env::var("ALLOW_INSECURE_DEFAULTS").is_err() {
        return false;
    }
    warn!(
        "SECURITY: ALLOW_INSECURE_DEFAULTS honoured — dev build only. \
         Release binaries cannot reach this branch."
    );
    true
}

/// Release-build stub: insecure defaults are never honoured.
#[cfg(not(any(debug_assertions, feature = "dev-auth")))]
#[inline(always)]
fn is_insecure_defaults_allowed() -> bool {
    false
}

/// The URL a signed `/wss` upgrade must name: the same reconstruction REST
/// NIP-98 uses, so a proxy that sends both `Forwarded` and `X-Forwarded-*`
/// cannot make the two paths disagree (estate register ER-25). The edge must
/// remove client-supplied forwarding headers before setting its own.
fn signed_upgrade_url(req: &HttpRequest) -> String {
    crate::utils::auth::nip98_request_url(req)
}

/// HTTP upgrade handler for WebSocket connections at `/wss`.
pub async fn socket_flow_handler(
    req: HttpRequest,
    stream: web::Payload,
    app_state_data: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    let client_ip = extract_client_id(&req);

    if !WEBSOCKET_RATE_LIMITER.is_allowed(&client_ip) {
        warn!("WebSocket rate limit exceeded for client: {}", client_ip);
        return create_rate_limit_response(&client_ip, &WEBSOCKET_RATE_LIMITER);
    }

    let insecure_allowed = is_insecure_defaults_allowed();

    // SECURITY: Validate Origin header to prevent cross-site WebSocket hijacking.
    // The broadened localhost allowlist is gated behind the dev-auth compile flag
    // (ADR-06 §D1). Release builds use the restrictive single-origin default unless
    // CORS_ALLOWED_ORIGINS is explicitly configured.
    if let Some(origin_header) = req.headers().get("Origin") {
        let origin = origin_header.to_str().unwrap_or("");
        let allowed_origins = std::env::var("CORS_ALLOWED_ORIGINS").unwrap_or_else(|_| {
            #[cfg(any(debug_assertions, feature = "dev-auth"))]
            {
                if insecure_allowed {
                    return "http://localhost:3000,http://localhost:3001,https://localhost:3001,http://127.0.0.1:3000,https://127.0.0.1:3001,http://localhost:5173,https://localhost:5173".to_string();
                }
            }
            "http://localhost:3000".to_string()
        });

        // Check explicit allow-list first
        let is_allowed = allowed_origins
            .split(',')
            .map(|s| s.trim())
            .any(|allowed| allowed == origin);

        // Also allow same-host origins: if the Origin hostname matches the Host header,
        // this is a same-origin request proxied through nginx and should be permitted.
        // Nginx may strip the port from Host ($host), so we compare hostnames only.
        let is_same_host = if !is_allowed {
            if let Some(host_header) = req
                .headers()
                .get("Host")
                .or_else(|| req.headers().get("X-Forwarded-Host"))
            {
                let host = host_header.to_str().unwrap_or("");
                // Extract host from origin URL (strip scheme)
                let origin_host = origin
                    .strip_prefix("http://")
                    .or_else(|| origin.strip_prefix("https://"))
                    .unwrap_or("");
                // Strip port from both for comparison (nginx $host strips port)
                let host_no_port = host.split(':').next().unwrap_or("");
                let origin_no_port = origin_host.split(':').next().unwrap_or("");
                !host_no_port.is_empty()
                    && !origin_no_port.is_empty()
                    && origin_no_port == host_no_port
            } else {
                false
            }
        } else {
            false
        };

        if !is_allowed && !is_same_host {
            warn!(
                "WebSocket connection rejected - invalid origin: {} (allowed: {})",
                origin, allowed_origins
            );
            return Ok(HttpResponse::Forbidden().body(format!(
                "Origin '{}' not allowed for WebSocket connections",
                origin
            )));
        }
    } else {
        // No Origin header. Release builds reject; dev builds may permit when
        // ALLOW_INSECURE_DEFAULTS is set (compile-gated via `insecure_allowed`).
        #[cfg(any(debug_assertions, feature = "dev-auth"))]
        let allow_missing_origin = insecure_allowed;
        #[cfg(not(any(debug_assertions, feature = "dev-auth")))]
        let allow_missing_origin = {
            let _ = insecure_allowed;
            false
        };
        if !allow_missing_origin {
            warn!(
                "WebSocket connection rejected - missing Origin header from {}",
                client_ip
            );
            return Ok(
                HttpResponse::BadRequest().body("Origin header required for WebSocket connections")
            );
        }
    }

    // VCX-01: every upgrade carrier (signed subprotocol, `Authorization:
    // Bearer`, and `?token=` in dev builds only) yields one credential, and
    // the one shared check in `ws_auth` verifies it and resolves the caller's
    // role exactly as REST does. A malformed signed subprotocol is refused,
    // never ignored.
    let credential = match super::ws_auth::upgrade_credential(&req) {
        Ok(found) => found,
        Err(_) => {
            return Ok(HttpResponse::Unauthorized().body("Invalid signed WebSocket protocol"))
        }
    };
    #[cfg(not(any(debug_assertions, feature = "dev-auth")))]
    {
        if req.query_string().contains("token=") {
            warn!(
                "SECURITY: Ignoring ?token= query-string auth from {} — ADR-2058 requires \
                 the Authorization header in release builds",
                client_ip
            );
        }
    }
    let mut identity: Option<super::ws_auth::WsIdentity> = None;
    match credential {
        Some((carrier, credential)) => {
            #[cfg(any(debug_assertions, feature = "dev-auth"))]
            if carrier == super::ws_auth::WsCarrier::QueryToken {
                warn!(
                    "SECURITY: WebSocket client {} authenticating via ?token= query string — \
                     dev-only path (ADR-2058), tokens in URLs leak to access logs and Referer \
                     headers. Use the Authorization header.",
                    client_ip
                );
            }
            let url = signed_upgrade_url(&req);
            match super::ws_auth::verify(
                app_state_data.nostr_service.as_ref().map(|n| n.get_ref()),
                &credential,
                &url,
            )
            .await
            {
                Ok(verified) => {
                    debug!(
                        "WebSocket {:?} credential verified for client {}",
                        carrier, client_ip
                    );
                    identity = Some(verified);
                }
                Err(e) => {
                    // A signed upgrade that fails is always refused. A failed
                    // session token may fall back to an anonymous socket only
                    // in a dev build with ALLOW_INSECURE_DEFAULTS.
                    let signed = matches!(credential, super::ws_auth::WsCredential::Nip98(_));
                    if signed || !insecure_allowed {
                        warn!(
                            "SECURITY: Rejecting WebSocket connection from {} — {:?} {}",
                            client_ip, carrier, e
                        );
                        let body = match (signed, &e) {
                            (true, _) => "Invalid or replayed WebSocket signature",
                            (false, super::ws_auth::WsAuthError::Unavailable) => {
                                "Authentication service unavailable"
                            }
                            (false, _) => "Invalid or expired authentication token",
                        };
                        return Ok(HttpResponse::Unauthorized().body(body));
                    }
                    warn!(
                        "SECURITY: WebSocket credential from {} refused ({}) but \
                         ALLOW_INSECURE_DEFAULTS is set — allowing an anonymous connection (dev build)",
                        client_ip, e
                    );
                }
            }
        }
        None => {
            if !insecure_allowed {
                warn!(
                    "SECURITY: Rejecting unauthenticated WebSocket connection on /wss from {}",
                    client_ip
                );
                return Ok(HttpResponse::Unauthorized()
                    .body("Authentication required for WebSocket connections"));
            }
            warn!(
                "SECURITY: Unauthenticated WebSocket connection on /wss from {} \
                 (ALLOW_INSECURE_DEFAULTS set, dev build)",
                client_ip
            );
        }
    }

    let app_state_arc = app_state_data.into_inner();

    let client_manager_addr = app_state_arc.client_manager_addr.clone();

    use crate::actors::messages::GetSettingByPath;
    let settings_addr = app_state_arc.settings_addr.clone();

    let debug_enabled = match settings_addr
        .send(GetSettingByPath {
            path: "system.debug.enabled".to_string(),
        })
        .await
    {
        Ok(Ok(value)) => value.as_bool().unwrap_or(false),
        _ => false,
    };
    let debug_websocket = match settings_addr
        .send(GetSettingByPath {
            path: "system.debug.enable_websocket_debug".to_string(),
        })
        .await
    {
        Ok(Ok(value)) => value.as_bool().unwrap_or(false),
        _ => false,
    };
    let should_debug = debug_enabled && debug_websocket;

    if should_debug {
        debug!("WebSocket connection attempt from {:?}", req.peer_addr());
    }

    if !req.headers().contains_key("Upgrade") {
        return Ok(HttpResponse::BadRequest().body("WebSocket upgrade required"));
    }

    let is_reconnection = req
        .headers()
        .get("X-Client-Session")
        .and_then(|h| h.to_str().ok())
        .is_some();

    let mut ws_server = SocketFlowServer::new(
        app_state_arc.clone(),
        client_manager_addr,
        client_ip.clone(),
    );

    // system.websocket.heartbeat{Interval,Timeout}, read per connection so a
    // settings reload applies to the next socket without a restart.
    let heartbeat_config = match app_state_arc
        .settings_addr
        .send(crate::actors::messages::GetSettings)
        .await
    {
        Ok(Ok(settings)) => {
            super::heartbeat::HeartbeatConfig::from_settings(&settings.system.websocket)
        }
        _ => {
            warn!("[WebSocket] settings unavailable; using default heartbeat timings");
            super::heartbeat::HeartbeatConfig::default()
        }
    };
    ws_server.heartbeat =
        super::heartbeat::Heartbeat::new(heartbeat_config, std::time::Instant::now());
    ws_server.transport = req
        .conn_data::<super::transport::ConnTransport>()
        .map(|t| t.closer());

    ws_server.is_reconnection = is_reconnection;
    if let Some(id) = identity {
        ws_server.pubkey = Some(id.pubkey);
        ws_server.is_power_user = id.is_power_user;
        ws_server.access = id.access;
    }

    // ADR-142 hardening: decide dev-token eligibility ONCE, here, through the
    // same request-level gate the REST paths use (peer address plus any
    // forwarded client address). Only compiled in dev/dev-auth builds; stays
    // `false` otherwise.
    #[cfg(any(debug_assertions, feature = "dev-auth"))]
    {
        ws_server.dev_bypass_ok = crate::utils::auth::dev_bypass_permitted(&req);
    }

    // Store HTTP-equivalent URL for NIP-98 WS auth validation
    ws_server.connection_url = crate::utils::auth::nip98_request_url(&req);

    // Restore .protocols() for WebSocket subprotocol negotiation.
    // Even though permessage-deflate is technically an extension not a subprotocol,
    // removing this broke WebSocket connections through cloudflared/nginx proxy chains
    // that expect the server to echo back the Sec-WebSocket-Protocol header.
    match ws::WsResponseBuilder::new(ws_server, &req, stream)
        .protocols(PUBLIC_WS_PROTOCOLS)
        .start()
    {
        Ok(response) => {
            info!("[WebSocket] Client {} connected successfully", client_ip);
            Ok(response)
        }
        Err(e) => {
            error!(
                "[WebSocket] Failed to start WebSocket for client {}: {}",
                client_ip, e
            );
            Err(e)
        }
    }
}

#[cfg(test)]
mod signed_upgrade_tests {
    use super::*;

    #[test]
    fn external_proxy_url_and_encoded_query_match_browser_http_upgrade() {
        let req = actix_web::test::TestRequest::get()
            .uri("/wss?room=a%2Fb")
            .insert_header(("Host", "internal:3001"))
            .insert_header(("Forwarded", "proto=https;host=public.example"))
            .to_http_request();
        assert_eq!(
            signed_upgrade_url(&req),
            "https://public.example/wss?room=a%2Fb"
        );
        assert_eq!(req.method(), actix_web::http::Method::GET);
    }

    #[test]
    fn handshake_never_echoes_authentication_protocol() {
        let req = actix_web::test::TestRequest::get()
            .insert_header(("Upgrade", "websocket"))
            .insert_header(("Connection", "upgrade"))
            .insert_header(("Sec-WebSocket-Version", "13"))
            .insert_header(("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="))
            .insert_header(("Sec-WebSocket-Protocol", "nostr.secret-event, visionclaw"))
            .to_http_request();
        let response = ws::handshake_with_protocols(&req, PUBLIC_WS_PROTOCOLS)
            .unwrap()
            .finish();
        assert_eq!(
            response.headers().get("Sec-WebSocket-Protocol").unwrap(),
            "visionclaw"
        );
        assert!(!format!("{:?}", response.headers()).contains("secret-event"));
    }

    #[test]
    fn upgrade_and_rest_agree_when_a_proxy_sends_both_header_families() {
        let req = actix_web::test::TestRequest::get()
            .uri("/wss?x=1")
            .insert_header(("Host", "internal:3001"))
            .insert_header(("Forwarded", "proto=http;host=stale.internal"))
            .insert_header(("X-Forwarded-Proto", "https"))
            .insert_header(("X-Forwarded-Host", "public.example:3001"))
            .to_http_request();
        assert_eq!(
            signed_upgrade_url(&req),
            crate::utils::auth::nip98_request_url(&req)
        );
        assert_eq!(
            signed_upgrade_url(&req),
            "https://public.example:3001/wss?x=1"
        );
    }

    #[test]
    fn direct_upgrade_uses_http_scheme_and_host() {
        let req = actix_web::test::TestRequest::get()
            .uri("/wss")
            .insert_header(("Host", "localhost:8080"))
            .to_http_request();
        assert_eq!(signed_upgrade_url(&req), "http://localhost:8080/wss");
    }
}
