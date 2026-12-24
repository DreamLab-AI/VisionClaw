use actix_web::{web, HttpRequest, HttpResponse};
use log::{debug, error, info, warn};

use crate::app_state::AppState;
use crate::utils::validation::rate_limit::extract_client_id;

use super::types::SocketFlowServer;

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
pub(crate) fn is_insecure_defaults_allowed() -> bool {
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
pub(crate) fn is_insecure_defaults_allowed() -> bool {
    false
}

/// HTTP upgrade handler for WebSocket connections at `/wss`.
pub async fn socket_flow_handler(
    req: HttpRequest,
    stream: web::Payload,
    app_state_data: web::Data<AppState>,
    rooms: Option<web::Data<crate::handlers::presence_handler::PresenceHandlerState>>,
) -> Result<HttpResponse, actix_web::Error> {
    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(
        &req,
        app_state_data.nostr_service.as_ref().map(|n| n.get_ref()),
    )
    .await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };
    let client_ip = extract_client_id(&req);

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
    ws_server.standing = admission.standing();
    ws_server.desk = super::desk_seat::DeskLink::new(rooms);
    if let Some(id) = admission.identity.clone() {
        ws_server.desk.signed_in_as(Some(&id.pubkey));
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

    match admission.start(ws_server, &req, stream) {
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
    use actix_web_actors::ws;

    #[test]
    fn handshake_never_echoes_authentication_protocol() {
        let req = actix_web::test::TestRequest::get()
            .insert_header(("Upgrade", "websocket"))
            .insert_header(("Connection", "upgrade"))
            .insert_header(("Sec-WebSocket-Version", "13"))
            .insert_header(("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="))
            .insert_header(("Sec-WebSocket-Protocol", "nostr.secret-event, visionclaw"))
            .to_http_request();
        let response = ws::handshake_with_protocols(&req, &["visionclaw", "permessage-deflate"])
            .unwrap()
            .finish();
        assert_eq!(
            response.headers().get("Sec-WebSocket-Protocol").unwrap(),
            "visionclaw"
        );
        assert!(!format!("{:?}", response.headers()).contains("secret-event"));
    }
}
