use crate::app_state::AppState;
use crate::config::feature_access::FeatureAccess;
use crate::middleware::{get_authenticated_user, RequireAuth};
use crate::models::protected_settings::ApiKeys;
use crate::services::nostr_service::{AuthEvent, NostrError, NostrService};
use crate::{error_json, not_found, ok_json};
use actix_web::{web, HttpRequest, HttpResponse};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthResponse {
    pub user: UserResponseDTO,
    pub token: String,
    pub expires_at: i64,
    pub features: Vec<String>,
}

// Data transfer object for user response that matches client expectations
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserResponseDTO {
    pub pubkey: String,
    pub npub: Option<String>,
    pub is_power_user: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResponse {
    pub valid: bool,
    pub user: Option<UserResponseDTO>,
    pub features: Vec<String>,
}

/// The longest provider key that is stored.
const MAX_API_KEY_BYTES: usize = 1024;

/// The largest body of a request that saves provider keys.
const MAX_API_KEYS_BODY: usize = 8 * 1024;

/// JSON extraction for a body that holds a key, a token or a password. A refusal for the body's
/// shape says nothing of what was in it: the parser's own message quotes the value it met.
pub(crate) fn secret_json() -> web::JsonConfig {
    web::JsonConfig::default().error_handler(|refused, _| {
        let status = actix_web::ResponseError::status_code(&refused);
        let answer =
            HttpResponse::build(status).json(json!({ "error": "The body is not a valid request" }));
        actix_web::error::InternalError::from_response("invalid request body", answer).into()
    })
}

/// Whether `value` can be a provider key: printable ASCII without spaces, which is what can
/// travel in an HTTP header. An empty value clears the stored key.
fn may_be_a_key(value: &str) -> bool {
    value.len() <= MAX_API_KEY_BYTES && value.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeysRequest {
    pub perplexity: Option<String>,
    pub openai: Option<String>,
    pub ragflow: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidateRequest {
    pub pubkey: String,
    pub token: String,
}

pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/auth/nostr")
            .app_data(secret_json())
            .route("", web::post().to(login))
            .route("", web::delete().to(logout))
            .route("/verify", web::post().to(verify))
            .route("/refresh", web::post().to(refresh))
            .service(
                web::resource("/api-keys")
                    .app_data(secret_json().limit(MAX_API_KEYS_BODY))
                    .wrap(RequireAuth::authenticated())
                    .route(web::post().to(update_api_keys))
                    .route(web::get().to(get_api_keys)),
            )
            // ADR-2205: public under `/api/auth` (it must be reachable to
            // create a session) but self-verifying, with the body bound.
            .route("/session-key", web::post().to(bind_session_key))
            .route("/session-key", web::delete().to(revoke_session_key))
            .route("/power-user-status", web::get().to(check_power_user_status))
            .route("/features", web::get().to(get_available_features))
            .route("/features/{feature}", web::get().to(check_feature_access)),
    );
}

/// Bind a browser session key (ADR-2205). The NIP-98 token must be signed by the
/// user's real signer and carry the body's `payload` hash, so a captured token
/// cannot bind a different key; a session key cannot bind another.
async fn bind_session_key(
    req: HttpRequest,
    body: web::Bytes,
    nostr_service: web::Data<NostrService>,
) -> Result<HttpResponse, actix_web::Error> {
    let Some(auth) = req
        .headers()
        .get("Authorization")
        .and_then(|h| h.to_str().ok())
        .filter(|h| h.starts_with("Nostr "))
    else {
        return Ok(HttpResponse::Unauthorized().body("NIP-98 authorization required"));
    };
    let Ok(body) = std::str::from_utf8(&body) else {
        return Ok(HttpResponse::BadRequest().body("body must be UTF-8 JSON"));
    };
    let url = crate::utils::auth::nip98_request_url(&req);
    match nostr_service.bind_session_key(auth, &url, body).await {
        // Flat body (no StandardResponse envelope): `{sessionPubkey, principal, expiresAt}`.
        Ok(grant) => Ok(HttpResponse::Ok().json(grant)),
        Err(NostrError::SessionKeyScope(_)) => Ok(crate::utils::auth::session_key_scope_response()),
        Err(NostrError::SessionKeyNotAdmitted) => Ok(HttpResponse::Forbidden().json(json!({
            "error": "this account may not bind a session key",
            "code": "session_key_not_admitted",
        }))),
        Err(NostrError::SessionKeyRateLimited) => Ok(HttpResponse::TooManyRequests()
            .insert_header(("Retry-After", "60"))
            .json(json!({ "error": "too many session key binds" }))),
        Err(NostrError::SessionKeyBind(message)) => {
            Ok(HttpResponse::BadRequest().json(json!({ "error": message })))
        }
        Err(e) => Ok(HttpResponse::Unauthorized().body(format!("NIP-98 auth failed: {e}"))),
    }
}

/// Revoke bindings (ADR-2205). Signed by the session key itself (drops that
/// key) or by the principal (drops all of its keys).
async fn revoke_session_key(
    req: HttpRequest,
    nostr_service: web::Data<NostrService>,
) -> Result<HttpResponse, actix_web::Error> {
    let Some(auth) = req
        .headers()
        .get("Authorization")
        .and_then(|h| h.to_str().ok())
        .filter(|h| h.starts_with("Nostr "))
    else {
        return Ok(HttpResponse::Unauthorized().body("NIP-98 authorization required"));
    };
    let url = crate::utils::auth::nip98_request_url(&req);
    match nostr_service.revoke_session_key(auth, &url).await {
        Ok(revoked) => Ok(HttpResponse::Ok().json(json!({ "revoked": revoked }))),
        Err(NostrError::SessionKeyExpired) => {
            Ok(crate::utils::auth::session_key_expired_response())
        }
        Err(e) => Ok(HttpResponse::Unauthorized().body(format!("NIP-98 auth failed: {e}"))),
    }
}

/// The identity a public `/api/auth/nostr` read acts for: the signer of a NIP-98
/// token (a session key resolves to its owner, ADR-2205), or the owner of a live
/// legacy session.
#[allow(clippy::result_large_err)] // same shape as `caller_pubkey` below
async fn request_identity(
    req: &HttpRequest,
    nostr_service: &NostrService,
) -> Result<String, HttpResponse> {
    if let Some(auth) = req
        .headers()
        .get("Authorization")
        .and_then(|h| h.to_str().ok())
        .filter(|h| h.starts_with("Nostr "))
    {
        let url = crate::utils::auth::nip98_request_url(req);
        return match nostr_service
            .verify_nip98_auth(auth, &url, req.method().as_str(), None)
            .await
        {
            Ok(user) => Ok(user.pubkey),
            Err(NostrError::SessionKeyExpired) => {
                Err(crate::utils::auth::session_key_expired_response())
            }
            Err(e) => Err(HttpResponse::Unauthorized().body(format!("NIP-98 auth failed: {e}"))),
        };
    }
    match crate::utils::auth::session_user(req, nostr_service).await {
        Some(user) => Ok(user.pubkey),
        None => Err(HttpResponse::Unauthorized().body("Authentication required")),
    }
}

async fn check_power_user_status(
    req: HttpRequest,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
) -> Result<HttpResponse, actix_web::Error> {
    let pubkey = match request_identity(&req, &nostr_service).await {
        Ok(pubkey) => pubkey,
        Err(response) => return Ok(response),
    };
    let pubkey = pubkey.as_str();

    ok_json!(json!({
        "is_power_user": feature_access.is_power_user(pubkey)
    }))
}

async fn get_available_features(
    req: HttpRequest,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
) -> Result<HttpResponse, actix_web::Error> {
    let pubkey = match request_identity(&req, &nostr_service).await {
        Ok(pubkey) => pubkey,
        Err(response) => return Ok(response),
    };
    let pubkey = pubkey.as_str();

    let features = feature_access.get_available_features(pubkey);
    ok_json!(json!({
        "features": features
    }))
}

async fn check_feature_access(
    req: HttpRequest,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
    feature: web::Path<String>,
) -> Result<HttpResponse, actix_web::Error> {
    let pubkey = match request_identity(&req, &nostr_service).await {
        Ok(pubkey) => pubkey,
        Err(response) => return Ok(response),
    };
    let pubkey = pubkey.as_str();

    ok_json!(json!({
        "has_access": feature_access.has_feature_access(pubkey, &feature)
    }))
}

async fn login(
    req: HttpRequest,
    event: web::Json<AuthEvent>,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
) -> Result<HttpResponse, actix_web::Error> {
    let url = crate::utils::auth::nip98_request_url(&req);
    match nostr_service
        .verify_auth_event(event.into_inner(), &url)
        .await
    {
        Ok(user) => {
            let token = user.session_token.clone().unwrap_or_default();
            let expires_at = user.last_seen
                + std::env::var("AUTH_TOKEN_EXPIRY")
                    .unwrap_or_else(|_| "3600".to_string())
                    .parse::<i64>()
                    .unwrap_or(3600);

            let features = feature_access.get_available_features(&user.pubkey);

            let user_dto = UserResponseDTO {
                pubkey: user.pubkey.clone(),
                npub: Some(user.npub.clone()),
                is_power_user: user.is_power_user,
            };

            ok_json!(AuthResponse {
                user: user_dto,
                token,
                expires_at,
                features,
            })
        }
        Err(NostrError::InvalidEvent(why)) => {
            log::warn!("login refused: {why}");
            Ok(HttpResponse::Unauthorized().json(json!({
                "error": "Invalid login event"
            })))
        }
        Err(e) => error_json!("Authentication error: {}", e),
    }
}

async fn logout(
    req: web::Json<ValidateRequest>,
    nostr_service: web::Data<NostrService>,
) -> Result<HttpResponse, actix_web::Error> {
    if !nostr_service
        .validate_session(&req.pubkey, &req.token)
        .await
    {
        return Ok(HttpResponse::Unauthorized().json(json!({
            "error": "Invalid session"
        })));
    }

    match nostr_service.logout(&req.pubkey).await {
        Ok(_) => ok_json!(json!({
            "message": "Logged out successfully"
        })),
        Err(e) => error_json!("Logout error: {}", e),
    }
}

async fn verify(
    req: web::Json<ValidateRequest>,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
) -> Result<HttpResponse, actix_web::Error> {
    let is_valid = nostr_service
        .validate_session(&req.pubkey, &req.token)
        .await;
    let user = if is_valid {
        nostr_service
            .get_user(&req.pubkey)
            .await
            .map(|u| UserResponseDTO {
                pubkey: u.pubkey,
                npub: Some(u.npub),
                is_power_user: u.is_power_user,
            })
    } else {
        None
    };

    let features = if is_valid {
        feature_access.get_available_features(&req.pubkey)
    } else {
        Vec::new()
    };

    ok_json!(VerifyResponse {
        valid: is_valid,
        user,
        features,
    })
}

async fn refresh(
    req: web::Json<ValidateRequest>,
    nostr_service: web::Data<NostrService>,
    feature_access: web::Data<FeatureAccess>,
) -> Result<HttpResponse, actix_web::Error> {
    if !nostr_service
        .validate_session(&req.pubkey, &req.token)
        .await
    {
        return Ok(HttpResponse::Unauthorized().json(json!({
            "error": "Invalid session"
        })));
    }

    match nostr_service.refresh_session(&req.pubkey).await {
        Ok(new_token) => {
            if let Some(user) = nostr_service.get_user(&req.pubkey).await {
                let expires_at = user.last_seen
                    + std::env::var("AUTH_TOKEN_EXPIRY")
                        .unwrap_or_else(|_| "3600".to_string())
                        .parse::<i64>()
                        .unwrap_or(3600);

                let features = feature_access.get_available_features(&req.pubkey);

                ok_json!(AuthResponse {
                    user: UserResponseDTO {
                        pubkey: user.pubkey.clone(),
                        npub: Some(user.npub.clone()),
                        is_power_user: user.is_power_user,
                    },
                    token: new_token,
                    expires_at,
                    features,
                })
            } else {
                error_json!("User not found after refresh")
            }
        }
        Err(e) => error_json!("Session refresh error: {}", e),
    }
}

/// The caller's pubkey as established by `RequireAuth` (NIP-98, or a legacy
/// session when `VISIONCLAW_LEGACY_SESSIONS` is enabled). It is never taken
/// from the URL or body, so a caller can only act on their own record.
fn caller_pubkey(req: &HttpRequest) -> Result<String, HttpResponse> {
    get_authenticated_user(req)
        .map(|u| u.pubkey)
        .ok_or_else(|| {
            HttpResponse::Unauthorized().json(json!({
                "error": "Authentication required"
            }))
        })
}

async fn update_api_keys(
    http_req: HttpRequest,
    req: web::Json<ApiKeysRequest>,
    nostr_service: web::Data<NostrService>,
) -> Result<HttpResponse, actix_web::Error> {
    let caller = match caller_pubkey(&http_req) {
        Ok(pubkey) => pubkey,
        Err(resp) => return Ok(resp),
    };

    let api_keys = ApiKeys {
        perplexity: req.perplexity.clone(),
        openai: req.openai.clone(),
        ragflow: req.ragflow.clone(),
    };

    let given = [&api_keys.perplexity, &api_keys.openai, &api_keys.ragflow];
    if !given.into_iter().flatten().all(|key| may_be_a_key(key)) {
        return Ok(HttpResponse::BadRequest().json(json!({
            "error": format!(
                "An API key is at most {MAX_API_KEY_BYTES} printable ASCII characters, \
                 without spaces"
            )
        })));
    }

    match nostr_service.update_user_api_keys(&caller, api_keys).await {
        Ok(user) => {
            let user_dto = UserResponseDTO {
                pubkey: user.pubkey.clone(),
                npub: Some(user.npub.clone()),
                is_power_user: user.is_power_user,
            };
            ok_json!(user_dto)
        }
        Err(NostrError::UserNotFound) => not_found!("User not found"),
        Err(NostrError::PowerUserOperation) => Ok(HttpResponse::Forbidden().json(json!({
            "error": "Cannot update API keys for power users"
        }))),
        Err(e) => error_json!("Failed to update API keys: {}", e),
    }
}

async fn get_api_keys(
    req: HttpRequest,
    nostr_service: web::Data<NostrService>,
) -> Result<HttpResponse, actix_web::Error> {
    let caller = match caller_pubkey(&req) {
        Ok(pubkey) => pubkey,
        Err(resp) => return Ok(resp),
    };

    match nostr_service.get_user(&caller).await {
        Some(user) => {
            // Report which providers have a key stored, never the key itself:
            // the client only needs presence, and a stored secret must not
            // travel back to the browser.
            let has = |k: &Option<String>| k.as_deref().is_some_and(|v| !v.trim().is_empty());
            let keys = &user.api_keys;
            let presence = serde_json::json!({
                "perplexity": has(&keys.perplexity),
                "openai": has(&keys.openai),
                "ragflow": has(&keys.ragflow),
            });
            let mut response = ok_json!(presence)?;
            response.headers_mut().insert(
                actix_web::http::header::CACHE_CONTROL,
                actix_web::http::header::HeaderValue::from_static("no-store"),
            );
            Ok(response)
        }
        None => not_found!("User not found"),
    }
}

// Add the handler to app_state initialization
pub async fn init_nostr_service(app_state: &mut AppState) {
    let nostr_service = NostrService::new();

    // Initialize and restore sessions from Redis (if available)
    match nostr_service.initialize().await {
        Ok(count) => {
            if count > 0 {
                log::info!(
                    "[NostrService] Restored {} sessions from persistent storage",
                    count
                );
            }
            if nostr_service.has_redis() {
                log::info!("[NostrService] Redis session persistence enabled");
            } else {
                log::warn!("[NostrService] No Redis configured - sessions will be lost on restart");
            }
        }
        Err(e) => {
            log::error!("[NostrService] Failed to restore sessions: {}", e);
        }
    }

    // Start session cleanup task
    let service_clone = nostr_service.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            service_clone.cleanup_sessions(24).await;
        }
    });

    app_state.nostr_service = Some(web::Data::new(nostr_service));
}

