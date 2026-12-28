//! The route table: every route the server mounts, in registration order.
//!
//! `main.rs` calls [`mount`] and adds no route of its own. The table lives in the library, not in
//! the binary, so that the tests below, and `tests/speech_socket_auth.rs` over real connections,
//! can enumerate the very tree the server mounts and refuse a route that would be open to an
//! unsigned caller by accident.

use actix_web::middleware::from_fn;
use actix_web::web;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::handlers::candidate_handler::{self, CoAnalysis};
use crate::handlers::{
    self, admin_rbac_handler, admin_sync_handler, api_handler, bots_visualization_handler,
    client_log_handler, consolidated_health_handler, graph_export_handler, metrics_handler,
    retired_handler, validation_handler,
};
use crate::middleware::classes_of_one_moment::classes_of_one_moment;
use crate::middleware::listed_sockets::listed_sockets_only;
use crate::middleware::{PublicDemoGuard, RateLimit, RbacGate};

/// Mount every route of the server: [`configure_root`], and [`configure`] under `/api` behind the
/// two guards of that scope. In front of all of them, an upgrade to a route that is not a listed
/// socket is refused.
///
/// `co_analysis` is there only while that experiment is on (ADR-2279). Without it no route of it
/// is mounted, so its paths answer as any unknown path does.
///
/// This takes every path, so a route registered after it is never reached.
pub fn mount(
    cfg: &mut web::ServiceConfig,
    graph_export: web::Data<graph_export_handler::GraphExportHandler>,
    memory_cloud_query_limit: RateLimit,
    co_analysis: Option<web::Data<CoAnalysis>>,
) {
    let gate = match co_analysis {
        Some(_) => RbacGate::from_env().serving_candidates(),
        None => RbacGate::from_env(),
    };
    let api = web::scope("/api")
        // An ontology read during which a sync changed the classes answers 503.
        .wrap(from_fn(classes_of_one_moment))
        // With PUBLIC_DEMO=read-only every mutating method answers 403. Off by default.
        .wrap(PublicDemoGuard::from_env())
        // The central gate (ADR-142): who may call what, `rbac_gate::required_level`.
        .wrap(gate)
        .configure(|cfg| {
            if let Some(co_analysis) = co_analysis {
                candidate_handler::configure(cfg, co_analysis);
            }
        })
        .configure(|cfg| configure(cfg, graph_export, memory_cloud_query_limit));
    cfg.service(
        web::scope("")
            .wrap(from_fn(listed_sockets_only))
            .configure(configure_root)
            .service(api),
    );
}

/// Mount every route outside `/api` on `cfg`. The RBAC gate does not cover these: a socket is
/// admitted by `ws_upgrade::admit`, a payment route checks its caller itself, and the rest are
/// listed in the tests below with the reason they are open.
pub fn configure_root(cfg: &mut web::ServiceConfig) {
    #[cfg(feature = "solid-pod-embed")]
    cfg.configure(handlers::pay_handler::configure_pay_routes);
    cfg
        // Root-level k8s/Docker probes (the /api/* variants are kept for back-compat)
        .route(
            "/healthz",
            web::get().to(consolidated_health_handler::liveness_probe),
        )
        .route(
            "/readyz",
            web::get().to(consolidated_health_handler::readiness_probe),
        )
        .route(
            "/wss",
            web::get().to(handlers::socket_flow_handler::socket_flow_handler),
        )
        // ADR-059 §1: signed inbound agent_action ingest
        .route(
            "/wss/agent-events",
            web::get().to(crate::agent_events::agent_events_ws),
        )
        .route(
            "/ws/speech",
            web::get().to(handlers::speech_socket_handler::speech_socket_handler),
        )
        // Withdrawn (ADR-2238): answers 410 and upgrades nobody.
        .route(
            retired_handler::MCP_RELAY,
            web::to(retired_handler::mcp_relay),
        )
        .route(
            "/ws/client-messages",
            web::get().to(handlers::client_messages_handler::websocket_client_messages),
        )
        // PRD-008 §5.3: XR presence, multi-user sync for the headset client
        .route(
            "/ws/presence",
            web::get().to(handlers::presence_handler::ws_presence),
        )
        // OpenAPI/Swagger documentation
        .service(
            SwaggerUi::new("/swagger-ui/{_:.*}")
                .url("/api-docs/openapi.json", crate::openapi::ApiDoc::openapi()),
        );
}

