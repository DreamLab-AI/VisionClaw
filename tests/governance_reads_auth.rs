//! Governance history is for power users, whatever `RBAC_PUBLIC_READS` says.
//!
//! The traces and lineage name who proposed and decided what. With public
//! reads on (the development and demo setting) the `/api` gate lets an
//! anonymous GET through, so each of these routes carries its own check. The
//! KPI summary is aggregate figures and stays public; reading it must not grow
//! the database.
//!
//! It has its own test binary because it installs the process-global role
//! store and reads the environment once. `AppState` is absent, so an admitted
//! caller of the trace routes gets a 500; only the refusals are asserted there.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use actix_web::{test, web, App};
use nostr_sdk::prelude::Keys;
use visionclaw_server::adapters::sqlite_enrichment_repository::SqliteEnrichmentRepository;
use visionclaw_server::adapters::sqlite_kpi_repository::SqliteKpiRepository;
use visionclaw_server::adapters::SqliteCanaryRepository;
use visionclaw_server::handlers;
use visionclaw_server::middleware::RbacGate;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::kpi_compute::{KpiComputeService, KPI_AUGMENTATION_RATIO};
use visionclaw_server::services::liveness_harness::LivenessHarness;
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore, UnsignedWrite};
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

static NONCE: AtomicUsize = AtomicUsize::new(0);

/// A unique URI per request: a signature is single-use, and two made for the
/// same URI in one second are the same event.
fn fresh(path: &str) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sep}n={}", NONCE.fetch_add(1, Ordering::SeqCst))
}

fn signed(keys: &Keys, uri: &str) -> String {
    let probe = test::TestRequest::default().uri(uri).to_http_request();
    let token = generate_nip98_token(
        keys,
        &Nip98Config {
            url: nip98_request_url(&probe),
            method: "GET".to_string(),
            body: None,
        },
    )
    .expect("sign NIP-98 token");
    build_auth_header(&token)
}

/// A POST signed by `keys`.
fn post(path: &str, keys: &Keys) -> test::TestRequest {
    let uri = fresh(path);
    let probe = test::TestRequest::post().uri(&uri).to_http_request();
    let token = generate_nip98_token(
        keys,
        &Nip98Config {
            url: nip98_request_url(&probe),
            method: "POST".to_string(),
            body: None,
        },
    )
    .expect("sign NIP-98 token");
    test::TestRequest::post()
        .uri(&uri)
        .insert_header(("Authorization", build_auth_header(&token)))
}

/// A signed GET as `keys`, or an anonymous one.
fn get(path: &str, keys: Option<&Keys>) -> test::TestRequest {
    let uri = fresh(path);
    let mut req = test::TestRequest::get().uri(&uri);
    if let Some(keys) = keys {
        req = req.insert_header(("Authorization", signed(keys, &uri)));
    }
    req
}

