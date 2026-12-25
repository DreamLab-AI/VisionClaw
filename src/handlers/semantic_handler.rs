// src/handlers/semantic_handler.rs
//! Semantic analysis API handlers.
//!
//! Every caller is answered by the same CPU code, over their own view of the graph
//! ([`caller_view_for`]): one who may see everything gets the whole graph, one who may not
//! gets results that no hidden node shaped (ADR-060). An algorithm with no implementation
//! answers 501 and is named, never an empty success.

use crate::{error_json, ok_json};
use actix_web::{web, HttpResponse, Result as ActixResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use visionclaw_domain::models::graph::GraphData;

use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::handlers::api_handler::analytics::visible_analytics::{
    communities_of_view, modularity, pagerank_over,
};
use crate::handlers::graph_access::{caller_pubkey, caller_view_for, current_graph};
use crate::utils::handler_commons::StandardResponse;
use actix::Addr;

#[derive(Debug, Deserialize)]
pub struct DetectCommunitiesRequest {
    pub algorithm: String,
    pub min_cluster_size: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct CommunitiesResponse {
    pub clusters: HashMap<u32, usize>,
    pub cluster_sizes: HashMap<usize, usize>,
    pub modularity: f32,
    pub computation_time_ms: f32,
}

#[derive(Debug, Deserialize)]
pub struct CentralityAnalysisRequest {
    pub algorithm: String,
    pub damping: Option<f32>,
    pub max_iterations: Option<usize>,
    pub top_k: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct CentralityResponse {
    pub scores: HashMap<u32, f32>,
    pub algorithm: String,
    pub top_nodes: Vec<(u32, f32)>,
}

#[derive(Debug, Deserialize)]
pub struct ShortestPathAnalysisRequest {
    pub source_node_id: u32,
    pub target_node_id: Option<u32>,
    pub include_path: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct ShortestPathResponse {
    pub source_node: u32,
    pub distances: HashMap<u32, f32>,
    pub paths: HashMap<u32, Vec<u32>>,
    pub computation_time_ms: f32,
}

/// Rounds allowed per community request.
const COMMUNITY_ROUNDS: u32 = 100;
/// L1 change at which PageRank stops, as the analytics route uses.
const PAGERANK_EPSILON: f32 = 1e-6;

/// What the runs since start-up came to. One per process, not per worker, so
/// `/statistics` answers the same whichever worker takes the request.
#[derive(Default)]
struct RunTotals {
    communities: Total,
    centrality: Total,
    paths: Total,
}

#[derive(Default)]
struct Total {
    runs: AtomicU64,
    micros: AtomicU64,
}

impl Total {
    fn record(&self, started: Instant) -> f32 {
        let elapsed = started.elapsed();
        self.runs.fetch_add(1, Ordering::Relaxed);
        self.micros
            .fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);
        elapsed.as_secs_f32() * 1000.0
    }

    fn average_ms(&self) -> f32 {
        match self.runs.load(Ordering::Relaxed) {
            0 => 0.0,
            n => self.micros.load(Ordering::Relaxed) as f32 / n as f32 / 1000.0,
        }
    }
}

fn totals() -> &'static RunTotals {
    static TOTALS: std::sync::OnceLock<RunTotals> = std::sync::OnceLock::new();
    TOTALS.get_or_init(RunTotals::default)
}

/// 501, naming what has no implementation.
fn not_implemented(what: &str) -> ActixResult<HttpResponse> {
    let message = format!("{what} is not implemented");
    Ok(HttpResponse::NotImplemented().json(StandardResponse::<()> {
        success: false,
        data: None,
        error: Some(message),
        timestamp: crate::utils::time::now(),
        request_id: None,
    }))
}

/// Run `analyse` over the caller's view on a blocking thread: these are whole-graph
/// computations and must not hold up the worker's other requests.
async fn over_callers_view<T: Send + 'static>(
    graph_service: &Addr<GraphServiceSupervisor>,
    caller: &crate::settings::OptionalAuth,
    analyse: impl FnOnce(&GraphData) -> T + Send + 'static,
) -> Result<T, String> {
    let graph: Arc<GraphData> = current_graph(graph_service)
        .await
        .map_err(|e| format!("Failed to read the graph: {e}"))?;
    let pubkey = caller_pubkey(caller).map(str::to_owned);
    web::block(move || analyse(&caller_view_for(&graph, pubkey.as_deref())))
        .await
        .map_err(|e| format!("Analysis did not finish: {e}"))
}

pub async fn detect_communities(
    graph_service: web::Data<Addr<GraphServiceSupervisor>>,
    req: web::Json<DetectCommunitiesRequest>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    if req.algorithm != "louvain" {
        return not_implemented(&format!("Community algorithm '{}'", req.algorithm));
    }
    match over_callers_view(&graph_service, &caller, communities_of).await {
        Ok(response) => ok_json!(response),
        Err(e) => error_json!("Failed to detect communities: {}", e),
    }
}

pub async fn compute_centrality(
    graph_service: web::Data<Addr<GraphServiceSupervisor>>,
    req: web::Json<CentralityAnalysisRequest>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    if req.algorithm != "pagerank" {
        return not_implemented(&format!("Centrality algorithm '{}'", req.algorithm));
    }
    let damping = req.damping.unwrap_or(0.85).clamp(0.0, 1.0);
    let max_iterations = bounded(req.max_iterations, 100, MAX_PAGERANK_ITERATIONS) as u32;
    let top_k = req.top_k;
    let run = move |view: &GraphData| centrality_of(view, damping, max_iterations, top_k);
    match over_callers_view(&graph_service, &caller, run).await {
        Ok(response) => ok_json!(response),
        Err(e) => error_json!("Failed to compute centrality: {}", e),
    }
}

pub async fn compute_shortest_path(
    graph_service: web::Data<Addr<GraphServiceSupervisor>>,
    req: web::Json<ShortestPathAnalysisRequest>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    let source = req.source_node_id;
    let include_path = req.include_path.unwrap_or(true);
    let run = move |view: &GraphData| shortest_paths_of(view, source, include_path);
    match over_callers_view(&graph_service, &caller, run).await {
        Ok(Some(response)) => ok_json!(response),
        // A source the caller cannot see answers exactly as one that does not exist.
        Ok(None) => error_json!(
            "Failed to compute shortest paths: {}",
            source_out_of_range(source)
        ),
        Err(e) => error_json!("Failed to compute shortest paths: {}", e),
    }
}

/// Semantic constraints have never been generated by this route: it used to answer
/// `"status": "generated"` with a count of 0.
pub async fn generate_constraints() -> ActixResult<HttpResponse> {
    not_implemented("Semantic constraint generation")
}

/// The error for a source id that is not in the caller's view.
fn source_out_of_range(id: u32) -> String {
    format!("Invalid graph: Source node {id} out of range")
}

/// Louvain communities of `view`: node id → dense community number (largest first), sizes and
/// modularity.
fn communities_of(view: &GraphData) -> CommunitiesResponse {
    let start = Instant::now();
    let (labels, _, _) = communities_of_view(view, COMMUNITY_ROUNDS);
    let modularity = modularity(view, &labels);
    let mut members: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&id, &label) in &labels {
        members.entry(label).or_default().push(id);
    }
    let mut communities: Vec<Vec<u32>> = members.into_values().collect();
    communities.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let mut clusters = HashMap::new();
    let mut cluster_sizes = HashMap::new();
    for (k, nodes) in communities.into_iter().enumerate() {
        cluster_sizes.insert(k, nodes.len());
        clusters.extend(nodes.into_iter().map(|id| (id, k)));
    }
    CommunitiesResponse {
        clusters,
        cluster_sizes,
        modularity,
        computation_time_ms: totals().communities.record(start),
    }
}

