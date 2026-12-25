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
            // ADR-060: the size of the caller's view, so a hidden node counts as none.
            let size = crate::handlers::graph_access::view_size(&graph_data, pubkey, filter_on);
            let (nodes, edges) = (size.nodes, size.edges);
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

#[cfg(all(test, feature = "gpu"))]
mod engine_line_tests {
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
}
