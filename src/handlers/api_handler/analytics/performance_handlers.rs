use actix_web::{web, HttpResponse, Result};
use log::{debug, error, info, warn};

use crate::actors::gpu::force_compute_actor::PhysicsStats;
use crate::actors::messages::{GetGPUStatus, GetPhysicsStats};
use crate::handlers::graph_access::caller_pubkey;
use crate::utils::unified_gpu_compute::ComputeMode;
use crate::AppState;
use crate::{ok_json, service_unavailable};

use super::caller::Caller;
use super::pathfinding::no_graph;
use super::types::{GPUPhysicsStats, StatsResponse, StressMajorizationStats, SystemMetrics};

/// Edges in the layout. The force actor counts entries of its adjacency, which holds every edge
/// from both ends.
pub(super) fn edge_count(stats: &PhysicsStats) -> u32 {
    stats.edges_count / 2
}

/// `stats` with the sizes the caller may know. The engine lays out the whole graph, so its counts
/// minus what somebody sees would be the number of pages hidden from them (ADR-060).
pub(super) async fn stats_for(
    caller: &Caller,
    mut stats: PhysicsStats,
) -> std::result::Result<PhysicsStats, String> {
    if let Some(view) = caller.partial_size().await? {
        stats.nodes_count = view.nodes as u32;
        // Adjacency entries, as the engine counts.
        stats.edges_count = 2 * view.edges as u32;
        stats.num_edges = stats.edges_count;
    }
    Ok(stats)
}

/// The physics part of the stats reply: what the force actor measured, and by name what it did
/// not. Its kinetic energy and total force are left out because it answers with estimates from
/// the settings while the GPU is busy, and nothing in the answer says which kind it is.
fn physics_stats_from(stats: &PhysicsStats, gpu_enabled: bool) -> GPUPhysicsStats {
    let unavailable = [
        "kinetic_energy",
        "total_forces",
        "kernel_mode",
        "num_constraints",
        "num_isolation_layers",
        "stress_majorization_interval",
        "last_stress_majorization",
        "has_advanced_features",
        "has_dual_graph_features",
        "has_visual_analytics_features",
        "stress_safety_stats",
    ];
    GPUPhysicsStats {
        iteration_count: stats.iteration_count,
        nodes_count: stats.nodes_count,
        edges_count: edge_count(stats),
        kinetic_energy: 0.0,
        total_forces: 0.0,
        gpu_enabled,
        compute_mode: format!("{:?}", stats.compute_mode),
        kernel_mode: String::new(),
        num_nodes: stats.nodes_count,
        num_edges: edge_count(stats),
        num_constraints: 0,
        num_isolation_layers: 0,
        stress_majorization_interval: 0,
        last_stress_majorization: 0,
        gpu_failure_count: stats.gpu_failure_count,
        has_advanced_features: false,
        has_dual_graph_features: false,
        has_visual_analytics_features: false,
        stress_safety_stats: StressMajorizationStats {
            unavailable: true,
            ..Default::default()
        },
        unavailable: unavailable.map(str::to_string).to_vec(),
    }
}

pub(crate) async fn calculate_network_metrics(
    _app_state: &AppState,
    physics_stats: &Option<GPUPhysicsStats>,
) -> (f32, f32, f32, f32, f32) {
    let active_nodes = physics_stats.as_ref().map(|s| s.nodes_count).unwrap_or(0) as f32;
    let active_edges = physics_stats.as_ref().map(|s| s.edges_count).unwrap_or(0) as f32;

    let bytes_per_node_per_frame = 38.0;
    let frames_per_second = 60.0;
    let seconds_per_minute = 60.0;

    let data_transfer_mb =
        (active_nodes * bytes_per_node_per_frame * frames_per_second * seconds_per_minute)
            / (1024.0 * 1024.0);

    let bandwidth_usage_mbps =
        (active_nodes * bytes_per_node_per_frame * frames_per_second * 8.0) / (1024.0 * 1024.0);

    let cost_per_gb = 0.09;
    let cost_per_mb = cost_per_gb / 1024.0;
    let network_cost_per_mb = cost_per_mb;

    let total_network_cost = data_transfer_mb * network_cost_per_mb;

    let base_latency = 15.0;
    let complexity_factor = (active_edges / (active_nodes + 1.0)).min(10.0);
    let network_latency_ms = base_latency + (complexity_factor * 2.0);

    let base_mcp_latency = 5.0;

    let coordination_overhead = (active_edges / 1000.0).min(20.0);
    let mcp_latency = base_mcp_latency + coordination_overhead;

    let final_network_latency = network_latency_ms + mcp_latency;

    (
        network_cost_per_mb,
        total_network_cost,
        bandwidth_usage_mbps,
        data_transfer_mb,
        final_network_latency,
    )
}

