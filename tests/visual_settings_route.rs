//! `PUT /api/settings/visual` answers 400 to a room width out of range and then stores nothing.
//! `DELETE /api/settings/visual/{key}` clears one agent colour, for whoever may write it.

use std::sync::Arc;

use actix_web::{http::StatusCode, test, web, App};
use nostr_sdk::prelude::Keys;
use serde_json::{json, Value};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::middleware::RbacGate;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::settings::api::configure_routes;
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

const URI: &str = "/api/settings/visual";

/// A signed request to [`URI`], with `body` when it writes. `n` keeps two tokens of one second apart.
fn signed(keys: &Keys, body: Option<&Value>, n: u32) -> test::TestRequest {
    let uri = format!("{URI}?n={n}");
    let text = body.map(Value::to_string);
    let (request, method) = match &text {
        Some(text) => (test::TestRequest::put().set_payload(text.clone()), "PUT"),
        None => (test::TestRequest::get(), "GET"),
    };
    with_token(request.uri(&uri), keys, &uri, method, text)
}

/// A signed `DELETE` of one stored key.
fn signed_delete(keys: &Keys, key: &str, n: u32) -> test::TestRequest {
    let uri = format!("{URI}/{key}?n={n}");
    let request = test::TestRequest::delete().uri(&uri);
    with_token(request, keys, &uri, "DELETE", None)
}

/// `request` with the NIP-98 token of `keys` for it.
fn with_token(
    request: test::TestRequest,
    keys: &Keys,
    uri: &str,
    method: &str,
    body: Option<String>,
) -> test::TestRequest {
    let probe = test::TestRequest::default().uri(uri).to_http_request();
    let config = Nip98Config {
        url: nip98_request_url(&probe),
        method: method.into(),
        body,
    };
    let token = generate_nip98_token(keys, &config).expect("sign NIP-98 token");
    request
        .insert_header(("Content-Type", "application/json"))
        .insert_header(("Authorization", build_auth_header(&token)))
}

#[actix_web::test]
async fn refused_writes_store_nothing_and_a_colour_is_cleared_by_who_may_write_it() {
    let keys = Keys::generate();
    std::env::set_var("POWER_USER_PUBKEYS", keys.public_key().to_hex());
    std::env::remove_var("RBAC_GATE_MODE");
    std::env::remove_var("VISIONCLAW_DEV_MODE");
    visionclaw_gpu::test_device::hide_unless_asked_for("visual_settings_route");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::remove_var("ORCHESTRATOR_WS_URL");
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(settings, github, content, None, None, None, "s".into());
    let state = state.await.expect("application state");
    let app = App::new()
        .app_data(web::Data::new(NostrService::new()))
        .app_data(web::Data::new(state.sqlite_settings_repository.clone()))
        .app_data(web::Data::new(state))
        .service(
            web::scope("/api")
                .wrap(RbacGate::from_env())
                .service(web::scope("/settings").configure(configure_routes)),
        );
    let app = test::init_service(app).await;

    let write = |width: u32, opacity: f64| json!({"headset": {"roomWidthM": width}, "embeddingCloud": {"opacity": opacity}});
    let good = signed(&keys, Some(&write(12, 0.3)), 1).to_request();
    let reply = test::call_service(&app, good).await;
    assert_eq!(reply.status(), StatusCode::OK);
    let before: Value =
        test::call_and_read_body_json(&app, signed(&keys, None, 2).to_request()).await;
    assert_eq!(before["headset"]["roomWidthM"], 12);

    let bad = signed(&keys, Some(&write(600, 0.9)), 3).to_request();
    let reply = test::call_service(&app, bad).await;
    assert_eq!(reply.status(), StatusCode::BAD_REQUEST);
    let reply: Value = test::read_body_json(reply).await;
    assert!(reply["error"].is_string(), "it says why: {reply}");
    let after: Value =
        test::call_and_read_body_json(&app, signed(&keys, None, 4).to_request()).await;
    assert_eq!(after, before, "a refused write stores nothing");

    // One agent colour back to "not set".
    let colours = json!({"rendering": {"agentColors": {"coder": "#112233", "queen": "#445566"}}});
    let put = signed(&keys, Some(&colours), 5).to_request();
    assert_eq!(test::call_service(&app, put).await.status(), StatusCode::OK);
    let coder = "rendering.agentColors.coder";

    let unsigned = test::TestRequest::delete().uri(&format!("{URI}/{coder}"));
    let reply = test::call_service(&app, unsigned.to_request()).await;
    assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    let stranger = signed_delete(&Keys::generate(), coder, 6).to_request();
    let reply = test::call_service(&app, stranger).await;
    assert_eq!(reply.status(), StatusCode::FORBIDDEN);
    let outside = signed_delete(&keys, "headset.roomWidthM", 7).to_request();
    let reply = test::call_service(&app, outside).await;
    assert_eq!(reply.status(), StatusCode::BAD_REQUEST);
    let kept: Value =
        test::call_and_read_body_json(&app, signed(&keys, None, 8).to_request()).await;
    assert_eq!(kept["rendering"]["agentColors"]["coder"], "#112233");
    assert_eq!(kept["headset"]["roomWidthM"], 12);

    let allowed = signed_delete(&keys, coder, 9).to_request();
    let reply = test::call_service(&app, allowed).await;
    assert_eq!(reply.status(), StatusCode::OK);
    let now: Value =
        test::call_and_read_body_json(&app, signed(&keys, None, 10).to_request()).await;
    assert_eq!(now["rendering"]["agentColors"], json!({"queen": "#445566"}));
}