#[actix_web::test]
async fn governance_history_needs_a_power_user_even_with_public_reads() {
    std::env::remove_var("RBAC_GATE_MODE");
    std::env::remove_var("VISIONCLAW_DEV_MODE");
    std::env::remove_var("POWER_USER_PUBKEYS");
    std::env::remove_var("RBAC_DEFAULT_ROLE");
    std::env::set_var("RBAC_PUBLIC_READS", "1");

    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    let roles = Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap());
    let (editor, owner) = (Keys::generate(), Keys::generate());
    for (keys, role) in [(&editor, UserRole::Editor), (&owner, UserRole::Owner)] {
        let key = keys.public_key().to_hex();
        roles.set(&key, role, None).await.unwrap();
    }
    assert!(set_global_role_store(roles.clone()).is_ok());

    let dir = tempfile::tempdir().unwrap();
    let kpi_repo = Arc::new(
        SqliteKpiRepository::open(&dir.path().join("kpi.sqlite3"))
            .await
            .unwrap(),
    );
    let enrichment = SqliteEnrichmentRepository::open(&dir.path().join("enrichment.sqlite3"))
        .await
        .unwrap();
    let canaries = SqliteCanaryRepository::open(&dir.path().join("canary.sqlite3"))
        .await
        .unwrap();
    let kpis = KpiComputeService::new(
        kpi_repo.clone(),
        Arc::new(enrichment),
        Arc::new(LivenessHarness::new(Arc::new(canaries))),
    );
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(NostrService::new()))
            .app_data(web::Data::new(kpis))
            .service(
                web::scope("/api")
                    .wrap(RbacGate::from_env())
                    .configure(handlers::configure_decision_routes)
                    .configure(handlers::configure_kpi_routes)
                    .configure(handlers::configure_insight_loop_routes)
                    .configure(handlers::configure_trace_routes)
                    .configure(handlers::configure_broker_inbox_routes),
            ),
    )
    .await;

    for path in [
        "/api/trace",
        "/api/insight-loop/trace",
        "/api/insight-loop/trace/case-1",
        "/api/kpi/lineage/1",
        "/api/decisions/urn%3Ax/trace",
        "/api/broker/decisions/unsigned-writes",
    ] {
        for (who, keys, want) in [("anonymous", None, 401), ("an Editor", Some(&editor), 403)] {
            let status = test::call_service(&app, get(path, keys).to_request())
                .await
                .status();
            assert_eq!(status, want, "{path} as {who}");
        }
        let status = test::call_service(&app, get(path, Some(&owner)).to_request())
            .await
            .status();
        assert!(status != 401 && status != 403, "{path} as Owner: {status}");
    }

    // Retrying a failed application is a power user's act, as deciding is. The
    // service credential of the decide route is not a way in (VC-H-0361).
    std::env::set_var("VISIONCLAW_AGENT_KEY", "agent-key-of-this-test");
    let retry = "/api/broker/cases/case-1/retry";
    let with_key = test::TestRequest::post()
        .uri(&fresh(retry))
        .insert_header(("x-agent-key", "agent-key-of-this-test"));
    for (who, request, want) in [
        (
            "anonymous",
            test::TestRequest::post().uri(&fresh(retry)),
            401,
        ),
        ("the service credential", with_key, 401),
        ("an Editor", post(retry, &editor), 403),
    ] {
        let status = match test::try_call_service(&app, request.to_request()).await {
            Ok(reply) => reply.status(),
            Err(e) => e.as_response_error().status_code(),
        };
        assert_eq!(status, want, "retry as {who}");
    }

    // The summary stays public, and a second read adds no second snapshot.
    let mut ids = Vec::new();
    for _ in 0..2 {
        let res = test::call_service(&app, get("/api/kpi/summary", None).to_request()).await;
        assert_eq!(res.status(), 200);
        let body: serde_json::Value = test::read_body_json(res).await;
        let summary = body.get("data").unwrap_or(&body);
        ids.push(summary["tiles"][0]["snapshot_id"].as_i64().unwrap());
    }
    assert_eq!(ids[0], ids[1]);
    assert_eq!(
        kpi_repo
            .snapshot_count(KPI_AUGMENTATION_RATIO)
            .await
            .unwrap(),
        1
    );

    // The record of unsigned writes: newest first, one page at a time.
    for path in [
        "/api/ontology/classes",
        "/api/ontology/axioms",
        "/api/admin/sync",
    ] {
        let write = UnsignedWrite {
            actor: owner.public_key().to_hex(),
            surface: "ontology".into(),
            method: "POST".into(),
            path: path.into(),
            status: 200,
            body_sha256: "ab".repeat(32),
            body_bytes: 3,
            signed_decision: None,
        };
        roles.record_unsigned_write(write).await.unwrap();
    }
    let page = |query: &str| {
        let path = format!("/api/broker/decisions/unsigned-writes?{query}");
        test::call_service(&app, get(&path, Some(&owner)).to_request())
    };
    let first: serde_json::Value = test::read_body_json(page("limit=2").await).await;
    let paths = |page: &serde_json::Value| -> Vec<String> {
        let records = page["records"].as_array().unwrap().iter();
        records
            .map(|r| r["path"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(paths(&first), ["/api/admin/sync", "/api/ontology/axioms"]);
    let record = &first["records"][0];
    assert_eq!(record["actor"], owner.public_key().to_hex());
    assert_eq!(record["body_sha256"], "ab".repeat(32));
    assert!(record["at"].as_i64().unwrap() > 0);
    let before = first["next_before"].as_i64().unwrap();
    let last = page(&format!("limit=2&before={before}")).await;
    let last: serde_json::Value = test::read_body_json(last).await;
    assert_eq!(paths(&last), ["/api/ontology/classes"]);
    assert!(last["next_before"].is_null());
}