pub async fn get_performance_stats(
    app_state: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("Getting performance statistics");
    let caller = Caller::of(&app_state, caller_pubkey(&caller));

    let physics_stats: Option<GPUPhysicsStats> =
        if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
            match gpu_addr.send(GetPhysicsStats).await {
                Ok(Ok(stats)) => {
                    let stats = match stats_for(&caller, stats).await {
                        Ok(stats) => stats,
                        Err(e) => return no_graph(e),
                    };
                    let initialised = gpu_addr
                        .send(GetGPUStatus)
                        .await
                        .is_ok_and(|status| status.is_initialized);
                    Some(physics_stats_from(&stats, initialised))
                }
                Ok(Err(e)) => {
                    warn!("Failed to get physics stats: {}", e);
                    None
                }
                Err(e) => {
                    warn!("GPU compute actor mailbox error: {}", e);
                    None
                }
            }
        } else {
            None
        };

    let (
        network_cost_per_mb,
        total_network_cost,
        bandwidth_usage_mbps,
        data_transfer_mb,
        network_latency_ms,
    ) = calculate_network_metrics(&app_state, &physics_stats).await;

    let active_nodes = physics_stats.as_ref().map(|s| s.nodes_count).unwrap_or(0);
    let active_edges = physics_stats.as_ref().map(|s| s.edges_count).unwrap_or(0);

    // Frame timing not yet instrumented — report zero rather than fabricate
    let frame_time_ms = 0.0f32;
    let fps = 0.0f32;

    let system_metrics = SystemMetrics {
        fps,
        frame_time_ms,
        gpu_utilization: 0.0, // not yet measured — requires GPU-specific query
        memory_usage_mb: 0.0, // not yet measured — requires GPU memory query
        active_nodes,
        active_edges,
        render_time_ms: 0.0, // not yet measured — requires render pipeline instrumentation
        network_cost_per_mb,
        total_network_cost,
        bandwidth_usage_mbps,
        data_transfer_mb,
        network_latency_ms,
    };

    ok_json!(StatsResponse {
        success: true,
        physics_stats,
        visual_analytics_metrics: None,
        system_metrics: Some(system_metrics),
        error: None,
    })
}

pub async fn get_gpu_metrics(
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    debug!("Retrieving GPU performance metrics");

    // Task #74: per-kernel GPU-vs-fallback execution-path counters are process-global
    // (the GPU analytics actors record them via analytics_telemetry::record_execution),
    // so surface them on every response — including failure branches — without an actor
    // round-trip. A non-zero `total_cpu_fallbacks` means the zero-fallback intent has
    // been violated this process lifetime.
    let analytics_execution = serde_json::json!({
        "per_kernel": crate::actors::gpu::analytics_telemetry::snapshot(),
        "total_cpu_fallbacks": crate::actors::gpu::analytics_telemetry::total_cpu_fallbacks(),
    });

    if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
        use crate::actors::messages::GetGPUMetrics;

        match gpu_addr.send(GetGPUMetrics).await {
            Ok(Ok(metrics)) => {
                info!("GPU metrics retrieved successfully");
                ok_json!(serde_json::json!({
                    "metrics": metrics,
                    "analytics_execution": analytics_execution,
                }))
            }
            Ok(Err(e)) => {
                error!("Failed to get GPU metrics: {}", e);
                Ok(HttpResponse::InternalServerError().json(serde_json::json!({
                    "success": false,
                    "error": e,
                    "gpu_initialized": false,
                    "analytics_execution": analytics_execution
                })))
            }
            Err(e) => {
                error!("GPU actor mailbox error: {}", e);
                service_unavailable!("GPU compute actor unavailable")
            }
        }
    } else {
        warn!("GPU compute actor not available");
        service_unavailable!(
            "GPU compute not available - GPU acceleration is not enabled or not available"
        )
    }
}

