// Pathfinding API endpoints for SSSP, APSP, and connected components
//!
//! Provides REST API access to GPU-accelerated shortest path algorithms:
//! - Single-Source Shortest Path (SSSP)
//! - All-Pairs Shortest Path (APSP) approximation
//! - Connected Components analysis

use actix_web::{web, HttpResponse, Result};
use log::{error, info};
use serde::{Deserialize, Serialize};

use super::caller::Caller;
use super::gpu_routes::GpuAnalyticsRoutes;
use crate::actors::gpu::connected_components_actor::{
    ComputeConnectedComponents, ConnectedComponentsResult, ConnectedComponentsStats,
};
use crate::actors::gpu::graph_analytics_supervisor::{
    GetSupervisedComponentsStats, GetSupervisedShortestPathStats,
};
use crate::actors::gpu::shortest_path_actor::{APSPResult, ComputeAPSP, ComputeSSP, SSSPResult};
use crate::handlers::graph_access::{
    caller_pubkey, gate_for_graph, node_gate_for_graph, CallerGate,
};
use crate::ports::graph_repository::GraphRepository;
use crate::services::pathfinding::{
    AStarPathfinder, BidirectionalDijkstra, PathAlgorithm, PathResult as PfPathResult,
    SemanticPathfinder,
};
use crate::utils::unified_gpu_compute::sssp::{check_sssp_delta, INVALID_SSSP_DELTA};
use crate::{error_json, ok_json, AppState};

/// HTTP 400 for a `delta` that is not a finite number greater than zero, answered before any
/// graph or GPU is consulted. A `delta` that passes may still be refused by the engine for
/// being below 1/4096 of the largest edge weight; that also answers 400 (see `compute_sssp`).
fn invalid_delta_response(delta: Option<f32>) -> Option<HttpResponse> {
    let message = check_sssp_delta(delta?).err()?;
    Some(HttpResponse::BadRequest().json(SSSPResponse {
        success: false,
        result: None,
        error: Some(message),
    }))
}

/// SSSP request payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SSSPRequest {
    /// Source node index
    pub source_idx: usize,
    /// Optional maximum distance cutoff
    pub max_distance: Option<f32>,
    /// Optional delta-stepping bucket width for SSSP.
    /// When provided, uses delta-stepping instead of Bellman-Ford.
    pub delta: Option<f32>,
}

/// APSP request payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct APSPRequest {
    /// Number of landmark nodes for approximation (default: sqrt(n))
    pub num_landmarks: Option<usize>,
    /// Random seed for landmark selection
    pub seed: Option<u64>,
}

/// Connected components request payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedComponentsRequest {
    /// Maximum iterations (default: 100)
    pub max_iterations: Option<u32>,
    /// Convergence threshold (default: 0.001)
    pub convergence_threshold: Option<f32>,
}

/// An SSSP result: the actor's per-index array for a caller who can see every node, or the
/// id-keyed visible result for a caller whose view hides nodes (ADR-060). Untagged, so an
/// ungated reply is byte-identical to before.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SsspPayload {
    /// Whole graph, indexed by position.
    Whole(SSSPResult),
    /// Visible nodes only, keyed by node id.
    Visible(super::visible_analytics::VisibleSsspResult),
}

/// An APSP result, whole-graph or visible-only (see [`SsspPayload`]).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ApspPayload {
    /// Whole graph, indexed by position.
    Whole(APSPResult),
    /// Visible nodes only, rows keyed by `node_ids`.
    Visible(super::visible_analytics::VisibleApspResult),
}

/// A connected-components result, whole-graph or visible-only (see [`SsspPayload`]).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ComponentsPayload {
    /// Whole graph, indexed by position.
    Whole(ConnectedComponentsResult),
    /// Visible nodes only, keyed by node id.
    Visible(super::visible_analytics::VisibleComponentsResult),
}

