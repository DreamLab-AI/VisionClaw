#[cfg(feature = "gpu")]
use log::{error, info};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[cfg(feature = "gpu")]
use uuid::Uuid;

use crate::actors::gpu::analytics_telemetry::{record_execution, AnalyticsKernel, ExecutionPath};
#[cfg(feature = "gpu")]
use crate::actors::messages::{
    CommunityDetectionAlgorithm, CommunityDetectionParams, RunCommunityDetection,
};
use crate::utils::result_helpers::safe_json_number;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDetectionRequest {
    pub algorithm: String,
    pub max_iterations: Option<u32>,
    pub convergence_tolerance: Option<f32>,
    pub synchronous: Option<bool>,
    pub seed: Option<u32>,
    pub resolution: Option<f32>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Community {
    pub id: String,
    pub label: String,
    pub nodes: Vec<u32>,
    pub size: u32,
    pub modularity_contribution: f32,
    pub color: String,
    pub center_node: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDetectionResponse {
    pub success: bool,
    pub communities: Vec<Community>,
    pub total_communities: usize,
    pub modularity: f32,
    pub iterations: u32,
    pub converged: bool,
    pub algorithm: String,
    pub processing_time_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Set when the answer did not come from the GPU kernel (the gated CPU path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_path: Option<ExecutionPath>,
}

#[cfg(feature = "gpu")]
pub(crate) async fn run_gpu_community_detection(
    routes: Option<&super::gpu_routes::GpuAnalyticsRoutes>,
    request: &CommunityDetectionRequest,
) -> Result<CommunityDetectionResponse, String> {
    let routes = routes.ok_or_else(|| "GPU analytics not available".to_string())?;
    run_community_detection_via(routes, request).await
}

/// Whole-graph community detection for a full-access caller: `RunCommunityDetection` goes to
/// `routes.community` (the GPU manager, which hands it to `ClusteringActor`).
#[cfg(feature = "gpu")]
pub(crate) async fn run_community_detection_via(
    routes: &super::gpu_routes::GpuAnalyticsRoutes,
    request: &CommunityDetectionRequest,
) -> Result<CommunityDetectionResponse, String> {
    let start_time = std::time::Instant::now();
    info!(
        "Running GPU community detection with algorithm: {}",
        request.algorithm
    );

    let algorithm = match request.algorithm.as_str() {
        "label_propagation" | "lp" => CommunityDetectionAlgorithm::LabelPropagation,
        "louvain" => CommunityDetectionAlgorithm::Louvain,
        "leiden" | "communities" => CommunityDetectionAlgorithm::Leiden,
        _ => {
            return Err(format!(
                "Unsupported community detection algorithm: {}",
                request.algorithm
            ))
        }
    };

    let params = CommunityDetectionParams {
        algorithm: algorithm.clone(),
        max_iterations: Some(request.max_iterations.unwrap_or(100)),
        convergence_tolerance: Some(request.convergence_tolerance.unwrap_or(0.001)),
        synchronous: Some(request.synchronous.unwrap_or(true)),
        seed: Some(request.seed.unwrap_or(42)),
        resolution: Some(request.resolution.unwrap_or(1.0)),
    };

    validate_community_params(&params)?;

    let msg = RunCommunityDetection { params };

    match routes.community.send(msg).await {
        Ok(Ok(result)) => {
            let processing_time = start_time.elapsed().as_millis() as u64;
            info!("GPU community detection completed: {} communities found with modularity {:.4} in {} iterations",
                  result.num_communities, result.modularity, result.iterations);

            let communities = convert_gpu_result_to_communities(result.clone())?;

            // ADR-031 D3 single-writer: node_analytics.community_id is populated
            // exclusively by ClusteringActor (masked graph-node-id key, modularity≥0.3
            // gate, stale reset). This handler only returns the API response; it does
            // NOT write node_analytics. The previous write here keyed by the raw
            // enumerate index (GPU buffer index, unmasked) and so never matched the
            // V3 encoder's masked lookup — a silent no-op that is now removed.

            Ok(CommunityDetectionResponse {
                success: true,
                communities,
                total_communities: result.num_communities,
                modularity: result.modularity,
                iterations: result.iterations,
                converged: result.converged,
                algorithm: request.algorithm.clone(),
                processing_time_ms: processing_time,
                error: None,
                execution_path: None,
            })
        }
        Ok(Err(e)) => {
            error!("GPU community detection failed: {}", e);
            Ok(CommunityDetectionResponse {
                success: false,
                communities: vec![],
                total_communities: 0,
                modularity: 0.0,
                iterations: 0,
                converged: false,
                algorithm: request.algorithm.clone(),
                processing_time_ms: start_time.elapsed().as_millis() as u64,
                error: Some(e),
                execution_path: None,
            })
        }
        Err(e) => {
            error!("GPU manager mailbox error: {}", e);
            Err(format!("Failed to communicate with GPU actor: {}", e))
        }
    }
}

/// The community response for a caller whose view hides nodes: Louvain over the
/// view ([`super::visible_analytics::visible_communities`]), whatever algorithm was asked
/// for, and reported as such.
pub(crate) fn visible_community_response(
    gate: &crate::handlers::graph_access::CallerGate,
    request: &CommunityDetectionRequest,
) -> CommunityDetectionResponse {
    let start = std::time::Instant::now();
    let (communities, modularity, iterations, converged) =
        super::visible_analytics::visible_communities(
            gate,
            request.max_iterations.unwrap_or(100).clamp(1, 10_000),
        );
    CommunityDetectionResponse {
        success: true,
        total_communities: communities.len(),
        communities,
        modularity,
        iterations,
        converged,
        algorithm: "louvain_local_moving".to_string(),
        processing_time_ms: start.elapsed().as_millis() as u64,
        error: None,
        execution_path: Some(record_execution(
            AnalyticsKernel::Louvain,
            ExecutionPath::CpuVisibleSubgraph,
        )),
    }
}

#[cfg(feature = "gpu")]
fn validate_community_params(params: &CommunityDetectionParams) -> Result<(), String> {
    if params.max_iterations.unwrap_or(100) == 0 || params.max_iterations.unwrap_or(100) > 10000 {
        return Err("max_iterations must be between 1 and 10000".to_string());
    }

    if params.convergence_tolerance.unwrap_or(0.001) <= 0.0
        || params.convergence_tolerance.unwrap_or(0.001) > 1.0
    {
        return Err("convergence_tolerance must be between 0.0 and 1.0".to_string());
    }

    Ok(())
}

#[cfg(feature = "gpu")]
fn convert_gpu_result_to_communities(
    result: crate::actors::messages::CommunityDetectionResult,
) -> Result<Vec<Community>, String> {
    // `node_labels` is in GPU buffer-slot order; a slot number is not a node id. The actor's
    // `communities` already carry graph node ids (`ClusteringActor::translate_gpu_index`), so the
    // reply is built from those.
    let mut communities = Vec::new();

    for (position, actor_community) in result.communities.iter().enumerate() {
        let community_id = actor_community.id.parse::<usize>().unwrap_or(position);
        let nodes = actor_community.nodes.clone();
        let size = nodes.len() as u32;

        let modularity_contribution = if result.num_communities > 0 {
            result.modularity / result.num_communities as f32
        } else {
            0.0
        };

        let center_node = nodes.first().cloned();

        communities.push(Community {
            id: Uuid::new_v4().to_string(),
            label: format!("Community {}", community_id),
            nodes,
            size,
            modularity_contribution,
            color: generate_community_color(community_id),
            center_node,
        });
    }

    communities.sort_by_key(|a| std::cmp::Reverse(a.size));

    Ok(communities)
}

#[cfg(feature = "gpu")]
fn generate_community_color(community_id: usize) -> String {
    let colors = [
        "#FF6B6B", "#4ECDC4", "#45B7D1", "#96CEB4", "#FECA57", "#FF9FF3", "#54A0FF", "#5F27CD",
        "#00D2D3", "#FF9F43", "#C44569", "#40407A", "#706FD3", "#F97F51", "#833471", "#A55EEA",
        "#26D0CE", "#FD79A8", "#FDCB6E", "#6C5CE7",
    ];
    colors[community_id % colors.len()].to_string()
}

pub fn get_community_statistics(communities: &[Community]) -> HashMap<String, serde_json::Value> {
    let mut stats = HashMap::new();

    if communities.is_empty() {
        return stats;
    }

    let total_nodes: u32 = communities.iter().map(|c| c.size).sum();
    let avg_size = total_nodes as f32 / communities.len() as f32;
    let max_size = communities.iter().map(|c| c.size).max().unwrap_or(0);
    let min_size = communities.iter().map(|c| c.size).min().unwrap_or(0);

    let mut size_counts = HashMap::new();
    for community in communities {
        let size_range = match community.size {
            1..=5 => "small",
            6..=20 => "medium",
            21..=100 => "large",
            _ => "very_large",
        };
        *size_counts.entry(size_range).or_insert(0) += 1;
    }

    stats.insert(
        "total_communities".to_string(),
        serde_json::Value::Number(serde_json::Number::from(communities.len())),
    );
    stats.insert(
        "total_nodes".to_string(),
        serde_json::Value::Number(serde_json::Number::from(total_nodes)),
    );
    stats.insert(
        "avg_community_size".to_string(),
        serde_json::Value::Number(safe_json_number(avg_size as f64)),
    );
    stats.insert(
        "max_community_size".to_string(),
        serde_json::Value::Number(serde_json::Number::from(max_size)),
    );
    stats.insert(
        "min_community_size".to_string(),
        serde_json::Value::Number(serde_json::Number::from(min_size)),
    );

    let size_dist: HashMap<String, serde_json::Value> = size_counts
        .into_iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                serde_json::Value::Number(serde_json::Number::from(v)),
            )
        })
        .collect();
    stats.insert(
        "size_distribution".to_string(),
        serde_json::Value::Object(size_dist.into_iter().collect()),
    );

    stats
}

#[cfg(not(feature = "gpu"))]
pub(crate) async fn run_gpu_community_detection(
    _routes: Option<&super::gpu_routes::GpuAnalyticsRoutes>,
    _request: &CommunityDetectionRequest,
) -> Result<CommunityDetectionResponse, String> {
    Err("GPU features not enabled in this build".to_string())
}

#[cfg(all(test, feature = "gpu"))]
mod gpu_result_keying_tests {
    /// The GPU's `node_labels` are in buffer-slot order; the actor's `communities` already
    /// carry graph node ids. The reply must list graph node ids, not slot numbers.
    #[test]
    fn gpu_communities_are_reported_in_graph_node_ids_not_buffer_slots() {
        let result = crate::handlers::api_handler::analytics::gpu_routes::gpu_result_fixture();
        let mut members: Vec<Vec<u32>> = super::convert_gpu_result_to_communities(result)
            .unwrap()
            .into_iter()
            .map(|c| {
                let mut n = c.nodes;
                n.sort();
                n
            })
            .collect();
        members.sort();
        assert_eq!(members, vec![vec![10, 11], vec![20, 21]]);
    }
}