/// The mode by the name `POST /kernel-mode` takes for it. No request sets `Constraints`.
fn kernel_mode_name(mode: ComputeMode) -> &'static str {
    match mode {
        ComputeMode::Basic => "legacy",
        ComputeMode::DualGraph => "dual_graph",
        ComputeMode::Advanced => "advanced",
        ComputeMode::Constraints => "constraints",
    }
}

pub async fn get_gpu_status(
    app_state: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("Control center requesting comprehensive GPU status");
    let caller = Caller::of(&app_state, caller_pubkey(&caller));

    let gpu_status = if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
        match gpu_addr
            .send(crate::actors::messages::GetPhysicsStats)
            .await
        {
            Ok(Ok(stats)) => {
                let stats = match stats_for(&caller, stats).await {
                    Ok(stats) => stats,
                    Err(e) => return no_graph(e),
                };
                let clustering_tasks = super::state::CLUSTERING_TASKS.lock().await;
                let anomaly_state = super::state::ANOMALY_STATE.lock().await;

                serde_json::json!({
                    "success": true,
                    "gpu_available": true,
                    "status": "active",
                    "compute": {
                        "kernel_mode": kernel_mode_name(stats.compute_mode),
                        "nodes_processed": stats.nodes_count,
                        "edges_processed": edge_count(&stats),
                        "iteration_count": stats.iteration_count
                    },
                    "analytics": {
                        "clustering_active": !clustering_tasks.is_empty(),
                        "active_clustering_tasks": clustering_tasks.len(),
                        "anomaly_detection_enabled": anomaly_state.enabled,
                        "anomalies_detected": anomaly_state.stats.total,
                        "critical_anomalies": anomaly_state.stats.critical
                    },
                    "performance": {
                        "gpu_utilization": 0.0,  // not yet measured
                        "memory_usage_percent": 0.0,  // not yet measured
                        "temperature": 0.0,  // not yet measured
                        "power_draw": 0.0  // not yet measured
                    },
                    "features": {
                        "stress_majorization": false,
                        "semantic_constraints": true,
                        "sssp_integration": true,
                        "spatial_hashing": true,
                        "real_time_clustering": true,
                        "anomaly_detection": true
                    },
                    "last_updated": chrono::Utc::now().timestamp_millis()
                })
            }
            Ok(Err(e)) => {
                serde_json::json!({
                    "success": false,
                    "gpu_available": false,
                    "status": "error",
                    "error": e,
                    "fallback_active": true
                })
            }
            Err(_) => {
                serde_json::json!({
                    "success": false,
                    "gpu_available": false,
                    "status": "unavailable",
                    "fallback_active": true
                })
            }
        }
    } else {
        serde_json::json!({
            "success": true,
            "gpu_available": false,
            "status": "cpu_only",
            "fallback_active": true,
            "features": {
                "stress_majorization": false,
                "semantic_constraints": false,
                "sssp_integration": false,
                "spatial_hashing": false,
                "real_time_clustering": false,
                "anomaly_detection": false
            }
        })
    };

    ok_json!(gpu_status)
}