/// Mount every `/api` route on `cfg`. `graph_export` and `memory_cloud_query_limit` hold state
/// shared by all workers, so the caller builds them once.
pub fn configure(
    cfg: &mut web::ServiceConfig,
    graph_export: web::Data<graph_export_handler::GraphExportHandler>,
    memory_cloud_query_limit: RateLimit,
) {
    cfg
        // Client logs route - registered early to avoid scope conflicts
        .route(
            "/client-logs",
            web::post().to(client_log_handler::handle_client_logs),
        )
        // ADR-142: RBAC admin management surface (/api/admin/rbac/*)
        .configure(admin_rbac_handler::configure_routes)
        .service(
            web::scope("/settings")
                .wrap(RateLimit::per_minute(60))
                .configure(crate::settings::api::configure_routes),
        )
        // WS-9: register /ontology/derived BEFORE api_handler::config.
        // actix scopes match in registration order by path segment, and
        // the /ontology scope (inside api_handler::config) would otherwise
        // shadow /ontology/derived → 404. Registering the more-specific
        // scope first lets /api/ontology/derived match correctly while
        // /api/ontology/* still falls through to the /ontology scope.
        .configure(handlers::configure_ontology_derived_routes)
        // RES-d fix: /ontology/class-count MUST also be registered BEFORE
        // api_handler::config for the SAME reason — the broad /ontology
        // scope inside api_handler::ontology::config matches the
        // /ontology/class-count prefix and, finding no inner route, 404s
        // without falling through (actix does not fall through a matched
        // scope prefix). Registered here as the more-specific scope, the
        // canon DriftCounter's GET /api/ontology/class-count is reachable.
        // (Guarded by tests/resd_class_count_route.rs.)
        .configure(handlers::configure_ontology_class_count_routes)
        // The link an export returns. Before api_handler::config for the same
        // reason: the `/graph` scope there would answer 404.
        .configure(|cfg| graph_export_handler::configure_download(cfg, graph_export.clone()))
        .configure(api_handler::config)
        .configure(retired_handler::config)
        .configure(admin_sync_handler::configure_routes)
        .configure(validation_handler::config)
        // Pipeline admin routes removed (SQLite-specific handlers deleted in Oxigraph migration, ADR-11)
        // Cypher query endpoint removed (handler deleted in Oxigraph migration, ADR-11)
        // Phase 5: Hexagonal architecture handlers
        .configure(handlers::configure_schema_routes)
        .configure(handlers::configure_nl_query_routes)
        .configure(handlers::configure_jev_routes)
        .configure(handlers::configure_pathfinding_routes)
        .configure(handlers::configure_semantic_routes)
        // ADR-2066: `/api/inference/*` removed. Every handler in the
        // Phase 7 inference stack extracted an `InferenceService` that
        // was never registered as app data, so each route 500'd at the
        // extractor. The live reasoning path is
        // `GitHubSyncService::run_post_sync_reasoning`, untouched.
        // Health and monitoring
        .configure(consolidated_health_handler::configure_routes)
        // Observability metrics endpoint
        .configure(metrics_handler::configure_routes)
        .service(web::scope("/bots").configure(api_handler::bots::config))
        .configure(bots_visualization_handler::configure_routes)
        .configure(|cfg| graph_export_handler::configure_routes(cfg, graph_export))
        // Ontology agent tools (MCP surface)
        .configure(handlers::configure_ontology_agent_routes)
        // Governed decision records + bounded trace (PRD-022 W-B /
        // ADR-048): /api/decisions/record is authed like /propose.
        .configure(handlers::configure_decision_routes)
        // Solid Pod (embedded solid-pod-rs)
        .configure(handlers::configure_solid_routes)
        // Gaussian splat assets, content-addressed (ADR-2170)
        .configure(handlers::configure_splat_routes)
        // Image generation via ComfyUI (Flux2)
        .configure(handlers::configure_image_gen_routes)
        // Memory flash events (RuVector access → WS broadcast to power users)
        .configure(handlers::configure_memory_flash_routes)
        // Live memory cloud: stratified snapshot, vectors, sidecar
        // query, health + recall probe (shared state installed below)
        .configure(handlers::configure_memory_cloud_routes(
            memory_cloud_query_limit,
        ))
        // Enrichment-proposals broker write-back (governance decisions)
        .configure(handlers::configure_enrichment_proposals_routes)
        // (WS-9 derived ontology graphs registered earlier — before
        // api_handler::config — to avoid the /ontology scope shadowing it.)
        // Broker inbox read surface (WS-12) — agentbox broker-bridge
        .configure(handlers::configure_broker_inbox_routes)
        // GOV-4: git-ingest write-back (`/api/ingest/writeback`) —
        // adapts the agentbox git-bridge WriteBackSaga POST onto the
        // shared enrichment-decide core (was unregistered → 404).
        .configure(handlers::configure_ingest_writeback_routes)
        // RES-a: LivenessHarness — /api/canary/{register,observe,status}
        .configure(handlers::configure_liveness_routes)
        // REC-4 (ADR-043 resurrection): four-KPI dashboard —
        // /api/kpi/{summary,lineage}
        .configure(handlers::configure_kpi_routes)
        // REC-10 (PRD-023 WP-12): Insight Ingestion Loop v1 —
        // /api/insight-loop/trace[/{case_id}] (Mesh Velocity source)
        .configure(handlers::configure_insight_loop_routes)
        // REC-11 (PRD-023 WP-12): data-moat unified provenance trace —
        // /api/trace (joins agent-events + broker decisions on did:nostr)
        .configure(handlers::configure_trace_routes)
        // (RES-d /ontology/class-count registered EARLIER — before
        // api_handler::config — so the broad /ontology scope does not
        // shadow it to a 404. See the WS-9/RES-d note above.)
        // Layout mode system (ADR-031)
        .configure(handlers::configure_layout_routes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::socket_flow_handler::ws_upgrade::SOCKET_ROUTES;
    use crate::middleware::rbac_gate::required_level;
    use actix_web::http::Method;
    use actix_web::introspection::IntrospectionTree;
    use actix_web::{test, App, HttpResponse};
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    /// Every non-GET route an unsigned caller can reach under `/api`, and why it must be open.
    /// A route belongs here only if the caller cannot be asked for a credential first.
    const OPEN_WRITES: &[(&str, &str, &str)] = &[
        (
            "POST",
            "/api/ontology-agent/propose",
            "changes nothing: retired, always answers 410",
        ),
        (
            "POST",
            "/api/auth/nostr",
            "login: the body is itself a signed Nostr event",
        ),
        (
            "DELETE",
            "/api/auth/nostr",
            "logout: refused unless the body carries the live session token",
        ),
        (
            "POST",
            "/api/auth/nostr/verify",
            "checks the session token in the body; changes nothing",
        ),
        (
            "POST",
            "/api/auth/nostr/refresh",
            "refused unless the body carries the live session token",
        ),
        (
            "POST",
            "/api/auth/nostr/api-keys",
            "carries its own RequireAuth; acts only on the caller's record",
        ),
        (
            "POST",
            "/api/auth/nostr/session-key",
            "the handler verifies a NIP-98 signature by the owner key",
        ),
        (
            "DELETE",
            "/api/auth/nostr/session-key",
            "the handler verifies a NIP-98 signature",
        ),
    ];

    /// Every GET an unsigned caller can reach under a public prefix. Each was read for side
    /// effects; the text says what, if anything, the handler does besides answer. A GET that
    /// changes state or starts a process does not belong under a public prefix.
    const OPEN_READS: &[(&str, &str)] = &[
        (
            "/api/analytics/ws",
            "a socket: signs its caller in before it opens",
        ),
        (
            "/api/ontology/ws",
            "a socket: signs its caller in before it opens",
        ),
        (
            "/api/solid/.notifications",
            "a socket: signs its caller in before it opens",
        ),
        (
            "/api/visualization/agents/ws",
            "a socket: signs its caller in before it opens",
        ),
        (
            "/api/auth/nostr/api-keys",
            "carries its own RequireAuth; reads the caller's record",
        ),
        (
            "/api/auth/nostr/power-user-status",
            "reads the feature lists; a NIP-98 header, if sent, is spent in the replay cache",
        ),
        (
            "/api/auth/nostr/features",
            "reads the feature lists; replay cache as above",
        ),
        (
            "/api/auth/nostr/features/{feature}",
            "reads the feature lists; replay cache as above",
        ),
        ("/api/health", "reads the version; logs one line"),
        (
            "/api/health/physics",
            "asks the graph, GPU and settings actors for their state; logs one line",
        ),
        ("/api/healthz", "constant answer"),
        ("/api/readyz", "reads the degraded flag"),
    ];

    async fn list_routes(tree: web::Data<IntrospectionTree>) -> HttpResponse {
        HttpResponse::Ok()
            .content_type("application/json")
            .body(tree.report_as_json())
    }

    /// Every route outside `/api` that is not a socket and that an unsigned caller can use. The
    /// RBAC gate does not reach these. As above, the text says what the handler does.
    const OPEN_ROOT: &[(&str, &str, &str)] = &[
        (
            "GET",
            "/healthz",
            "constant answer, for the container probe",
        ),
        (
            "GET",
            "/readyz",
            "reads the degraded flag, for the container probe",
        ),
        ("GET", "/swagger-ui/{_:.*}", "static API documentation"),
        (
            "ANY",
            "/ws/mcp-relay",
            "withdrawn: always answers 410 and upgrades nobody",
        ),
        ("GET", "/api-docs/openapi.json", "static API documentation"),
        #[cfg(feature = "solid-pod-embed")]
        (
            "GET",
            "/pay/.info",
            "whether payments are on, and the currency",
        ),
        #[cfg(feature = "solid-pod-embed")]
        ("GET", "/pay/.costs", "the price list"),
        #[cfg(feature = "solid-pod-embed")]
        (
            "POST",
            "/pay/.deposit",
            "changes nothing: always answers 403 or 501",
        ),
    ];

    /// Everything the server mounts, with nothing behind it.
    async fn mount_all(cfg_dir: &std::path::Path) -> impl FnOnce(&mut web::ServiceConfig) {
        let shares = Arc::new(
            crate::adapters::SqliteShareRepository::open(&cfg_dir.join("shares.sqlite3"))
                .await
                .unwrap(),
        );
        let graph_export = web::Data::new(graph_export_handler::GraphExportHandler::new(
            cfg_dir.to_path_buf(),
            shares,
        ));
        let limit = handlers::memory_cloud_query_rate_limit(60);
        move |cfg| mount(cfg, graph_export, limit, None)
    }

    /// `(path, methods)` for every route the server mounts. No methods means the route answers
    /// all of them.
    async fn mounted_routes() -> Vec<(String, Vec<String>)> {
        let dir = tempfile::tempdir().unwrap();
        let app = test::init_service(
            App::new()
                .route("/routes", web::get().to(list_routes))
                .configure(mount_all(dir.path()).await),
        )
        .await;
        let resp =
            test::call_service(&app, test::TestRequest::get().uri("/routes").to_request()).await;
        let report: Vec<serde_json::Value> = test::read_body_json(resp).await;
        let mut routes = BTreeMap::<String, BTreeSet<String>>::new();
        for item in &report {
            if item["resource_type"] != "resource" {
                continue;
            }
            let path = item["full_path"].as_str().unwrap().to_owned();
            let methods = item["methods"].as_array().unwrap().iter();
            routes
                .entry(path)
                .or_default()
                .extend(methods.map(|m| m.as_str().unwrap().to_owned()));
        }
        routes
            .into_iter()
            .map(|(path, methods)| (path, methods.into_iter().collect()))
            .collect()
    }

    /// Mounted `(method, path)` pairs, inside or outside `/api`. A route that names no method
    /// answers `ANY`.
    async fn mounted(in_api: bool) -> BTreeSet<(String, String)> {
        let mut found = BTreeSet::new();
        for (path, methods) in mounted_routes().await {
            if path == "/routes" || path.starts_with("/api/") != in_api {
                continue;
            }
            if methods.is_empty() {
                found.insert(("ANY".to_owned(), path));
            } else {
                found.extend(methods.into_iter().map(|m| (m, path.clone())));
            }
        }
        found
    }

    /// Routes under `/api` the RBAC gate waves through with anonymous reads switched OFF, i.e. those that are
    /// open because of their prefix alone.
    async fn open_routes() -> BTreeSet<(String, String)> {
        mounted(true)
            .await
            .into_iter()
            .filter(|(method, path)| {
                let probe = Method::from_bytes(method.as_bytes()).unwrap();
                required_level(&probe, path, false).is_none()
            })
            .collect()
    }

    #[actix_web::test]
    async fn the_route_list_is_the_real_one() {
        let routes = mounted_routes().await;
        assert!(routes.len() > 150, "only {} routes seen", routes.len());
        for known in ["/api/client-logs", "/api/settings/physics", "/api/config"] {
            assert!(routes.iter().any(|(p, _)| p == known), "{known} not seen");
        }
    }

    #[actix_web::test]
    async fn no_unlisted_write_is_open_to_an_unsigned_caller() {
        let found: BTreeSet<_> = open_routes()
            .await
            .into_iter()
            .filter(|(method, _)| method != "GET")
            .collect();
        let listed: BTreeSet<_> = OPEN_WRITES
            .iter()
            .map(|(m, p, _)| (m.to_string(), p.to_string()))
            .collect();
        assert_eq!(
            found, listed,
            "a non-GET route under a public prefix needs a reason in OPEN_WRITES, or a prefix \
             the gate protects"
        );
    }

    /// A retired route says it is gone, whoever asks: an unsigned caller is not
    /// sent to look for a fault in its credentials first (ADR-2116).
    #[actix_web::test]
    async fn the_retired_proposal_route_says_it_is_gone_to_an_unsigned_caller() {
        let dir = tempfile::tempdir().unwrap();
        let app = test::init_service(App::new().configure(mount_all(dir.path()).await)).await;
        let request = test::TestRequest::post()
            .uri("/api/ontology-agent/propose")
            .to_request();
        let status = match test::try_call_service(&app, request).await {
            Ok(reply) => reply.status(),
            Err(e) => e.as_response_error().status_code(),
        };
        assert_eq!(status, 410);
    }

    /// The gate is in front of the tree the server mounts, whatever the handler behind it does.
    #[actix_web::test]
    async fn an_unsigned_write_is_refused_by_the_gate() {
        let dir = tempfile::tempdir().unwrap();
        let nostr = crate::services::nostr_service::NostrService::new();
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(nostr))
                .configure(mount_all(dir.path()).await),
        )
        .await;
        let open = open_routes().await;
        let (mut tried, mut wrong) = (0, Vec::new());
        for (method, path) in mounted(true).await {
            if method == "GET" || method == "ANY" || open.contains(&(method.clone(), path.clone()))
            {
                continue;
            }
            tried += 1;
            let request = test::TestRequest::with_uri(&with_values(&path))
                .method(Method::from_bytes(method.as_bytes()).unwrap());
            let status = match test::try_call_service(&app, request.to_request()).await {
                Ok(reply) => reply.status(),
                Err(e) => e.as_response_error().status_code(),
            };
            if status != 401 {
                wrong.push(format!("{method} {path}: {status}"));
            }
        }
        assert!(tried > 80, "only {tried} routes tried");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// `path` with a value for each parameter.
    fn with_values(path: &str) -> String {
        regex::Regex::new(r"\{[^}]*\}")
            .unwrap()
            .replace_all(path, "1")
            .into_owned()
    }

    #[actix_web::test]
    async fn every_open_read_has_been_reviewed_for_side_effects() {
        let found: BTreeSet<_> = open_routes()
            .await
            .into_iter()
            .filter(|(method, _)| method == "GET")
            .map(|(_, path)| path)
            .collect();
        let listed: BTreeSet<_> = OPEN_READS.iter().map(|(p, _)| p.to_string()).collect();
        assert_eq!(
            found, listed,
            "read the handler for side effects, then state them in OPEN_READS"
        );
    }

    fn socket_paths() -> BTreeSet<String> {
        SOCKET_ROUTES.iter().map(|r| r.path.to_owned()).collect()
    }

    /// A handler asks `ws_upgrade::admit`, which refuses a path that is not in `SOCKET_ROUTES`,
    /// and nothing else can start a socket (`ws_upgrade::tests`). So the table and the mounted
    /// routes must be the same set.
    #[actix_web::test]
    async fn the_mounted_sockets_are_the_ones_in_the_shared_table() {
        let mut mounted_gets: BTreeSet<String> = BTreeSet::new();
        for in_api in [false, true] {
            for (method, path) in mounted(in_api).await {
                if method == "GET" || method == "ANY" {
                    mounted_gets.insert(path);
                }
            }
        }
        let table = socket_paths();
        let missing: Vec<_> = table.difference(&mounted_gets).collect();
        assert!(missing.is_empty(), "in the table, not mounted: {missing:?}");

        let named_like_a_socket = |path: &str| {
            path.split('/')
                .any(|s| matches!(s, "ws" | "wss" | "websocket" | ".notifications"))
        };
        let strays: Vec<_> = mounted_gets
            .iter()
            .filter(|p| named_like_a_socket(p) && !table.contains(*p))
            .filter(|p| !retired_handler::WITHDRAWN_SOCKETS.contains(&p.as_str()))
            .collect();
        assert!(strays.is_empty(), "mounted, not in the table: {strays:?}");
    }

    #[cfg(feature = "solid-pod-embed")]
    const PAY_BODIES: &[(&str, &str)] = &[
        (
            "/pay/.sell",
            r#"{"sell_currency":"a","sell_amount":1,"buy_currency":"b","price":1}"#,
        ),
        ("/pay/.swap", r#"{"order_id":"x"}"#),
        ("/pay/.pool/swap", r#"{"from_currency":"a","amount":1}"#),
        (
            "/pay/.pool/liquidity",
            r#"{"currency_a":"a","currency_b":"b","amount_a":1,"amount_b":1}"#,
        ),
        ("/pay/.estimate", r#"{"endpoint":"/api/inference/run"}"#),
    ];

    /// Outside `/api` a route is a socket of the shared table, or listed as open, or refuses an
    /// unsigned caller when payments are on. A new route that is none of these fails here.
    #[actix_web::test]
    async fn every_route_outside_api_is_a_socket_or_open_for_a_reason_or_signed() {
        let sockets = socket_paths();
        let open: BTreeSet<_> = OPEN_ROOT
            .iter()
            .map(|(m, p, _)| (m.to_string(), p.to_string()))
            .collect();
        let mounted = mounted(false).await;
        let gone: Vec<_> = open.difference(&mounted).collect();
        assert!(gone.is_empty(), "in OPEN_ROOT, not mounted: {gone:?}");
        let rest: Vec<_> = mounted
            .into_iter()
            .filter(|r| !open.contains(r) && !(r.0 == "GET" && sockets.contains(&r.1)))
            .collect();

        #[cfg(not(feature = "solid-pod-embed"))]
        assert!(rest.is_empty(), "unclassified: {rest:?}");
        #[cfg(feature = "solid-pod-embed")]
        {
            use crate::handlers::pay_handler::{FsExchangeStore, FsPaymentStore, VcPayConfig};
            let dir = tempfile::tempdir().unwrap();
            let config = VcPayConfig {
                enabled: true,
                ledger_dir: dir.path().to_path_buf(),
                ..Default::default()
            };
            let app = test::init_service(
                App::new()
                    .app_data(web::Data::new(config))
                    .app_data(web::Data::new(Arc::new(
                        FsPaymentStore::new(dir.path()).unwrap(),
                    )))
                    .app_data(web::Data::new(Arc::new(
                        FsExchangeStore::new(dir.path()).unwrap(),
                    )))
                    .configure(configure_root),
            )
            .await;
            for (method, path) in rest {
                let body = PAY_BODIES.iter().find(|(p, _)| *p == path).map(|b| b.1);
                let request =
                    test::TestRequest::with_uri(&path.replace("{resource_path:.*}", "a/resource"))
                        .method(Method::from_bytes(method.as_bytes()).unwrap())
                        .insert_header(("Content-Type", "application/json"))
                        .set_payload(body.unwrap_or_default());
                let got = test::call_service(&app, request.to_request())
                    .await
                    .status();
                assert_eq!(
                    got, 401,
                    "{method} {path} answers an unsigned caller: check the caller, or list it in \
                     OPEN_ROOT with a reason"
                );
            }
        }
    }

    /// The tests above see only what `mount` mounts, gate included.
    #[::core::prelude::v1::test]
    fn main_mounts_everything_with_one_call() {
        let main = include_str!("main.rs");
        let app = main.split("App::new()").nth(1).unwrap();
        let app = app.split(".bind(").next().unwrap();
        for own in [".route(", ".service(", ".default_service(", "web::scope("] {
            assert!(!app.contains(own), "{own}: add it to api_routes");
        }
        assert_eq!(app.matches(".configure(").count(), 1, "only `mount`");
        assert_eq!(app.matches("api_routes::mount(").count(), 1);
    }

    /// The layer itself is tested in `tests/classes_of_pages_not_loaded.rs`. This reads the source: that
    /// it lies over all of `/api`, and that the report on the socket goes through it too.
    #[::core::prelude::v1::test]
    fn a_read_that_a_sync_overtakes_is_withheld_everywhere() {
        let table = include_str!("api_routes.rs");
        let table = table.split("web::scope(\"/api\")").nth(1).unwrap();
        let api = table.split(".configure(").next().unwrap();
        assert!(api.contains(".wrap(from_fn(classes_of_one_moment))"));
        let socket = include_str!("handlers/socket_flow_handler/filter_auth.rs");
        assert_eq!(socket.matches("report_reader(").count(), 1);
        assert_eq!(socket.matches("unless_overtaken(").count(), 1);
    }

    /// The relay routes ran `docker exec` for any caller. They are gone, not merely guarded.
    #[actix_web::test]
    async fn the_mcp_relay_routes_are_gone() {
        let paths: Vec<String> = mounted_routes().await.into_iter().map(|r| r.0).collect();
        let relay: Vec<_> = paths
            .iter()
            .filter(|p| p.starts_with("/api/health/mcp"))
            .collect();
        assert!(relay.is_empty(), "still mounted: {relay:?}");
    }

    /// `/ws/mcp-relay` was withdrawn: it says so, to an upgrade as to any other request, and
    /// upgrades nobody.
    #[actix_web::test]
    async fn the_withdrawn_relay_socket_answers_410() {
        let dir = tempfile::tempdir().unwrap();
        let app = test::init_service(App::new().configure(mount_all(dir.path()).await)).await;
        for upgrade in [false, true] {
            let mut req = test::TestRequest::get().uri("/ws/mcp-relay");
            if upgrade {
                req = req
                    .insert_header(("Connection", "Upgrade"))
                    .insert_header(("Upgrade", "websocket"));
            }
            let res = test::call_service(&app, req.to_request()).await;
            assert_eq!(res.status(), 410, "upgrade: {upgrade}");
            let body: serde_json::Value = test::read_body_json(res).await;
            assert_eq!(body["code"], "feature_withdrawn");
        }
    }

    /// The auto-balance notices had no producer: their route is gone.
    #[actix_web::test]
    async fn no_route_answers_auto_balance_notices() {
        let paths = mounted_routes().await;
        assert!(paths.iter().all(|r| !r.0.contains("auto-balance")));
    }
}