/// SSSP API response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SSSPResponse {
    pub success: bool,
    pub result: Option<SsspPayload>,
    pub error: Option<String>,
}

/// APSP API response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct APSPResponse {
    pub success: bool,
    pub result: Option<ApspPayload>,
    pub error: Option<String>,
}

/// Connected components API response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedComponentsResponse {
    pub success: bool,
    pub result: Option<ComponentsPayload>,
    pub error: Option<String>,
}

// Display implementations for response types (required by error macros)
impl std::fmt::Display for SSSPResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "SSSP computation successful")
        } else {
            write!(f, "SSSP computation failed: {:?}", self.error)
        }
    }
}

impl std::fmt::Display for APSPResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "APSP computation successful")
        } else {
            write!(f, "APSP computation failed: {:?}", self.error)
        }
    }
}

impl std::fmt::Display for ConnectedComponentsResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "Connected components computation successful")
        } else {
            write!(
                f,
                "Connected components computation failed: {:?}",
                self.error
            )
        }
    }
}

/// Compute single-source shortest paths from a given node
/// # Use Cases
/// - Path highlighting in visualization
/// - Reachability analysis
/// - Proximity-based queries
/// - Distance-based filtering
/// # Example
/// ```json
/// POST /api/analytics/pathfinding/sssp
/// {
///   "sourceIdx": 0,
///   "maxDistance": 5.0
/// }
/// ```
pub async fn compute_sssp(
    data: web::Data<AppState>,
    payload: web::Json<SSSPRequest>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("API: Computing SSSP from node {}", payload.source_idx);
    if let Some(rejection) = invalid_delta_response(payload.delta) {
        return Ok(rejection);
    }
    let caller = Caller::of(&data, caller_pubkey(&caller), gate_for_graph);
    answer_sssp(&caller, GpuAnalyticsRoutes::of(&data).as_ref(), &payload).await
}