/// PageRank of every node of `view`, cut to `top_k` when given, and the ranked `top_nodes`
/// (`top_k`, default 10). Ties rank by node id, so the order is stable.
fn centrality_of(
    view: &GraphData,
    damping: f32,
    max_iterations: u32,
    top_k: Option<usize>,
) -> CentralityResponse {
    let start = Instant::now();
    let result = pagerank_over(view, damping, max_iterations, PAGERANK_EPSILON, 0);
    totals().centrality.record(start);
    let mut ranked: Vec<(u32, f32)> = result.pagerank_values.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    if let Some(k) = top_k {
        ranked.truncate(k.min(MAX_TOP_K));
    }
    let scores = ranked.iter().copied().collect();
    ranked.truncate(top_k.unwrap_or(10));
    CentralityResponse {
        scores,
        algorithm: "pagerank".to_string(),
        top_nodes: ranked,
    }
}

/// Shortest paths over `view` from node `source`, keyed by node id. `None` when `source` is
/// not a node of `view`. Paths are included when asked for.
fn shortest_paths_of(
    view: &GraphData,
    source: u32,
    include_path: bool,
) -> Option<ShortestPathResponse> {
    let start = Instant::now();
    let sp = crate::services::pathfinding::single_source(view, source)?;
    let paths = if include_path {
        sp.distances
            .keys()
            .filter(|&&t| t != source)
            .map(|&t| (t, sp.path_to(t)))
            .collect()
    } else {
        HashMap::new()
    };
    Some(ShortestPathResponse {
        source_node: source,
        distances: sp.distances.iter().map(|(&k, &v)| (k, v)).collect(),
        paths,
        computation_time_ms: totals().paths.record(start),
    })
}

