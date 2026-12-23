//! "Is this caller a power user?" has one answer: the persisted role.
//!
//! The `/api` gate always read the role store, but handlers asked the
//! `AuthenticatedUser` extractor, which read the `POWER_USER_PUBKEYS` list. So
//! an Admin made in the control centre passed the gate and was then refused by
//! the handler, and a listed key demoted to Editor kept its handler rights.
//! Pinning is the exception: it still goes by the list, as it does on the socket.
//!
//! Each way the extractor learns who is calling is tried: the identity the
//! gate left on the request, a NIP-98 signature, and a session token. It has
//! its own test binary because it installs the process-global role store and
//! reads the environment once.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use actix_web::{http::StatusCode, test, web, App, Error, HttpResponse};
use nostr_sdk::prelude::*;
use tokio::sync::RwLock;
use visionclaw_server::adapters::actix_physics_adapter::ActixPhysicsAdapter;
use visionclaw_server::application::PhysicsService;
use visionclaw_server::middleware::RbacGate;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::nostr_service::{AuthEvent, NostrService};
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore};
use visionclaw_server::settings::auth_extractor::AuthenticatedUser;
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

const LOGIN: &str = "http://localhost/api/auth/nostr";

static NONCE: AtomicUsize = AtomicUsize::new(0);

/// A unique URI per request: a signature is single-use, and two made for the
/// same URI in one second are the same event.
fn fresh(path: &str) -> String {
    format!("{path}?n={}", NONCE.fetch_add(1, Ordering::SeqCst))
}

fn signed(keys: &Keys, method: &str, uri: &str) -> String {
    let probe = test::TestRequest::default().uri(uri).to_http_request();
    let token = generate_nip98_token(
        keys,
        &Nip98Config {
            url: nip98_request_url(&probe),
            method: method.to_string(),
            body: None,
        },
    )
    .expect("sign NIP-98 token");
    build_auth_header(&token)
}

/// A session token for `keys`, issued for a signed login event.
async fn session(nostr: &NostrService, keys: &Keys) -> String {
    let tag = |name: &str, value: &str| {
        Tag::custom(
            TagKind::Custom(name.to_string().into()),
            [value.to_string()],
        )
    };
    let event = EventBuilder::new(Kind::HttpAuth, "")
        .tags([tag("u", LOGIN), tag("method", "POST")])
        .sign_with_keys(keys)
        .unwrap()
        .as_json();
    let event: AuthEvent = serde_json::from_str(&event).unwrap();
    let user = nostr.verify_auth_event(event, LOGIN).await.expect("login");
    user.session_token.expect("sessions are on")
}

/// What `trigger_sync` and the physics handlers do first.
async fn power_users_only(user: AuthenticatedUser) -> Result<HttpResponse, Error> {
    user.require_power_user()?;
    Ok(HttpResponse::Ok().finish())
}

#[actix_web::test]
async fn the_stored_role_decides_who_is_a_power_user() {
    let (store_admin, demoted, listed, editor) = (
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
    );
    let hex = |k: &Keys| k.public_key().to_hex();
    std::env::remove_var("RBAC_GATE_MODE");
    std::env::remove_var("VISIONCLAW_DEV_MODE");
    std::env::remove_var("RBAC_DEFAULT_ROLE");
    std::env::set_var("VISIONCLAW_LEGACY_SESSIONS", "1");
    std::env::set_var(
        "POWER_USER_PUBKEYS",
        format!("{},{}", hex(&demoted), hex(&listed)),
    );

    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    let roles = Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap());
    for (keys, role) in [
        (&store_admin, UserRole::Admin),
        (&demoted, UserRole::Editor),
        (&editor, UserRole::Editor),
    ] {
        roles.set(&hex(keys), role, None).await.unwrap();
    }
    assert!(set_global_role_store(roles).is_ok());

    let nostr = web::Data::new(NostrService::new());
    let physics = Arc::new(PhysicsService::new(Arc::new(RwLock::new(
        ActixPhysicsAdapter::new(),
    ))));
    let app = test::init_service(
        App::new()
            .app_data(nostr.clone())
            .app_data(web::Data::new(physics))
            // No gate: the extractor verifies the caller itself.
            .route("/probe", web::post().to(power_users_only))
            .service(
                web::scope("/api")
                    .wrap(RbacGate::from_env())
                    .route("/probe", web::post().to(power_users_only))
                    .configure(visionclaw_server::handlers::configure_physics_routes),
            ),
    )
    .await;

    // (who, key, power user by role, on the list)
    for (who, keys, power, on_list) in [
        (
            "an Admin in the store, not on the list",
            &store_admin,
            true,
            false,
        ),
        ("a listed key demoted to Editor", &demoted, false, true),
        ("a listed key with no stored role", &listed, true, true),
        ("an Editor", &editor, false, false),
    ] {
        for (how, path) in [
            ("behind the gate", "/api/probe"),
            ("by signature", "/probe"),
            ("by session", "/probe"),
            ("on a physics route", "/api/physics/reset"),
            ("undoing a pin", "/api/physics/nodes/unpin"),
        ] {
            let uri = fresh(path);
            let auth = if how == "by session" {
                format!("Bearer {}", session(&nostr, keys).await)
            } else {
                signed(keys, "POST", &uri)
            };
            let req = test::TestRequest::post()
                .uri(&uri)
                .insert_header(("Authorization", auth))
                .set_json([1, 2])
                .to_request();
            let status = match test::try_call_service(&app, req).await {
                Ok(reply) => reply.status(),
                Err(e) => e.as_response_error().status_code(),
            };
            let allowed = if path.ends_with("unpin") {
                on_list
            } else {
                power
            };
            if !allowed {
                assert_eq!(status, StatusCode::FORBIDDEN, "{who} {how}");
            } else if path.ends_with("/probe") {
                assert_eq!(status, StatusCode::OK, "{who} {how}");
            } else {
                assert!(
                    status != StatusCode::UNAUTHORIZED && status != StatusCode::FORBIDDEN,
                    "{who} {how}: {status}"
                );
            }
        }
    }
}
