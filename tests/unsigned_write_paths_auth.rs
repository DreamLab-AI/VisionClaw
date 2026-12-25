//! Pins today's authorisation on the three write surfaces that change shared
//! facts with no signed decision: `POST /api/ingest/writeback`,
//! `POST /api/decisions/record`, and the mutating `/api/ontology/*` routes
//! with `/api/ontology/derived`. It also pins who may reload the stored graph
//! from the corpus (`/api/files/process`, `/api/files/update_graph`,
//! `/api/graph/update`).
//!
//! All three are off unless `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`
//! (`middleware::unsigned_write_switch`, ADR-2245): the first phase checks that
//! nobody writes through them without it, the second who may once it is set.
//! The table records exactly who may write through each surface, so any change
//! to that is a visible diff. Every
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
    std::env::remove_var("VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES");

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
        set_global_role_store(roles.clone()).is_ok(),
        "install role store once"
    );

    let nostr = web::Data::new(NostrService::new());
    let app = test::init_service(
        App::new().app_data(nostr.clone()).service(
            web::scope("/api")
                .wrap(RbacGate::from_env())
                .configure(visionclaw_server::handlers::configure_ontology_derived_routes)
                .configure(visionclaw_server::handlers::api_handler::ontology::config)
                .configure(visionclaw_server::handlers::api_handler::files::config)
                .configure(visionclaw_server::handlers::api_handler::graph::config)
                .configure(visionclaw_server::handlers::admin_sync_handler::configure_routes)
                .configure(visionclaw_server::handlers::configure_decision_routes)
                .configure(visionclaw_server::handlers::configure_ingest_writeback_routes),
        ),
    )
    .await;

    // Off by default: the owner's own well-formed request is refused, with the
    // signed paths and the setting in the message. Anything but `1` is off.
    for value in [None, Some(""), Some("0"), Some("true")] {
        match value {
            None => std::env::remove_var("VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES"),
            Some(v) => std::env::set_var("VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES", v),
        }
        for (path, body) in [
            (
                "/api/ingest/writeback",
                r#"{"decision":{"caseId":"case-1","decision":"approve"}}"#,
            ),
            (
                "/api/decisions/record",
                r#"{"summary":"s","rationale":"r"}"#,
            ),
        ] {
            let uri = fresh(path);
            let req = test::TestRequest::post()
                .uri(&uri)
                .insert_header(("Authorization", signed(&owner, "POST", &uri)))
                .insert_header(("Content-Type", "application/json"))
                .set_payload(body)
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path} {value:?}");
            let refusal: serde_json::Value = test::read_body_json(res).await;
            assert_eq!(refusal["code"], "unsigned_write_disabled", "{refusal}");
            let message = refusal["error"].as_str().unwrap();
            for named in [
                "vault propose",
                "vault apply",
                "/api/enrichment-proposals/{id}/decide",
                "VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1",
            ] {
                assert!(message.contains(named), "{named} not in {message}");
            }

            // An anonymous caller learns nothing about it.
            let req = test::TestRequest::post().uri(&fresh(path)).to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path} {value:?}");
        }
    }
    // Nor may the owner change stored facts through the ontology routes.
    std::env::remove_var("VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES");
    for (method, path, refused) in [
        ("POST", "/api/ontology/graph", true),
        ("POST", "/api/ontology/classes", true),
        ("PUT", "/api/ontology/classes/urn%3Ax%3AThing", true),
        ("DELETE", "/api/ontology/classes/urn%3Ax%3AThing", true),
        ("POST", "/api/ontology/properties", true),
        ("PUT", "/api/ontology/properties/urn%3Ax%3Ap", true),
        ("POST", "/api/ontology/axioms", true),
        ("DELETE", "/api/ontology/axioms/1", true),
        ("POST", "/api/ontology/inference", true),
        ("POST", "/api/ontology/derived", true),
        ("POST", "/api/ontology/derived/regenerate", true),
        // Queries, the validator's own operations, reads and corpus reloads.
        ("POST", "/api/ontology/query", false),
        ("POST", "/api/ontology/sparql", false),
        ("POST", "/api/ontology/validate", false),
        ("DELETE", "/api/ontology/cache", false),
        ("GET", "/api/ontology/classes", false),
        ("GET", "/api/ontology/derived/summary", false),
        ("POST", "/api/admin/sync", false),
        ("POST", "/api/graph/update", false),
    ] {
        let uri = fresh(path);
        let req = test::TestRequest::default()
            .method(actix_web::http::Method::from_bytes(method.as_bytes()).unwrap())
            .uri(&uri)
            .insert_header(("Authorization", signed(&owner, method, &uri)))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(
            res.status() == StatusCode::FORBIDDEN,
            refused,
            "{method} {path}: {}",
            res.status()
        );
        if refused {
            let refusal: serde_json::Value = test::read_body_json(res).await;
            assert_eq!(refusal["code"], "unsigned_write_disabled", "{path}");
        }
    }
    // Reading a decision's trace is not a write.
    let uri = fresh("/api/decisions/urn%3Ax/trace");
    let req = test::TestRequest::get()
        .uri(&uri)
        .insert_header(("Authorization", signed(&owner, "GET", &uri)))
        .to_request();
    assert_ne!(
        test::call_service(&app, req).await.status(),
        StatusCode::FORBIDDEN
    );

    // The reloads above are on record; what follows is counted from here.
    let before = roles
        .unsigned_writes(None, 500)
        .await
        .expect("read audit")
        .len();

    std::env::set_var("VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES", "1");
    use Outcome::{Allowed as A, Forbidden as F};
    // (method, path, [viewer, editor, admin, owner]); anonymous is always 401.
    let table: &[(&str, &str, [Outcome; 4])] = &[
        // Admin or Owner, checked in the handler (DECIDE_LEVEL).
        ("POST", "/api/ingest/writeback", [F, F, A, A]),
        // Editor or above: the /api gate's mutation level (WriteGraph) refuses
        // a Viewer; the scope's own RequireAuth::authenticated() adds nothing.
        ("POST", "/api/decisions/record", [F, A, A, A]),
        // Power user (Admin or Owner) for every mutating ontology route, and for the two that
        // query the store as it is.
        ("POST", "/api/ontology/query", [F, F, A, A]),
        ("POST", "/api/ontology/sparql", [F, F, A, A]),
        ("POST", "/api/ontology/graph", [F, F, A, A]),
        ("POST", "/api/ontology/classes", [F, F, A, A]),
        ("PUT", "/api/ontology/classes/urn%3Ax%3AThing", [F, F, A, A]),
        (
            "DELETE",
            "/api/ontology/classes/urn%3Ax%3AThing",
            [F, F, A, A],
        ),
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
        // Power user for every route that reloads the stored graph from the
        // corpus; the other `/files` POST only reads counts.
        ("POST", "/api/files/process", [F, F, A, A]),
        ("POST", "/api/files/update_graph", [F, F, A, A]),
        ("POST", "/api/graph/update", [F, F, A, A]),
        ("POST", "/api/admin/sync", [F, F, A, A]),
        ("POST", "/api/files/refresh_graph", [F, A, A, A]),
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

    // Each reload that got through is on record, and nobody's refused attempt
    // is. Without the application state each ended in a 500, which counts: a
    // reload may have changed the store before it failed.
    // Newest first, so those of the first phase are last.
    let mut records = roles.unsigned_writes(None, 500).await.expect("read audit");
    records.truncate(records.len() - before);
    for route in [
        "/api/files/process",
        "/api/files/update_graph",
        "/api/graph/update",
        "/api/admin/sync",
    ] {
        let mut actors: Vec<_> = records
            .iter()
            .map(|r| &r.write)
            .filter(|w| w.surface == "corpus-reload" && w.path.split('?').next() == Some(route))
            .map(|w| w.actor.clone())
            .collect();
        actors.sort();
        let mut expected = [admin.public_key().to_hex(), owner.public_key().to_hex()];
        expected.sort();
        assert_eq!(actors, expected, "{route}");
    }
}