/// Runs since start-up. The routes use no GPU, so its memory is truthfully zero; they keep no
/// cache, so there is no rate of hits.
pub async fn get_statistics() -> ActixResult<HttpResponse> {
    let t = totals();
    let total: u64 = [&t.communities, &t.centrality, &t.paths]
        .iter()
        .map(|x| x.runs.load(Ordering::Relaxed))
        .sum();
    ok_json!(serde_json::json!({
        "total_analyses": total,
        "average_clustering_time_ms": t.communities.average_ms(),
        "average_pathfinding_time_ms": t.paths.average_ms(),
        "cache_hit_rate": null,
        "gpu_memory_used_mb": 0.0,
    }))
}

/// Every request is computed afresh, so what a caller asks for here, that no earlier result
/// is served again, already holds.
pub async fn invalidate_cache() -> ActixResult<HttpResponse> {
    ok_json!(serde_json::json!({
        "status": "invalidated"
    }))
}

/// Upper bounds on caller-supplied work. These routes run whole-graph
/// algorithms, so an unbounded value lets one request hold a blocking thread
/// indefinitely (2026-10-18 security review).
pub const MAX_PAGERANK_ITERATIONS: usize = 1_000;
/// Most ranked nodes one centrality response returns.
pub const MAX_TOP_K: usize = 1_000;
/// Requests per minute per client across `/semantic`.
pub const SEMANTIC_REQUESTS_PER_MINUTE: usize = 30;

/// One limiter for every worker: `configure` runs once per worker, and a
/// fresh limiter there would give each worker its own budget. Keyed on the
/// verified pubkey `RbacGate` places on the request, since the forwarding
/// headers the IP fallback reads are client-controlled; an unauthenticated
/// read falls back to the IP.
fn semantic_limiter() -> crate::middleware::RateLimit {
    static LIMITER: std::sync::OnceLock<crate::middleware::RateLimit> = std::sync::OnceLock::new();
    LIMITER
        .get_or_init(|| {
            crate::middleware::RateLimit::new(
                crate::middleware::RateLimitConfig::new(
                    SEMANTIC_REQUESTS_PER_MINUTE,
                    std::time::Duration::from_secs(60),
                )
                .with_user_id(),
            )
        })
        .clone()
}

