#[cfg(feature = "gpu")]
use crate::actors::messages::GetGPUStatus;
use crate::actors::messages::{GetGraphData, GetSettings};
use crate::ok_json;
use crate::AppState;
use actix_web::{web, HttpResponse, Result};
use chrono::Utc;
use log::{error, info};
use serde::{Deserialize, Serialize};
use tokio::time::Duration;

#[derive(Serialize, Deserialize)]
pub struct PhysicsSimulationStatus {
    status: String,
    details: String,
    timestamp: String,
}

/// The node, edge and metadata counts a health reply states, for the caller identified by
/// `pubkey`. `store_metadata` is the metadata store's row count.
pub(crate) fn caller_graph_counts(
    graph: &std::sync::Arc<visionclaw_domain::models::graph::GraphData>,
    store_metadata: usize,
    pubkey: Option<&str>,
    filter_on: bool,
) -> (usize, usize, usize) {
    // ADR-060: a caller whose view hides nodes is told the counts of that view, so a hidden
    // node, its edges and its metadata row count as if they did not exist. A full-access
    // caller keeps the whole-graph numbers and the metadata store's own row count.
    if crate::handlers::graph_access::gate_for_graph_with(graph, pubkey, filter_on).is_none() {
        return (graph.nodes.len(), graph.edges.len(), store_metadata);
    }
    let c = crate::handlers::graph_access::visible_counts(graph, pubkey, filter_on);
    (c.nodes, c.edges, c.metadata)
}

pub async fn check_physics_simulation(
    app_state: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    let pubkey = crate::handlers::graph_access::caller_pubkey(&caller);
    let current_time = Utc::now();

    let (status, diagnostics) = match get_physics_diagnostics(&app_state, pubkey).await {
        Ok((s, d)) => (s, d),
        Err(e) => {
            error!("Failed to get physics diagnostics: {}", e);
            ("error".to_string(), format!("Diagnostics failed: {}", e))
        }
    };

    info!(
        "Physics simulation diagnostic check at {}: {}",
        current_time, diagnostics
    );

    ok_json!(PhysicsSimulationStatus {
        status,
        details: diagnostics,
        timestamp: current_time.to_rfc3339(),
    })
}

async fn get_physics_diagnostics(
    app_state: &web::Data<AppState>,
    pubkey: Option<&str>,
) -> Result<(String, String), String> {
    let mut diagnostics = Vec::new();
    let mut status = "healthy".to_string();
    let filter_on = visionclaw_domain::utils::visibility_filter::filter_enabled();

    match tokio::time::timeout(
        Duration::from_secs(3),
        app_state.graph_service_addr.send(GetGraphData),
    )
    .await
    {
        Ok(Ok(Ok(graph_data))) => {
            let (nodes, edges, _) = caller_graph_counts(&graph_data, 0, pubkey, filter_on);
            diagnostics.push(format!("Graph: {} nodes, {} edges", nodes, edges));
            if nodes == 0 {
                status = "warning".to_string();
                diagnostics.push("No nodes in graph".to_string());
            }
        }
        Ok(Ok(Err(e))) => {
            status = "error".to_string();
            diagnostics.push(format!("Graph service error: {}", e));
        }
        Ok(Err(_)) => {
            status = "error".to_string();
            diagnostics.push("Graph service actor not responding".to_string());
        }
        Err(_) => {
            status = "error".to_string();
            diagnostics.push("Graph service timeout".to_string());
        }
    }

    #[cfg(feature = "gpu")]
    if let Some(gpu_compute_addr) = app_state.get_gpu_compute_addr().await {
        match tokio::time::timeout(Duration::from_secs(2), gpu_compute_addr.send(GetGPUStatus))
            .await
        {
            Ok(Ok(gpu_status)) => {
                diagnostics.push(gpu_line(&gpu_status));
            }
            Ok(Err(e)) => {
                diagnostics.push(format!("GPU compute error: {}", e));
                if status == "healthy" {
                    status = "degraded".to_string();
                }
            }
            _ => {
                diagnostics.push("GPU compute not responding".to_string());
                if status == "healthy" {
                    status = "degraded".to_string();
                }
            }
        }
    } else {
        diagnostics.push("GPU compute not available - using CPU fallback".to_string());
    }

    let physics_info = check_physics_parameters(app_state).await;
    diagnostics.push(physics_info);

    let full_diagnostics = diagnostics.join("; ");
    Ok((status, full_diagnostics))
}

/// The engine's node count is left out: it is that of the whole graph, whoever asks (ADR-060).
#[cfg(feature = "gpu")]
fn gpu_line(status: &crate::actors::messages::GPUStatus) -> String {
    format!(
        "GPU compute: available, initialised: {}, failures: {}, iterations: {}",
        status.is_initialized, status.failure_count, status.iteration_count
    )
}