pub(super) async fn answer_sssp(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
    payload: &SSSPRequest,
) -> Result<HttpResponse> {
    // ADR-060: a caller whose view hides nodes gets a CPU answer over that view and never
    // reaches the GPU actor, which runs over the whole graph. A
    // hidden source answers exactly as an id past the end of the graph.
    let view = |gate: &CallerGate| {
        let (source, max_distance) = (payload.source_idx, payload.max_distance);
        match super::visible_analytics::visible_sssp(gate, source, max_distance) {
            Some(result) => ok_json!(SSSPResponse {
                success: true,
                result: Some(SsspPayload::Visible(result)),
                error: None,
            }),
            None => error_json!(SSSPResponse {
                success: false,
                result: None,
                error: Some(sssp_source_out_of_range(source)),
            }),
        }
    };
    let whole = async {
        // ADR-2053: routed through GPUManagerActor -> GraphAnalyticsSupervisor -> the
        // SUPERVISED ShortestPathActor. The standalone actor this used to address was
        // never sent a SharedGPUContext, so it always took the GPU-absent arm.
        if let Some(routes) = routes {
            let msg = ComputeSSP {
                source_idx: payload.source_idx,
                max_distance: payload.max_distance,
                delta: payload.delta,
            };

            match routes.sssp.send(msg).await {
                Ok(Ok(result)) => {
                    info!(
                        "SSSP computed successfully: {} nodes reached",
                        result.nodes_reached
                    );
                    ok_json!(SSSPResponse {
                        success: true,
                        result: Some(SsspPayload::Whole(result)),
                        error: None,
                    })
                }
                Ok(Err(e)) if e.contains(INVALID_SSSP_DELTA) => {
                    // The weight-relative minimum needs the graph, so the engine checks it.
                    info!("SSSP refused: {}", e);
                    Ok(HttpResponse::BadRequest().json(SSSPResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    }))
                }
                Ok(Err(e)) => {
                    error!("SSSP computation failed: {}", e);
                    error_json!(SSSPResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
                Err(e) => {
                    error!("Failed to send message to shortest path actor: {}", e);
                    error_json!(SSSPResponse {
                        success: false,
                        result: None,
                        error: Some(format!("Actor communication error: {}", e)),
                    })
                }
            }
        } else {
            error_json!(SSSPResponse {
                success: false,
                result: None,
                error: Some("Shortest path actor not available".to_string()),
            })
        }
    };
    answer(caller, view, whole).await
}

/// Compute approximate all-pairs shortest paths using landmark-based method
/// # Use Cases
/// - Distance matrix visualization
/// - Graph layout with distance preservation
/// - Centrality analysis
/// - Similarity-based clustering
/// # Example
/// ```json
/// POST /api/analytics/pathfinding/apsp
/// {
///   "numLandmarks": 10,
///   "seed": 42
/// }
/// ```
pub async fn compute_apsp(
    data: web::Data<AppState>,
    payload: web::Json<APSPRequest>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("API: Computing APSP");
    let caller = Caller::of(&data, caller_pubkey(&caller), gate_for_graph);
    answer_apsp(&caller, GpuAnalyticsRoutes::of(&data).as_ref(), &payload).await
}

pub(super) async fn answer_apsp(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
    payload: &APSPRequest,
) -> Result<HttpResponse> {
    // ADR-060: the GPU matrix is indexed by every position, hidden ones included. A caller whose
    // view hides nodes gets the landmark bound over that view, rows keyed by visible node id.
    let view = |gate: &CallerGate| {
        let landmarks = payload.num_landmarks.unwrap_or(0);
        ok_json!(APSPResponse {
            success: true,
            result: Some(ApspPayload::Visible(
                super::visible_analytics::visible_apsp(gate, landmarks)
            )),
            error: None,
        })
    };
    let whole = async {
        // ADR-2053: supervised path, see compute_sssp above.
        if let Some(routes) = routes {
            // Default to sqrt(n) landmarks if not specified
            let num_landmarks = payload.num_landmarks.unwrap_or(0);

            let msg = ComputeAPSP {
                num_landmarks,
                seed: payload.seed,
            };

            match routes.apsp.send(msg).await {
                Ok(Ok(result)) => {
                    info!(
                        "APSP computed successfully with {} landmarks",
                        result.num_landmarks
                    );
                    ok_json!(APSPResponse {
                        success: true,
                        result: Some(ApspPayload::Whole(result)),
                        error: None,
                    })
                }
                Ok(Err(e)) => {
                    error!("APSP computation failed: {}", e);
                    error_json!(APSPResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
                Err(e) => {
                    error!("Failed to send message to shortest path actor: {}", e);
                    error_json!(APSPResponse {
                        success: false,
                        result: None,
                        error: Some(format!("Actor communication error: {}", e)),
                    })
                }
            }
        } else {
            error_json!(APSPResponse {
                success: false,
                result: None,
                error: Some("Shortest path actor not available".to_string()),
            })
        }
    };
    answer(caller, view, whole).await
}

/// Compute connected components of the graph
/// # Use Cases
/// - Detecting disconnected graph regions
/// - Network fragmentation analysis
/// - Component-based visualization
/// - Graph partitioning
/// # Example
/// ```json
/// POST /api/analytics/pathfinding/connected-components
/// {
///   "maxIterations": 100
/// }
/// ```
pub async fn compute_connected_components(
    data: web::Data<AppState>,
    payload: web::Json<ConnectedComponentsRequest>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("API: Computing connected components");
    let caller = Caller::of(&data, caller_pubkey(&caller), gate_for_graph);
    answer_components(&caller, GpuAnalyticsRoutes::of(&data).as_ref(), &payload).await
}

pub(super) async fn answer_components(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
    payload: &ConnectedComponentsRequest,
) -> Result<HttpResponse> {
    // ADR-060: components of the caller's view, so no label joins two visible nodes through a
    // hidden one.
    let view = |gate: &CallerGate| {
        ok_json!(ConnectedComponentsResponse {
            success: true,
            result: Some(ComponentsPayload::Visible(
                super::visible_analytics::visible_components(gate)
            )),
            error: None,
        })
    };
    let whole = async {
        // ADR-2053: supervised path, see compute_sssp above.
        if let Some(routes) = routes {
            let msg = ComputeConnectedComponents {
                max_iterations: payload.max_iterations,
                convergence_threshold: payload.convergence_threshold,
            };

            match routes.components.send(msg).await {
                Ok(Ok(result)) => {
                    info!(
                        "Connected components computed: {} components found",
                        result.num_components
                    );
                    ok_json!(ConnectedComponentsResponse {
                        success: true,
                        result: Some(ComponentsPayload::Whole(result)),
                        error: None,
                    })
                }
                Ok(Err(e)) => {
                    error!("Connected components computation failed: {}", e);
                    error_json!(ConnectedComponentsResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
                Err(e) => {
                    error!(
                        "Failed to send message to connected components actor: {}",
                        e
                    );
                    error_json!(ConnectedComponentsResponse {
                        success: false,
                        result: None,
                        error: Some(format!("Actor communication error: {}", e)),
                    })
                }
            }
        } else {
            error_json!(ConnectedComponentsResponse {
                success: false,
                result: None,
                error: Some("Connected components actor not available".to_string()),
            })
        }
    };
    answer(caller, view, whole).await
}

/// The error the SSSP path gives for a source past the end of the graph.
fn sssp_source_out_of_range(source_idx: usize) -> String {
    format!(
        "SSSP computation failed: source node {} out of range",
        source_idx
    )
}

/// `whole` for a caller who sees the whole graph, `view` for one from whom something is hidden
/// ([`Caller::whole_or_view`]). A graph that cannot be read, or has changed during the run, answers 503:
/// no visibility decision is possible then.
async fn answer(
    caller: &Caller,
    view: impl FnOnce(&CallerGate) -> Result<HttpResponse>,
    whole: impl std::future::Future<Output = Result<HttpResponse>>,
) -> Result<HttpResponse> {
    caller
        .whole_or_view(view, whole)
        .await
        .unwrap_or_else(no_graph)
}

pub(super) fn no_graph(e: String) -> Result<HttpResponse> {
    error!("analytics: no graph for the visibility gate: {e}");
    Ok(
        HttpResponse::ServiceUnavailable()
            .json(serde_json::json!({ "success": false, "error": e })),
    )
}

/// The numbers of components count those of the whole graph, so somebody from whom a page is hidden
/// does not get them.
pub(super) async fn components_stats_for(
    caller: &Caller,
    stats: &ConnectedComponentsStats,
) -> std::result::Result<serde_json::Value, String> {
    let sees_everything = caller.sees_everything().await?;
    let mut told = serde_json::to_value(stats).map_err(|e| e.to_string())?;
    if let (false, Some(fields)) = (sees_everything, told.as_object_mut()) {
        fields.retain(|key, _| !key.ends_with("num_components"));
    }
    Ok(told)
}

pub async fn get_shortest_path_stats(data: web::Data<AppState>) -> Result<HttpResponse> {
    // ADR-2053: the supervised wrapper returns Result, so "no actor" stays
    // distinguishable from "genuinely all zeroes" — neither stats struct derives
    // Default, which is exactly why a bare forward would have had to invent one.
    if let Some(ref gpu_manager) = data.gpu_manager_addr {
        match gpu_manager.send(GetSupervisedShortestPathStats).await {
            Ok(Ok(stats)) => ok_json!(stats),
            Ok(Err(e)) => {
                error!("Shortest path stats unavailable: {}", e);
                error_json!(e)
            }
            Err(e) => {
                error!("Failed to get shortest path stats: {}", e);
                error_json!(format!("Failed to get stats: {}", e))
            }
        }
    } else {
        error_json!("GPU manager not available")
    }
}

/// Get connected components statistics
pub async fn get_connected_components_stats(
    data: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    let caller = Caller::of(&data, caller_pubkey(&caller), node_gate_for_graph);
    // ADR-2053: supervised wrapper, see get_shortest_path_stats above.
    if let Some(ref gpu_manager) = data.gpu_manager_addr {
        match gpu_manager.send(GetSupervisedComponentsStats).await {
            Ok(Ok(stats)) => match components_stats_for(&caller, &stats).await {
                Ok(told) => ok_json!(told),
                Err(e) => no_graph(e),
            },
            Ok(Err(e)) => {
                error!("Connected components stats unavailable: {}", e);
                error_json!(e)
            }
            Err(e) => {
                error!("Failed to get connected components stats: {}", e);
                error_json!(format!("Failed to get stats: {}", e))
            }
        }
    } else {
        error_json!("Connected components actor not available")
    }
}

/// Point-to-point pathfinding request
///
/// Dispatches to A*, Bidirectional Dijkstra, or Semantic SSSP based on `algorithm`.
/// # Example
/// ```json
/// POST /api/analytics/pathfinding/path
/// {
///   "sourceId": 1,
///   "targetId": 5,
///   "algorithm": "astar"
/// }
/// ```
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointToPointRequest {
    /// Source node ID
    pub source_id: u32,
    /// Target node ID
    pub target_id: u32,
    /// Algorithm: "astar" | "bidirectional" | "semantic" (default: "astar")
    #[serde(default)]
    pub algorithm: PathAlgorithm,
    /// Query string for semantic pathfinding (required when algorithm = "semantic")
    pub query: Option<String>,
    /// Semantic alpha parameter (0.0-2.0, default 0.5). Only used with "semantic".
    pub semantic_alpha: Option<f32>,
}

/// Point-to-point response wrapper
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointToPointResponse {
    pub success: bool,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

impl std::fmt::Display for PointToPointResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "Point-to-point pathfinding successful")
        } else {
            write!(f, "Point-to-point pathfinding failed: {:?}", self.error)
        }
    }
}

/// Compute point-to-point shortest path using A*, Bidirectional Dijkstra, or Semantic search
pub async fn compute_point_to_point(
    data: web::Data<AppState>,
    payload: web::Json<PointToPointRequest>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!(
        "API: Computing point-to-point path from {} to {} using {:?}",
        payload.source_id, payload.target_id, payload.algorithm
    );

    // Retrieve graph data from the repository
    let graph_data = match data.graph_repository.get_graph().await {
        Ok(graph) => crate::handlers::graph_access::caller_view(&graph, &caller),
        Err(e) => {
            error!("Failed to get graph data: {:?}", e);
            return error_json!(PointToPointResponse {
                success: false,
                result: None,
                error: Some(format!("Failed to retrieve graph data: {:?}", e)),
            });
        }
    };

    match payload.algorithm {
        PathAlgorithm::Astar => {
            match AStarPathfinder::find_path(&graph_data, payload.source_id, payload.target_id) {
                Ok(result) => {
                    info!(
                        "A* path found: {} nodes, distance {:.3}, visited {}",
                        result.path.len(),
                        result.distance,
                        result.nodes_visited
                    );
                    let json_val = serde_json::to_value(&result).unwrap_or_default();
                    ok_json!(PointToPointResponse {
                        success: true,
                        result: Some(json_val),
                        error: None,
                    })
                }
                Err(e) => {
                    error!("A* pathfinding failed: {}", e);
                    error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
            }
        }
        PathAlgorithm::Bidirectional => {
            match BidirectionalDijkstra::find_path(
                &graph_data,
                payload.source_id,
                payload.target_id,
            ) {
                Ok(result) => {
                    info!(
                        "Bidirectional path found: {} nodes, distance {:.3}, visited {}",
                        result.path.len(),
                        result.distance,
                        result.nodes_visited
                    );
                    let json_val = serde_json::to_value(&result).unwrap_or_default();
                    ok_json!(PointToPointResponse {
                        success: true,
                        result: Some(json_val),
                        error: None,
                    })
                }
                Err(e) => {
                    error!("Bidirectional Dijkstra failed: {}", e);
                    error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
            }
        }
        PathAlgorithm::Semantic => {
            let query = match &payload.query {
                Some(q) if !q.is_empty() => q.clone(),
                _ => {
                    return error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(
                            "Query string is required for semantic pathfinding".to_string()
                        ),
                    });
                }
            };

            let alpha = payload.semantic_alpha.unwrap_or(0.5);
            let pathfinder = SemanticPathfinder::new().with_alpha(alpha);

            match pathfinder.find_path(&graph_data, payload.source_id, payload.target_id, &query) {
                Ok(result) => {
                    info!(
                        "Semantic path found: {} nodes, distance {:.3}, relevance {:.3}",
                        result.path_result.path.len(),
                        result.path_result.distance,
                        result.relevance
                    );
                    let json_val = serde_json::to_value(&result).unwrap_or_default();
                    ok_json!(PointToPointResponse {
                        success: true,
                        result: Some(json_val),
                        error: None,
                    })
                }
                Err(e) => {
                    error!("Semantic pathfinding failed: {}", e);
                    error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
            }
        }
        PathAlgorithm::Sssp => {
            let caller = Caller::of(&data, caller_pubkey(&caller), gate_for_graph);
            let routes = GpuAnalyticsRoutes::of(&data);
            answer_path_by_sssp(&caller, routes.as_ref(), &payload).await
        }
    }
}

pub(super) async fn answer_path_by_sssp(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
    payload: &PointToPointRequest,
) -> Result<HttpResponse> {
    let graph_data = match caller.graph().await {
        Ok(graph) => graph,
        Err(e) => return no_graph(e),
    };
    // ADR-060: a caller whose view hides nodes is answered over that view on the CPU.
    // The GPU actor indexes the *full* graph, so a position in the view would name the
    // wrong source, and its run would route through hidden nodes and be published to
    // the shared stream.
    let view = |gate: &CallerGate| {
        let (source, target) = (payload.source_id, payload.target_id);
        match super::visible_analytics::visible_point_to_point(gate, source, target) {
            Ok((distance, exists, nodes_visited)) => {
                let result = PfPathResult {
                    path: Vec::new(), // SSSP does not track predecessors
                    distance,
                    exists,
                    nodes_visited,
                    algorithm: "sssp".into(),
                };
                let json_val = serde_json::to_value(&result).unwrap_or_default();
                ok_json!(PointToPointResponse {
                    success: true,
                    result: Some(json_val),
                    error: None,
                })
            }
            Err(e) => error_json!(PointToPointResponse {
                success: false,
                result: None,
                error: Some(e),
            }),
        }
    };
    let whole = async {
        // The GPU SSSP actor requires an index, not an ID.
        // For point-to-point via SSSP, find the node index first.
        // ADR-2053: supervised path, see compute_sssp above.
        if let Some(routes) = routes {
            // Find source index in graph
            let source_idx = match graph_data
                .nodes
                .iter()
                .position(|n| n.id == payload.source_id)
            {
                Some(idx) => idx,
                None => {
                    return error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(format!(
                            "Source node {} not found in graph",
                            payload.source_id
                        )),
                    });
                }
            };

            let msg = ComputeSSP {
                source_idx,
                max_distance: None,
                delta: None,
            };

            match routes.sssp.send(msg).await {
                Ok(Ok(sssp_result)) => {
                    // Extract distance to target
                    let target_idx = graph_data
                        .nodes
                        .iter()
                        .position(|n| n.id == payload.target_id);
                    let (distance, exists) = match target_idx {
                        Some(idx) if sssp_result.distances[idx] < f32::MAX => {
                            (sssp_result.distances[idx], true)
                        }
                        _ => (f32::MAX, false),
                    };

                    let result = PfPathResult {
                        path: Vec::new(), // SSSP does not track predecessors
                        distance,
                        exists,
                        nodes_visited: sssp_result.nodes_reached,
                        algorithm: "sssp".into(),
                    };
                    let json_val = serde_json::to_value(&result).unwrap_or_default();
                    ok_json!(PointToPointResponse {
                        success: true,
                        result: Some(json_val),
                        error: None,
                    })
                }
                Ok(Err(e)) => {
                    error!("GPU SSSP failed: {}", e);
                    error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(e),
                    })
                }
                Err(e) => {
                    error!("SSSP actor communication error: {}", e);
                    error_json!(PointToPointResponse {
                        success: false,
                        result: None,
                        error: Some(format!("Actor communication error: {}", e)),
                    })
                }
            }
        } else {
            error_json!(PointToPointResponse {
                success: false,
                result: None,
                error: Some("Shortest path actor not available".to_string()),
            })
        }
    };
    let reply = answer(caller, view, whole).await;
    // `answer` compares the numbers from before and after the run. The start was looked up earlier.
    match caller.graph().await {
        Ok(now) if now.numbering == graph_data.numbering => reply,
        Ok(_) => no_graph("The graph changed during the run; try again in a moment".to_string()),
        Err(e) => no_graph(e),
    }
}