pub async fn get_gpu_features(app_state: web::Data<AppState>) -> Result<HttpResponse> {
    info!("Client requesting GPU feature capabilities");

    let features = if let Some(_gpu_addr) = app_state.get_gpu_compute_addr().await {
        serde_json::json!({
            "success": true,
            "gpu_acceleration": true,
            "features": {
                "clustering": {
                    "available": true,
                    "methods": ["kmeans", "spectral", "dbscan", "louvain", "hierarchical", "affinity"],
                    "gpu_accelerated": true,
                    "max_clusters": 50,
                    "max_nodes": 100000
                },
                "anomaly_detection": {
                    "available": true,
                    "methods": ["isolation_forest", "lof", "autoencoder", "statistical", "temporal"],
                    "real_time": true,
                    "gpu_accelerated": true
                },
                "graph_algorithms": {
                    "sssp": true,
                    "stress_majorization": false,
                    "spatial_hashing": true,
                    "constraint_solving": true
                },
                "visualization": {
                    "real_time_updates": true,
                    "dynamic_layout": true,
                    "focus_regions": true,
                    "multi_graph_support": true
                }
            },
            "performance": {
                "expected_speedup": "10-50x",
                "memory_efficiency": "High",
                "concurrent_tasks": true,
                "batch_processing": true
            }
        })
    } else {
        serde_json::json!({
            "success": true,
            "gpu_acceleration": false,
            "features": {
                "clustering": {
                    "available": true,
                    "methods": ["kmeans", "hierarchical", "dbscan"],
                    "gpu_accelerated": false,
                    "max_clusters": 20,
                    "max_nodes": 10000
                },
                "anomaly_detection": {
                    "available": true,
                    "methods": ["statistical"],
                    "real_time": false,
                    "gpu_accelerated": false
                },
                "graph_algorithms": {
                    "sssp": true,
                    "stress_majorization": false,
                    "spatial_hashing": false,
                    "constraint_solving": false
                },
                "visualization": {
                    "real_time_updates": false,
                    "dynamic_layout": false,
                    "focus_regions": true,
                    "multi_graph_support": true
                }
            },
            "performance": {
                "expected_speedup": "1x (CPU baseline)",
                "memory_efficiency": "Standard",
                "concurrent_tasks": false,
                "batch_processing": false
            }
        })
    };

    ok_json!(features)
}

/// What an engine with `nodes` nodes and `entries` adjacency entries reports.
#[cfg(test)]
pub(super) fn physics_stats_fixture(nodes: u32, entries: u32) -> PhysicsStats {
    PhysicsStats {
        iteration_count: 412,
        gpu_failure_count: 1,
        current_params: Default::default(),
        compute_mode: crate::utils::unified_gpu_compute::ComputeMode::Basic,
        nodes_count: nodes,
        edges_count: entries,
        average_velocity: 3.0,
        kinetic_energy: 9.0,
        total_forces: 5.0,
        last_step_duration_ms: 0.0,
        fps: 0.0,
        num_edges: entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By the names that `set_kernel_mode` takes.
    #[test]
    fn the_kernel_mode_is_the_one_that_was_set() {
        let told = [
            ComputeMode::Basic,
            ComputeMode::DualGraph,
            ComputeMode::Advanced,
        ]
        .map(kernel_mode_name);
        assert_eq!(told, ["legacy", "dual_graph", "advanced"]);
    }

    #[test]
    fn stats_carry_the_measured_counts_and_name_what_was_not_measured() {
        let stats = physics_stats_from(&physics_stats_fixture(100, 1_462), true);
        let json = serde_json::to_value(&stats).unwrap();
        // The adjacency holds 1,462 entries; two edges per node was the invented figure.
        assert_eq!(json["edges_count"], 731);
        assert_eq!(json["num_edges"], 731);
        assert_eq!(json["iteration_count"], 412);
        assert_eq!(json["gpu_failure_count"], 1);
        for name in json["unavailable"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            let value = json.get(name).unwrap_or_else(|| panic!("no field {name}"));
            if name == "stress_safety_stats" {
                assert_eq!(value["unavailable"], true);
                assert_eq!(value["success_rate"], 0.0);
                assert_eq!(value["avg_stress"], 0.0);
            } else {
                assert!(
                    *value == 0 || *value == 0.0 || *value == false || *value == "",
                    "{name} is listed as unavailable but reads {value}"
                );
            }
        }
    }
}