async fn check_physics_parameters(app_state: &web::Data<AppState>) -> String {
    // Try to read actual physics settings from OptimizedSettingsActor
    match tokio::time::timeout(
        Duration::from_secs(2),
        app_state.settings_addr.send(GetSettings),
    )
    .await
    {
        Ok(Ok(Ok(settings))) => {
            let physics = &settings.visualisation.graphs.knowledge.physics;
            let gravity = physics.gravity;
            let damping = physics.damping;
            let spring_k = physics.spring_k;

            if gravity < 0.0 || gravity > 1.0 {
                return format!("Invalid gravity value: {}", gravity);
            }
            if damping < 0.0 || damping > 1.0 {
                return format!("Invalid damping value: {}", damping);
            }
            if spring_k < 0.0 || spring_k > 1.0 {
                return format!("Invalid spring strength: {}", spring_k);
            }

            format!(
                "Physics params OK (gravity: {}, damping: {}, spring: {})",
                gravity, damping, spring_k
            )
        }
        _ => {
            // Fallback to hardcoded defaults when settings actor is unavailable
            let gravity = 0.08;
            let damping = 0.92;
            let spring_k = 0.3;

            if gravity < 0.0 || gravity > 1.0 {
                return "Invalid gravity value [fallback]".to_string();
            }
            if damping < 0.0 || damping > 1.0 {
                return "Invalid damping value [fallback]".to_string();
            }
            if spring_k < 0.0 || spring_k > 1.0 {
                return "Invalid spring strength [fallback]".to_string();
            }

            format!(
                "Physics params OK (gravity: {}, damping: {}, spring: {} [fallback])",
                gravity, damping, spring_k
            )
        }
    }
}

/// Liveness probe — returns 200 immediately with no system checks.
/// Mount at `/healthz` (outside `/api` scope) for Kubernetes/Docker probes.
pub async fn liveness_probe() -> HttpResponse {
    HttpResponse::Ok().json(serde_json::json!({"status": "alive"}))
}

/// Readiness probe — returns 200 if the application is ready to serve traffic,
/// 503 if critical subsystems (e.g. Oxigraph store) are unavailable.
pub async fn readiness_probe(app_state: web::Data<AppState>) -> HttpResponse {
    if let Some(reason) = app_state.get_degraded_reason() {
        HttpResponse::ServiceUnavailable().json(serde_json::json!({
            "status": "not_ready",
            "reason": reason,
        }))
    } else {
        HttpResponse::Ok().json(serde_json::json!({"status": "ready"}))
    }
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        // `GET /api/health` itself is `api_handler::health_check`. Everything under this prefix is
        // open to a caller who has not signed in (`rbac_gate`), so nothing here may start a
        // process or change state: see `api_routes::tests`.
        web::scope("/health").route("/physics", web::get().to(check_physics_simulation)),
    )
    // Lightweight probe endpoints under /api for back-compat. The canonical
    // root-level /healthz and /readyz (k8s/Docker convention) are registered
    // directly on the App in main.rs.
    .route("/healthz", web::get().to(liveness_probe))
    .route("/readyz", web::get().to(readiness_probe));
}

#[cfg(test)]
mod caller_count_tests {
    use super::caller_graph_counts;
    use std::sync::Arc;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::graph::GraphData;
    use visionclaw_domain::models::metadata::Metadata;
    use visionclaw_domain::models::node::Node;

    /// Public 0 and 1 joined by an edge; when `with_hidden`, a hidden 2 with an edge to 0 and a
    /// metadata row of its own.
    fn graph(with_hidden: bool) -> Arc<GraphData> {
        let mut g = GraphData::default();
        for id in 0..if with_hidden { 3 } else { 2 } {
            let mut node = Node::new_with_id(format!("p{id}.md"), None);
            node.id = id;
            if id < 2 {
                node.metadata.insert("public".into(), "true".into());
            }
            g.metadata.insert(format!("p{id}.md"), Metadata::default());
            g.nodes.push(node);
        }
        g.edges.push(Edge::new(0, 1, 1.0));
        if with_hidden {
            g.edges.push(Edge::new(0, 2, 1.0));
        }
        Arc::new(g)
    }

    #[test]
    fn health_counts_a_hidden_node_exactly_as_one_that_does_not_exist() {
        let store_rows = |g: &GraphData| g.metadata.len();
        let with = graph(true);
        let without = graph(false);
        assert_eq!(
            caller_graph_counts(&with, store_rows(&with), None, true),
            caller_graph_counts(&without, store_rows(&without), None, true),
        );
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_engine_line_does_not_tell_how_many_nodes_it_lays_out() {
        let line = super::gpu_line(&crate::actors::messages::GPUStatus {
            is_initialized: true,
            failure_count: 2,
            iteration_count: 412,
            num_nodes: 987_654,
        });
        assert!(line.contains("failures: 2, iterations: 412"), "{line}");
        assert!(!line.contains("987654"), "{line}");
    }

    #[test]
    fn a_full_access_caller_still_gets_whole_graph_health_counts() {
        let g = graph(true);
        assert_eq!(caller_graph_counts(&g, 3, None, false), (3, 2, 3));
    }
}