/// `value` or `default`, never above `max`.
pub fn bounded(value: Option<usize>, default: usize, max: usize) -> usize {
    value.unwrap_or(default).min(max)
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/semantic")
            .wrap(semantic_limiter())
            .route("/communities", web::post().to(detect_communities))
            .route("/centrality", web::post().to(compute_centrality))
            .route("/shortest-path", web::post().to(compute_shortest_path))
            .route(
                "/constraints/generate",
                web::post().to(generate_constraints),
            )
            .route("/statistics", web::get().to(get_statistics))
            .route("/cache/invalidate", web::post().to(invalidate_cache)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[actix_rt::test]
    async fn without_a_cache_there_is_no_hit_rate() {
        let body = get_statistics().await.unwrap().into_body();
        let body = actix_web::body::to_bytes(body).await.unwrap();
        let said: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(said["data"]["cache_hit_rate"].is_null(), "{said}");
        assert!(
            said["data"].get("cache_hit_rate").is_some(),
            "the key stays"
        );
        assert_eq!(said["data"]["gpu_memory_used_mb"], 0.0);
    }

    #[test]
    fn caller_supplied_work_is_capped() {
        assert_eq!(bounded(None, 100, MAX_PAGERANK_ITERATIONS), 100);
        assert_eq!(bounded(Some(5), 100, MAX_PAGERANK_ITERATIONS), 5);
        assert_eq!(
            bounded(Some(usize::MAX), 100, MAX_PAGERANK_ITERATIONS),
            MAX_PAGERANK_ITERATIONS
        );
    }
}

/// Response gating for the semantic routes: a gated caller is answered over their view.
#[cfg(test)]
mod response_gate_tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::node::Node;

    /// Public 0, 1, 2, 4; node 3 has no `public` flag, so it is hidden. Edges: 0–1 (1),
    /// 1–2 (1), 0–3 (1), 3–4 (1), and a long visible way to 4, 2–4 (5).
    fn view() -> Arc<GraphData> {
        let nodes = (0..5)
            .map(|id| {
                let mut n = Node::new_with_id(format!("n{id}"), None);
                n.id = id;
                if id != 3 {
                    n.metadata.insert("public".into(), "true".into());
                }
                n
            })
            .collect();
        let g = Arc::new(GraphData {
            nodes,
            edges: vec![
                Edge::new(0, 1, 1.0),
                Edge::new(1, 2, 1.0),
                Edge::new(0, 3, 1.0),
                Edge::new(3, 4, 1.0),
                Edge::new(2, 4, 5.0),
            ],
            ..GraphData::default()
        });
        visionclaw_domain::utils::visibility_filter::visible_subgraph(&g, None, true)
    }

    #[test]
    fn a_shortest_path_never_names_or_routes_through_a_hidden_node() {
        let out = shortest_paths_of(&view(), 0, true).unwrap();
        let mut targets: Vec<u32> = out.distances.keys().copied().collect();
        targets.sort_unstable();
        assert_eq!(targets, vec![0, 1, 2, 4]);
        assert!(out.paths.values().flatten().all(|id| *id != 3));
    }

    /// Review M2: the old filter dropped 4 because the whole-graph run reached it through hidden
    /// 3 (distance 2), which told the caller a hidden bridge exists. Over the view, 4 is
    /// reachable the long visible way and keeps that distance.
    #[test]
    fn a_visible_target_behind_a_hidden_shortcut_keeps_its_visible_distance() {
        let out = shortest_paths_of(&view(), 0, true).unwrap();
        assert_eq!(out.distances[&4], 7.0);
        assert_eq!(out.paths[&4], vec![0, 1, 2, 4]);
    }

    #[test]
    fn distances_only_omits_paths() {
        let out = shortest_paths_of(&view(), 0, false).unwrap();
        assert_eq!(out.distances.len(), 4);
        assert!(out.paths.is_empty(), "paths were not asked for");
    }

    /// A hidden source and a source past the end both answer `None`, which the route turns
    /// into the one out-of-range error.
    #[test]
    fn a_hidden_source_reads_as_a_missing_node() {
        assert!(shortest_paths_of(&view(), 3, true).is_none());
        assert!(shortest_paths_of(&view(), 99, true).is_none());
    }

    /// `source_node_id` is a node id, not a position in the node list: with ids 0, 1, 2, 4 at
    /// positions 0 to 3, 4 is a source and 3 (the last position) is not.
    #[test]
    fn a_source_is_named_by_node_id_not_by_position() {
        let v = view();
        assert_eq!(
            v.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            [0, 1, 2, 4]
        );
        let out = shortest_paths_of(&v, 4, true).unwrap();
        assert_eq!(out.source_node, 4);
        assert_eq!(out.distances[&4], 0.0);
        assert_eq!(out.distances[&2], 5.0);
        assert!(shortest_paths_of(&v, 3, true).is_none());
    }

    /// Review item (VC-25 Open): modularity used to pass through from the whole-graph run. A
    /// gated caller's modularity is that of their view's partition, and the hidden node is in
    /// no community.
    #[test]
    fn gated_communities_and_modularity_are_the_views() {
        let g = view();
        let out = communities_of(&g);
        assert!(!out.clusters.contains_key(&3));
        assert_eq!(out.clusters.len(), 4);
        let total: usize = out.cluster_sizes.values().sum();
        assert_eq!(total, 4, "sizes count visible members only");
        let assignment: BTreeMap<u32, u32> = out
            .clusters
            .iter()
            .map(|(&id, &c)| (id, c as u32))
            .collect();
        let q = modularity(&g, &assignment);
        assert!((out.modularity - q).abs() < 1e-6);
        let mut numbers: Vec<usize> = out.cluster_sizes.keys().copied().collect();
        numbers.sort_unstable();
        assert_eq!(
            numbers,
            (0..numbers.len()).collect::<Vec<_>>(),
            "dense numbering"
        );
    }

    #[test]
    fn centrality_cuts_to_top_k_over_visible_nodes_only() {
        let all = centrality_of(&view(), 0.85, 100, None);
        assert_eq!(all.scores.len(), 4, "every visible node is scored");
        let out = centrality_of(&view(), 0.85, 100, Some(2));
        assert!(!out.scores.contains_key(&3));
        assert_eq!(
            out.scores.len(),
            2,
            "the cut is taken over visible nodes, so it is not short"
        );
        assert_eq!(out.top_nodes, all.top_nodes[..2]);
    }
}
