//! Pins today's authorisation on the three write surfaces that change shared
//! facts with no signed decision: `POST /api/ingest/writeback`,
//! `POST /api/decisions/record`, and the mutating `/api/ontology/*` routes
//! with `/api/ontology/derived`.
//!
//! Whether these should require a human-signed decision is the owner's
//! decision, not yet made. This test does not gate anything; it records
//! exactly who may write through each surface today, so any change to that
//! (by the owner's ruling or by accident) is a visible, deliberate diff. Every
//! successful write through them is also recorded by
//! `middleware::unsigned_write_audit` (tested there).
//!
//! The real route configuration runs under the real `/api` gate. The handlers'
//! application state is deliberately absent, so a request that passes
//! authorisation fails afterwards (400 or 500) and nothing is written; the
//! test only distinguishes "refused by authorisation" (401 or 403) from "let
//! through". A request the gate lets through but whose handler refuses it
//! after reading the body (the write-back's role check) is sent a well-formed
//! body. It lives in its own test binary because it installs the
//! process-global role store and reads the environment once.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use actix_web::{http::StatusCode, test, web, App};
use nostr_sdk::prelude::Keys;
use tokio_rusqlite::Connection;
use visionclaw_server::middleware::RbacGate;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore};
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

static NONCE: AtomicUsize = AtomicUsize::new(0);

/// A unique URI per request, so two NIP-98 tokens signed in the same second
/// never share an event id (ids are single-use).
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// 401: no verified identity.
    Unauthenticated,
    /// 403: identity verified, role not entitled.
    Forbidden,
    /// Anything else: authorisation let the request through.
    Allowed,
}

fn outcome(status: StatusCode) -> Outcome {
    match status {
        StatusCode::UNAUTHORIZED => Outcome::Unauthenticated,
        StatusCode::FORBIDDEN => Outcome::Forbidden,
        _ => Outcome::Allowed,
    }
}

#[actix_web::test]
async fn who_may_write_through_each_unsigned_surface_today() {
    // Default deployment posture: enforce mode, no dev bypass, no power users
    // from the environment (roles come from the role store alone).
    std::env::remove_var("RBAC_GATE_MODE");
    std::env::remove_var("VISIONCLAW_DEV_MODE");
    std::env::remove_var("POWER_USER_PUBKEYS");
    std::env::remove_var("RBAC_DEFAULT_ROLE");

    let conn = Connection::open_in_memory().await.expect("open db");
    let roles = Arc::new(RoleStore::new(Arc::new(conn)).await.expect("role store"));
    let (viewer, editor, admin, owner) = (
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
    );
    for (keys, role) in [
        (&editor, UserRole::Editor),
        (&admin, UserRole::Admin),
        (&owner, UserRole::Owner),
    ] {
        roles
            .set(&keys.public_key().to_hex(), role, None)
            .await
            .expect("assign role");
    }
    // `viewer` has no assignment: an unknown signer is a Viewer by default.
    assert!(
        set_global_role_store(roles).is_ok(),
        "install role store once"
    );

    let nostr = web::Data::new(NostrService::new());
    let app = test::init_service(
        App::new().app_data(nostr.clone()).service(
            web::scope("/api")
                .wrap(RbacGate::from_env())
                .configure(visionclaw_server::handlers::configure_ontology_derived_routes)
                .configure(visionclaw_server::handlers::api_handler::ontology::config)
                .configure(visionclaw_server::handlers::configure_decision_routes)
                .configure(visionclaw_server::handlers::configure_ingest_writeback_routes),
        ),
    )
    .await;

    use Outcome::{Allowed as A, Forbidden as F};
    // (method, path, [viewer, editor, admin, owner]); anonymous is always 401.
    let table: &[(&str, &str, [Outcome; 4])] = &[
        // Admin or Owner, checked in the handler (DECIDE_LEVEL).
        ("POST", "/api/ingest/writeback", [F, F, A, A]),
        // Editor or above: the /api gate's mutation level (WriteGraph) refuses
        // a Viewer; the scope's own RequireAuth::authenticated() adds nothing.
        ("POST", "/api/decisions/record", [F, A, A, A]),
        // Power user (Admin or Owner) for every mutating ontology route.
        ("POST", "/api/ontology/graph", [F, F, A, A]),
        ("POST", "/api/ontology/classes", [F, F, A, A]),
        ("PUT", "/api/ontology/classes/urn%3Ax%3AThing", [F, F, A, A]),
        ("DELETE", "/api/ontology/classes/urn%3Ax%3AThing", [F, F, A, A]),
        ("POST", "/api/ontology/properties", [F, F, A, A]),
        ("PUT", "/api/ontology/properties/urn%3Ax%3Ap", [F, F, A, A]),
        ("POST", "/api/ontology/axioms", [F, F, A, A]),
        ("DELETE", "/api/ontology/axioms/1", [F, F, A, A]),
        ("POST", "/api/ontology/inference", [F, F, A, A]),
        ("POST", "/api/ontology/load", [F, F, A, A]),
        ("POST", "/api/ontology/load-axioms", [F, F, A, A]),
        ("POST", "/api/ontology/validate", [F, F, A, A]),
        ("POST", "/api/ontology/mapping", [F, F, A, A]),
        ("POST", "/api/ontology/apply", [F, F, A, A]),
        ("DELETE", "/api/ontology/cache", [F, F, A, A]),
        // Power user for the derived graphs.
        ("POST", "/api/ontology/derived", [F, F, A, A]),
        ("POST", "/api/ontology/derived/regenerate", [F, F, A, A]),
    ];

    let mut mismatches = Vec::new();
    for (method, path, expected) in table {
        let m = actix_web::http::Method::from_bytes(method.as_bytes()).unwrap();

        let uri = fresh(path);
        let req = test::TestRequest::default()
            .method(m.clone())
            .uri(&uri)
            .to_request();
        let got = outcome(test::call_service(&app, req).await.status());
        if got != Outcome::Unauthenticated {
            mismatches.push(format!("{method} {path} anonymous: {got:?}, expected 401"));
        }

        // The write-back handler checks the role after reading its JSON body,
        // so give it a well-formed one; the others refuse before any body.
        let body: &[u8] = if *path == "/api/ingest/writeback" {
            br#"{"decision":{"caseId":"case-1","decision":"approve"}}"#
        } else {
            b""
        };
        for (who, keys, want) in [
            ("viewer", &viewer, expected[0]),
            ("editor", &editor, expected[1]),
            ("admin", &admin, expected[2]),
            ("owner", &owner, expected[3]),
        ] {
            let uri = fresh(path);
            let req = test::TestRequest::default()
                .method(m.clone())
                .uri(&uri)
                .insert_header(("Authorization", signed(keys, method, &uri)))
                .insert_header(("Content-Type", "application/json"))
                .set_payload(body.to_vec())
                .to_request();
            let status = test::call_service(&app, req).await.status();
            let got = outcome(status);
            if got != want {
                mismatches.push(format!(
                    "{method} {path} {who}: {got:?} ({status}), expected {want:?}"
                ));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "authorisation on the unsigned write surfaces changed:\n{}",
        mismatches.join("\n")
    );
}