#[cfg(test)]
mod api_keys_route_tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};

    const PUBKEY: &str = "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798";

    async fn service_with_session() -> (NostrService, String) {
        let service = NostrService::new().with_legacy_sessions(true);
        let user = service
            .create_user_for_test(PUBKEY)
            .await
            .expect("user creation");
        let token = user.session_token.expect("legacy session token");
        (service, token)
    }

    #[actix_web::test]
    async fn post_without_pubkey_segment_with_valid_session_succeeds() {
        let (service, token) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;

        let resp = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/auth/nostr/api-keys")
                .insert_header(("X-Nostr-Pubkey", PUBKEY))
                .insert_header(("X-Nostr-Token", token))
                .set_json(json!({"openai": "sk-test"}))
                .to_request(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let stored = service.get_user(PUBKEY).await.expect("user");
        assert_eq!(stored.api_keys.openai.as_deref(), Some("sk-test"));
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/auth/nostr/api-keys")
                .insert_header(("X-Nostr-Pubkey", PUBKEY))
                .insert_header(("X-Nostr-Token", stored.session_token.unwrap()))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(actix_web::http::header::CACHE_CONTROL)
                .expect("authenticated GET sets Cache-Control"),
            "no-store"
        );
        let body: serde_json::Value = test::read_body_json(response).await;
        // The GET reports which providers have a key, never the key itself.
        assert!(
            !body.to_string().contains("sk-test"),
            "a stored secret must never be sent back: {body}"
        );
        assert_eq!(
            body["data"]["openai"],
            json!(true),
            "saved key must be read from the same store"
        );
        assert_eq!(body["data"]["perplexity"], json!(false));
        assert_eq!(body["data"]["ragflow"], json!(false));
    }

    /// Property: saving one provider key must not erase the others. A field
    /// that is absent (or null) leaves the stored key unchanged; an empty
    /// string clears it.
    #[actix_web::test]
    async fn partial_post_keeps_the_other_stored_keys() {
        let (service, token) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;
        let post = |body: serde_json::Value| {
            test::TestRequest::post()
                .uri("/auth/nostr/api-keys")
                .insert_header(("X-Nostr-Pubkey", PUBKEY))
                .insert_header(("X-Nostr-Token", token.clone()))
                .set_json(body)
                .to_request()
        };

        let r =
            test::call_service(&app, post(json!({"openai": "sk-one", "ragflow": "rf-one"}))).await;
        assert_eq!(r.status(), StatusCode::OK);
        let r = test::call_service(&app, post(json!({"perplexity": "pp-two"}))).await;
        assert_eq!(r.status(), StatusCode::OK);
        let r = test::call_service(&app, post(json!({"openai": null}))).await;
        assert_eq!(r.status(), StatusCode::OK);

        let keys = service.get_user(PUBKEY).await.expect("user").api_keys;
        assert_eq!(
            keys.openai.as_deref(),
            Some("sk-one"),
            "null leaves a key unchanged"
        );
        assert_eq!(
            keys.ragflow.as_deref(),
            Some("rf-one"),
            "absent leaves a key unchanged"
        );
        assert_eq!(keys.perplexity.as_deref(), Some("pp-two"));

        let r = test::call_service(&app, post(json!({"ragflow": ""}))).await;
        assert_eq!(r.status(), StatusCode::OK);
        let keys = service.get_user(PUBKEY).await.expect("user").api_keys;
        assert!(keys.ragflow.is_none(), "empty string clears a key");
        assert_eq!(keys.openai.as_deref(), Some("sk-one"));
    }

    #[actix_web::test]
    async fn post_without_session_is_rejected() {
        let (service, _) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;

        let attempts: [Vec<(&str, &str)>; 3] = [
            vec![],
            vec![
                ("X-Nostr-Pubkey", PUBKEY),
                ("X-Nostr-Token", "not-a-real-token"),
            ],
            vec![("X-Nostr-Pubkey", PUBKEY)],
        ];
        for headers in attempts {
            let mut r = test::TestRequest::post()
                .uri("/auth/nostr/api-keys")
                .set_json(json!({"openai": "sk-evil"}));
            for h in headers {
                r = r.insert_header(h);
            }
            let resp = test::call_service(&app, r.to_request()).await;
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        }
        let stored = service.get_user(PUBKEY).await.expect("user");
        assert!(stored.api_keys.openai.is_none());
    }

    /// A caller may write anyone's key into a header. The reads that report on
    /// "the caller" answer only to a signature or a live session, and then for
    /// the user that proves, whatever the header says.
    #[actix_web::test]
    async fn a_pubkey_header_alone_is_nobody() {
        let (service, token) = service_with_session().await;
        let other = "b".repeat(64);
        let access = FeatureAccess {
            power_users: vec![other.clone()],
            ..FeatureAccess::from_env()
        };
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .app_data(web::Data::new(access))
                .configure(config),
        )
        .await;
        for path in ["power-user-status", "features", "features/ragflow"] {
            let uri = format!("/auth/nostr/{path}");
            let r = test::TestRequest::get()
                .uri(&uri)
                .insert_header(("X-Nostr-Pubkey", other.clone()));
            let r = test::call_service(&app, r.to_request()).await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED, "{path}");
        }
        let r = test::TestRequest::get()
            .uri("/auth/nostr/power-user-status")
            .insert_header(("X-Nostr-Pubkey", other))
            .insert_header(("X-Nostr-Token", token));
        let r = test::call_service(&app, r.to_request()).await;
        assert_eq!(r.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(r).await;
        assert_eq!(body["data"]["is_power_user"], false, "the session's owner");
    }

    /// The token alone says whose session it is.
    #[actix_web::test]
    async fn a_session_acts_for_its_owner_whatever_the_header_names() {
        let (service, token) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;
        for named in [None, Some("b".repeat(64))] {
            let mut r = test::TestRequest::post()
                .uri("/auth/nostr/api-keys")
                .insert_header(("X-Nostr-Token", token.clone()))
                .set_json(json!({"openai": "sk-own"}));
            if let Some(named) = &named {
                r = r.insert_header(("X-Nostr-Pubkey", named.clone()));
            }
            let r = test::call_service(&app, r.to_request()).await;
            assert_eq!(r.status(), StatusCode::OK, "{named:?}");
        }
        let owner = service.get_user(PUBKEY).await.expect("user");
        assert_eq!(owner.api_keys.openai.as_deref(), Some("sk-own"));
    }

    /// A provider key is printable ASCII without spaces, of bounded length. A request that
    /// holds another stores none of its keys.
    #[actix_web::test]
    async fn a_value_that_cannot_be_a_key_is_refused_and_nothing_is_stored() {
        let (service, token) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;
        let long = "k".repeat(MAX_API_KEY_BYTES + 1);
        let longest = "k".repeat(MAX_API_KEY_BYTES);
        let huge = "k".repeat(64 * 1024);
        for (value, status) in [
            (long.as_str(), StatusCode::BAD_REQUEST),
            ("two words", StatusCode::BAD_REQUEST),
            ("line\r\nbreak", StatusCode::BAD_REQUEST),
            ("nul\0", StatusCode::BAD_REQUEST),
            ("caf\u{e9}", StatusCode::BAD_REQUEST),
            (huge.as_str(), StatusCode::PAYLOAD_TOO_LARGE),
            (longest.as_str(), StatusCode::OK),
        ] {
            let r = test::TestRequest::post()
                .uri("/auth/nostr/api-keys")
                .insert_header(("X-Nostr-Token", token.clone()))
                .set_json(json!({"openai": "sk-first", "ragflow": value}));
            if status != StatusCode::OK {
                let r = test::call_service(&app, r.to_request()).await;
                assert_eq!(r.status(), status, "{} bytes", value.len());
                let keys = service.get_user(PUBKEY).await.expect("user").api_keys;
                assert!(keys.openai.is_none() && keys.ragflow.is_none());
            } else {
                let r = test::call_service(&app, r.to_request()).await;
                assert_eq!(r.status(), status);
            }
        }
    }

    /// A request that is refused for its shape is refused without quoting it: what is in it is
    /// a key or a token.
    #[actix_web::test]
    async fn a_malformed_request_that_holds_a_secret_is_not_echoed() {
        let (service, token) = service_with_session().await;
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(service.clone()))
                .configure(config),
        )
        .await;
        for (path, body) in [
            ("/auth/nostr/api-keys", r#""sk-secret-7781""#),
            ("/auth/nostr/api-keys", r#"{"openai": 77815599}"#),
            ("/auth/nostr/verify", r#""sk-secret-7781""#),
            (
                "/auth/nostr/verify",
                r#"{"pubkey": "a", "token": 77815599}"#,
            ),
            ("/auth/nostr/refresh", r#""sk-secret-7781""#),
        ] {
            let r = test::TestRequest::post()
                .uri(path)
                .insert_header(("X-Nostr-Token", token.clone()))
                .insert_header(("content-type", "application/json"))
                .set_payload(body);
            let r = test::call_service(&app, r.to_request()).await;
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{path} {body}");
            let said = String::from_utf8(test::read_body(r).await.to_vec()).unwrap();
            assert!(!said.contains("7781"), "{path}: {said}");
            assert!(said.contains("not a valid request"), "{path}: {said}");
        }
    }
}
