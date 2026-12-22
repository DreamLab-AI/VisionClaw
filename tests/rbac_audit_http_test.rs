//! ADR-2010 — reading the role-change audit over HTTP.
//!
//! Drives `GET /api/admin/rbac/audit` through the real stack (`RbacGate` →
//! `verify_admin` → handler → `RoleStore`) with genuine NIP-98 signatures: who
//! may read it, that a refused caller learns nothing, how it pages, what it
//! refuses, and that a record carries only its six public fields.
//!
//! The same requests are also sent to the routes with no `RbacGate` in front.
//! There the handler's own `verify_admin` is the only check, so removing it
//! fails this test even though the gate would still refuse in production.
//!
//! One test function: the process-global role store is a `OnceCell`. NIP-98
//! event ids are single-use, so every request carries a unique `n`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use actix_web::http::{Method, StatusCode};
use actix_web::{test, web, App};
use nostr_sdk::prelude::Keys;
use serde_json::Value;
use tokio_rusqlite::Connection;
use visionclaw_server::handlers::admin_rbac_handler;
use visionclaw_server::middleware::RbacGate;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore};
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

static NONCE: AtomicUsize = AtomicUsize::new(0);

/// `METHOD /api/admin/rbac/audit?<query>`, signed by `caller` when there is
/// one; the status and the body text.
macro_rules! call {
    ($app:expr, $method:expr, $caller:expr, $query:expr) => {{
        let caller: Option<&Keys> = $caller;
        let method: Method = $method;
        let uri = format!(
            "/api/admin/rbac/audit?n={}&{}",
            NONCE.fetch_add(1, Ordering::SeqCst),
            $query
        );
        let mut request = test::TestRequest::default()
            .method(method.clone())
            .uri(&uri);
        if let Some(keys) = caller {
            let probe = test::TestRequest::default().uri(&uri).to_http_request();
            let token = generate_nip98_token(
                keys,
                &Nip98Config {
                    url: nip98_request_url(&probe),
                    method: method.to_string(),
                    body: None,
                },
            )
            .expect("sign NIP-98 token");
            request = request.insert_header(("Authorization", build_auth_header(&token)));
        }
        let response = test::call_service(&$app, request.to_request()).await;
        let status = response.status();
        let body = test::read_body(response).await;
        (
            status,
            String::from_utf8(body.to_vec()).expect("UTF-8 body"),
        )
    }};
}

fn ids(page: &Value) -> Vec<i64> {
    page["records"]
        .as_array()
        .expect("records")
        .iter()
        .map(|r| r["id"].as_i64().expect("id"))
        .collect()
}