// NOTE (task #70 D8b HTTP-route consolidation): the duplicate
// `configure_pathfinding_routes` scope previously registered a second
// `/analytics/pathfinding/*` prefix. actix-web does NOT fall through
// duplicate-prefix scopes — the FIRST registered `web::scope("/analytics")`
// (in `analytics::config`) already claims the prefix, so every route in this
// scope returned 404 and the scope was dead. The six pathfinding routes are now
// registered exactly once, in `analytics::config` (this module's handlers are
// referenced there as `pathfinding::*`). This dead `configure_pathfinding_routes`
// has been removed; the unrouted `/path`, `/stats/sssp`, and `/stats/components`
// handlers it formerly masked are now live under the single `/analytics` scope.

#[cfg(test)]
mod gate_tests {
    /// A hidden source must answer exactly as an id past the end of the graph does on the GPU
    /// path (`run_sssp`'s bound, formatted by the actor).
    #[test]
    fn a_hidden_sssp_source_reads_as_an_out_of_range_one() {
        let gpu = format!(
            "SSSP computation failed: {}",
            anyhow::anyhow!("source node {} out of range", 7)
        );
        assert_eq!(super::sssp_source_out_of_range(7), gpu);
    }
}

#[cfg(test)]
mod sssp_delta_validation_tests {
    use super::*;

    #[test]
    fn a_delta_that_is_not_finite_and_positive_is_a_400() {
        for delta in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0, -1.0] {
            let response = invalid_delta_response(Some(delta)).expect("refused");
            assert_eq!(
                response.status(),
                actix_web::http::StatusCode::BAD_REQUEST,
                "{delta}"
            );
        }
    }

    #[test]
    fn an_absent_or_positive_delta_goes_on_to_the_engine() {
        for delta in [None, Some(1e-30), Some(0.5), Some(f32::MAX)] {
            assert!(invalid_delta_response(delta).is_none(), "{delta:?}");
        }
    }

    #[test]
    fn a_json_delta_beyond_f32_arrives_infinite_and_is_refused() {
        let request: SSSPRequest =
            serde_json::from_str(r#"{"sourceIdx": 0, "delta": 1e60}"#).expect("parses");
        assert!(request.delta.is_some_and(|d| d.is_infinite()));
        assert!(invalid_delta_response(request.delta).is_some());
    }
}
