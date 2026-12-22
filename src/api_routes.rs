//! The route table: every route the server mounts, in registration order.
//!
//! `main.rs` calls [`configure_root`] for the routes outside `/api`, then wraps the `/api` scope
//! in the public-demo guard and the RBAC gate and calls [`configure`]. The table lives in the library, not in the binary, so that the tests below can
//! enumerate the very tree the server mounts and refuse a route that would be open to an unsigned
//! caller by accident of its prefix.

use actix_web::web;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::handlers::{
    self, admin_rbac_handler, admin_sync_handler, api_handler, bots_visualization_handler,
    client_log_handler, consolidated_health_handler, graph_export_handler, metrics_handler,
    multi_mcp_websocket_handler, pages_handler, validation_handler, workspace_handler,
};
use crate::middleware::RateLimit;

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
        .route(
            "/ws/mcp-relay",
            web::get().to(handlers::mcp_relay_handler::mcp_relay_handler),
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
        .configure(api_handler::config)
        .configure(workspace_handler::config)
        .configure(admin_sync_handler::configure_routes)
        .configure(validation_handler::config)
        // Pipeline admin routes removed (SQLite-specific handlers deleted in Oxigraph migration, ADR-11)
        // Cypher query endpoint removed (handler deleted in Oxigraph migration, ADR-11)
        // Phase 5: Hexagonal architecture handlers
        .configure(handlers::configure_physics_routes)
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
        // Multi-MCP WebSocket
        .configure(multi_mcp_websocket_handler::configure_multi_mcp_routes)
        .service(web::scope("/pages").configure(pages_handler::config))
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
        (
            "POST",
            "/api/client-logs",
            "browser errors before sign-in; appends at most 1000 entries to the client log",
        ),
    ];

    /// Every GET an unsigned caller can reach under a public prefix. Each was read for side
    /// effects; the text says what, if anything, the handler does besides answer. A GET that
    /// changes state or starts a process does not belong under a public prefix.
    const OPEN_READS: &[(&str, &str)] = &[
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

    /// `(path, methods)` for every route the server mounts under `/api`. No methods means the
    /// route answers all of them.
    async fn mounted_routes() -> Vec<(String, Vec<String>)> {
        let dir = tempfile::tempdir().unwrap();
        let shares = Arc::new(
            crate::adapters::SqliteShareRepository::open(&dir.path().join("shares.sqlite3"))
                .await
                .unwrap(),
        );
        let graph_export = web::Data::new(graph_export_handler::GraphExportHandler::new(
            dir.path().to_path_buf(),
            shares,
        ));
        let limit = handlers::memory_cloud_query_rate_limit(60);
        let app = test::init_service(
            App::new()
                .service(
                    web::scope("/api").configure(|cfg| configure(cfg, graph_export.clone(), limit)),
                )
                .route("/routes", web::get().to(list_routes)),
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

    /// Routes the RBAC gate waves through with anonymous reads switched OFF, i.e. those that are
    /// open because of their prefix alone.
    async fn open_routes() -> BTreeSet<(String, String)> {
        let mut open = BTreeSet::new();
        for (path, methods) in mounted_routes().await {
            let methods = if methods.is_empty() {
                vec!["ANY".to_owned()]
            } else {
                methods
            };
            for method in methods {
                let probe = Method::from_bytes(method.as_bytes()).unwrap();
                if required_level(&probe, &path, false).is_none() {
                    open.insert((method, path.clone()));
                }
            }
        }
        open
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
}