#[actix_web::test]
async fn the_role_audit_is_read_by_admins_only_in_bounded_pages() {
    for var in [
        "POWER_USER_PUBKEYS",
        "RBAC_GATE_MODE",
        "RBAC_DEFAULT_ROLE",
        "VISIONCLAW_DEV_MODE",
    ] {
        std::env::remove_var(var);
    }
    let conn = Arc::new(Connection::open_in_memory().await.expect("open db"));
    let store = Arc::new(RoleStore::new(conn).await.expect("role store"));
    assert!(set_global_role_store(store.clone()).is_ok());
    let nostr = web::Data::new(NostrService::new());
    let gated = test::init_service(
        App::new().app_data(nostr.clone()).service(
            web::scope("/api")
                .wrap(RbacGate::from_env())
                .configure(admin_rbac_handler::configure_routes),
        ),
    )
    .await;
    let handler_only = test::init_service(
        App::new()
            .app_data(nostr.clone())
            .service(web::scope("/api").configure(admin_rbac_handler::configure_routes)),
    )
    .await;

    let [owner, admin, editor, viewer, unassigned] = [(); 5].map(|()| Keys::generate());
    for (keys, role) in [
        (&owner, UserRole::Owner),
        (&admin, UserRole::Admin),
        (&editor, UserRole::Editor),
        (&viewer, UserRole::Viewer),
    ] {
        store
            .set(&keys.public_key().to_hex(), role, None)
            .await
            .expect("seed role");
    }
    // Five changes to one target, on top of the four above.
    let target = Keys::generate().public_key().to_hex();
    let owner_hex = owner.public_key().to_hex();
    for role in [
        UserRole::Viewer,
        UserRole::Editor,
        UserRole::Admin,
        UserRole::Editor,
        UserRole::Viewer,
    ] {
        store
            .set(&target, role, Some(&owner_hex))
            .await
            .expect("change role");
    }

    // ---- who may read it, with the gate and without --------------------------
    let refused = [
        ("anonymous", None, StatusCode::UNAUTHORIZED),
        ("unassigned", Some(&unassigned), StatusCode::FORBIDDEN),
        ("viewer", Some(&viewer), StatusCode::FORBIDDEN),
        ("editor", Some(&editor), StatusCode::FORBIDDEN),
    ];
    for (who, caller, expected) in refused {
        for (stack, (status, body)) in [
            ("gate", call!(gated, Method::GET, caller, "")),
            ("handler", call!(handler_only, Method::GET, caller, "")),
            // A malformed query is not answered before the caller is refused.
            (
                "gate, bad query",
                call!(gated, Method::GET, caller, "limit=x"),
            ),
            (
                "handler, bad query",
                call!(handler_only, Method::GET, caller, "limit=x"),
            ),
        ] {
            assert_eq!(status, expected, "{who} ({stack}): {body}");
            assert!(
                !body.contains(&target) && !body.contains("records"),
                "{who} ({stack}) was told something: {body}"
            );
        }
    }
    for (who, caller) in [("admin", &admin), ("owner", &owner)] {
        let (status, body) = call!(gated, Method::GET, Some(caller), "");
        assert_eq!(status, StatusCode::OK, "{who}: {body}");
        let (status, body) = call!(handler_only, Method::GET, Some(caller), "");
        assert_eq!(status, StatusCode::OK, "{who}: {body}");
    }

    // ---- what a record says, and nothing more --------------------------------
    let (_, body) = call!(gated, Method::GET, Some(&admin), "");
    let all: Value = serde_json::from_str(&body).expect("JSON");
    let every_id = ids(&all);
    assert_eq!(every_id.len(), 9, "{body}");
    assert!(every_id.windows(2).all(|w| w[0] > w[1]), "newest first");
    assert_eq!(all["next_before"], Value::Null);
    assert_eq!(all.as_object().unwrap().len(), 2, "{body}");
    for record in all["records"].as_array().unwrap() {
        let mut keys: Vec<&str> = record
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["actor", "at", "id", "new_role", "old_role", "target"],
            "a new field needs a decision that it may be shown"
        );
    }
    let newest = &all["records"][0];
    assert_eq!(newest["actor"], owner_hex.as_str());
    assert_eq!(newest["target"], target.as_str());
    assert_eq!(newest["old_role"], "editor");
    assert_eq!(newest["new_role"], "viewer");
    assert_eq!(all["records"][8]["old_role"], Value::Null, "unassigned");

    // ---- paging, with a change made between two pages ------------------------
    let mut seen = Vec::new();
    let mut before = String::new();
    loop {
        let (status, body) = call!(gated, Method::GET, Some(&admin), format!("limit=4{before}"));
        assert_eq!(status, StatusCode::OK, "{body}");
        let page: Value = serde_json::from_str(&body).expect("JSON");
        assert!(ids(&page).len() <= 4, "{body}");
        seen.extend(ids(&page));
        if seen.len() == 4 {
            store
                .set(&target, UserRole::Editor, Some(&owner_hex))
                .await
                .expect("change role mid-read");
        }
        match page["next_before"].as_i64() {
            Some(next) => before = format!("&before={next}"),
            None => break,
        }
    }
    assert_eq!(seen, every_id, "each record once, none skipped");

    // ---- one target ----------------------------------------------------------
    for spelling in [target.clone(), target.to_uppercase()] {
        let query = format!("target={spelling}&limit=200");
        let (_, body) = call!(gated, Method::GET, Some(&admin), query);
        let page: Value = serde_json::from_str(&body).expect("JSON");
        assert_eq!(ids(&page).len(), 6, "{body}");
        assert!(page["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["target"] == target.as_str()));
    }

    // ---- bounds --------------------------------------------------------------
    for query in [
        "limit=0",
        "limit=201",
        "limit=-1",
        "limit=99999999999",
        "limit=x",
        "before=x",
        "target=not-a-key",
        "target=",
    ] {
        let (status, body) = call!(gated, Method::GET, Some(&admin), query);
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
    }

    // ---- read-only -----------------------------------------------------------
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        let (status, body) = call!(gated, method.clone(), Some(&owner), "");
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
            "{method}: {status} {body}"
        );
    }
    let changes = store.audit_page(None, None, 200).await.expect("audit");
    assert_eq!(
        changes.len(),
        10,
        "reading and refused calls record nothing"
    );
}
