//! PageRank HTTP API endpoints
//!
//! Provides REST API access to GPU-accelerated PageRank centrality computation:
//! - Compute PageRank scores for all nodes
//! - Retrieve cached PageRank results
//! - Clear the PageRank cache

use actix_web::{web, HttpResponse, Result};
use log::{error, info};
use serde::{Deserialize, Serialize};

use super::caller::Caller;
use super::gpu_routes::GpuAnalyticsRoutes;
use crate::actors::gpu::pagerank_actor::{PageRankParams, PageRankResult};
use crate::actors::messages::analytics_messages::{
    ClearPageRankCache, ComputePageRank, GetPageRankResult,
};
use crate::handlers::graph_access::{caller_pubkey, node_gate_for_graph};
use crate::{error_json, ok_json, AppState};

/// PageRank computation request payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRankRequest {
    /// Damping factor (probability of following a link vs random jump).
    /// Typical value: 0.85
    pub damping_factor: Option<f32>,

    /// Maximum number of iterations (default: 100)
    pub max_iterations: Option<u32>,

    /// Convergence threshold - L1 norm of difference between iterations (default: 1e-6)
    pub epsilon: Option<f32>,

    /// Whether to normalize results so that sum = 1.0 (default: true)
    pub normalize: Option<bool>,

    /// Accepted for compatibility and ignored: there is one iteration kernel, and it gives the
    /// values both settings used to give.
    pub use_optimized: Option<bool>,
}

/// PageRank API response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRankResponse {
    pub success: bool,
    pub result: Option<PageRankPayload>,
    pub error: Option<String>,
}

impl std::fmt::Display for PageRankResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "PageRank computation successful")
        } else {
            write!(f, "PageRank computation failed: {:?}", self.error)
        }
    }
}

/// PageRank cache status response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRankCacheResponse {
    pub success: bool,
    pub cached: bool,
    pub result: Option<PageRankPayload>,
    pub error: Option<String>,
}

impl std::fmt::Display for PageRankCacheResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "PageRank result retrieved (cached={})", self.cached)
        } else {
            write!(f, "PageRank result retrieval failed: {:?}", self.error)
        }
    }
}

/// PageRank cache clear response
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRankClearResponse {
    pub success: bool,
    pub message: String,
    pub error: Option<String>,
}

impl std::fmt::Display for PageRankClearResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// Top nodes listed in a gated reply: the actor's own k (`extract_top_nodes(.., 10)`).
const VISIBLE_TOP_K: usize = 10;

/// A PageRank result: the actor's whole-graph run, or the caller's view (ADR-060).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PageRankPayload {
    /// Whole graph, indexed by position.
    Whole(PageRankResult),
    /// Computed over the caller's view, keyed by visible node id.
    Visible(super::visible_analytics::VisiblePageRankResult),
}

/// Compute PageRank centrality for all nodes in the graph
///
/// # Use Cases
/// - Identify the most important/influential nodes
/// - Size nodes proportionally to their centrality
/// - Color nodes using a gradient (low -> high centrality)
/// - Filter/highlight influential nodes
///
/// # Example
/// ```json
/// POST /api/analytics/pagerank/compute
/// {
///   "dampingFactor": 0.85,
///   "maxIterations": 100,
///   "epsilon": 1e-6,
///   "normalize": true
/// }
/// ```
/// `useOptimized` is still accepted and has no effect.
pub async fn compute_pagerank(
    data: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
    payload: web::Json<PageRankRequest>,
) -> Result<HttpResponse> {
    info!(
        "API: Computing PageRank (damping={:?}, maxIter={:?}, eps={:?})",
        payload.damping_factor, payload.max_iterations, payload.epsilon
    );
    let caller = Caller::of(&data, caller_pubkey(&caller), node_gate_for_graph);
    answer_compute(&caller, GpuAnalyticsRoutes::of(&data).as_ref(), &payload).await
}

pub(super) async fn answer_compute(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
    payload: &PageRankRequest,
) -> Result<HttpResponse> {
    let params = PageRankParams {
        damping_factor: payload.damping_factor,
        max_iterations: payload.max_iterations,
        epsilon: payload.epsilon,
        normalize: payload.normalize,
        use_optimized: payload.use_optimized,
    };
    // ADR-060: a caller whose view hides nodes is answered over that view on the CPU, keyed by
    // visible node id; the shared actor (and its cache) only ever serves whole-graph callers.
    let answer = caller
        .whole_or_view(
            |gate| {
                Ok(PageRankResponse {
                    success: true,
                    result: Some(PageRankPayload::Visible(
                        super::visible_analytics::visible_pagerank(
                            gate,
                            payload.damping_factor.unwrap_or(0.85),
                            payload.max_iterations.unwrap_or(100).clamp(1, 1000),
                            payload.epsilon.unwrap_or(1e-6),
                            VISIBLE_TOP_K,
                        ),
                    )),
                    error: None,
                })
            },
            whole_graph_pagerank(routes, params),
        )
        .await;
    match answer {
        Ok(Ok(r)) => ok_json!(r),
        Ok(Err(r)) => error_json!(r),
        Err(e) => error_json!(PageRankResponse {
            success: false,
            result: None,
            error: Some(e),
        }),
    }
}

/// Retrieve the most recently cached PageRank result
///
/// Returns the last computed PageRank result without re-running the algorithm.
/// Returns `cached: false` if no result is available yet.
///
/// # Example
/// ```json
/// GET /api/analytics/pagerank/result
/// ```
pub async fn get_pagerank_result(
    data: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    info!("API: Getting cached PageRank result");
    let caller = Caller::of(&data, caller_pubkey(&caller), node_gate_for_graph);
    answer_cached(&caller, GpuAnalyticsRoutes::of(&data).as_ref()).await
}

pub(super) async fn answer_cached(
    caller: &Caller,
    routes: Option<&GpuAnalyticsRoutes>,
) -> Result<HttpResponse> {
    // ADR-060: the cache holds a whole-graph run. A caller whose view hides nodes has no cached
    // result of their own (POST /compute answers them over their view), so they get exactly the
    // "nothing cached" reply; an unreadable graph fails closed.
    let answer = caller
        .whole_or_view(
            |_| {
                Ok(PageRankCacheResponse {
                    success: true,
                    cached: false,
                    result: None,
                    error: None,
                })
            },
            whole_graph_cached_pagerank(routes),
        )
        .await;
    match answer {
        Ok(Ok(r)) => ok_json!(r),
        Ok(Err(r)) => error_json!(r),
        Err(e) => error_json!(PageRankCacheResponse {
            success: false,
            cached: false,
            result: None,
            error: Some(e),
        }),
    }
}

/// Clear the cached PageRank result
///
/// Evicts any previously computed PageRank data from the actor's cache.
/// The next call to `/compute` will run the algorithm from scratch.
///
/// # Example
/// ```json
/// POST /api/analytics/pagerank/clear
/// ```
pub async fn clear_pagerank_cache(
    data: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<HttpResponse> {
    // The cache is shared by every full-access caller, so evicting it is an operator action:
    // only a power user may clear it. Anyone else gets the same reply as a missing route, so
    // the refusal does not advertise the operation (register VC-19 Open).
    if !may_clear_pagerank_cache(caller.0.as_ref().map(|u| u.is_power_user)) {
        return Ok(HttpResponse::NotFound().finish());
    }
    info!("API: Clearing PageRank cache");

    match whole_graph_clear_pagerank(GpuAnalyticsRoutes::of(&data).as_ref()).await {
        Ok(r) => ok_json!(r),
        Err(r) => error_json!(r),
    }
}

/// Whether a caller may evict the shared PageRank cache: `Some(true)` is a signed-in power
/// user; an ordinary user (`Some(false)`) and an anonymous caller (`None`) may not.
pub(crate) fn may_clear_pagerank_cache(is_power_user: Option<bool>) -> bool {
    is_power_user == Some(true)
}

/// The whole-graph PageRank run for a full-access caller, on the GPU through `routes`.
/// `Err` carries the failure reply.
pub(crate) async fn whole_graph_pagerank(
    routes: Option<&GpuAnalyticsRoutes>,
    params: PageRankParams,
) -> std::result::Result<PageRankResponse, PageRankResponse> {
    let failed = |e: String| PageRankResponse {
        success: false,
        result: None,
        error: Some(e),
    };
    let Some(routes) = routes else {
        return Err(failed("GPU analytics not available".to_string()));
    };
    match routes
        .pagerank
        .send(ComputePageRank {
            params: Some(params),
        })
        .await
    {
        Ok(Ok(result)) => {
            info!(
                "PageRank computed: {} nodes, converged={}, iterations={}",
                result.stats.total_nodes, result.converged, result.iterations
            );
            Ok(PageRankResponse {
                success: true,
                result: Some(PageRankPayload::Whole(result)),
                error: None,
            })
        }
        Ok(Err(e)) => {
            error!("PageRank computation failed: {}", e);
            Err(failed(e))
        }
        Err(e) => {
            error!("Failed to send message to the GPU manager: {}", e);
            Err(failed(format!("Actor communication error: {}", e)))
        }
    }
}

/// The cached whole-graph PageRank result for a full-access caller.
pub(crate) async fn whole_graph_cached_pagerank(
    routes: Option<&GpuAnalyticsRoutes>,
) -> std::result::Result<PageRankCacheResponse, PageRankCacheResponse> {
    let failed = |e: String| PageRankCacheResponse {
        success: false,
        cached: false,
        result: None,
        error: Some(e),
    };
    let Some(routes) = routes else {
        return Err(failed("GPU analytics not available".to_string()));
    };
    match routes.pagerank_cached.send(GetPageRankResult).await {
        Ok(cached) => Ok(PageRankCacheResponse {
            success: true,
            cached: cached.is_some(),
            result: cached.map(PageRankPayload::Whole),
            error: None,
        }),
        Err(e) => {
            error!("Failed to send message to the GPU manager: {}", e);
            Err(failed(format!("Actor communication error: {}", e)))
        }
    }
}

/// Evict the cached whole-graph PageRank result.
pub(crate) async fn whole_graph_clear_pagerank(
    routes: Option<&GpuAnalyticsRoutes>,
) -> std::result::Result<PageRankClearResponse, PageRankClearResponse> {
    let failed = |e: String| PageRankClearResponse {
        success: false,
        message: "Failed to clear PageRank cache".to_string(),
        error: Some(e),
    };
    let Some(routes) = routes else {
        return Err(failed("GPU analytics not available".to_string()));
    };
    match routes.pagerank_clear.send(ClearPageRankCache).await {
        Ok(()) => Ok(PageRankClearResponse {
            success: true,
            message: "PageRank cache cleared".to_string(),
            error: None,
        }),
        Err(e) => Err(failed(format!("Actor communication error: {}", e))),
    }
}

#[cfg(test)]
mod clear_gate_tests {
    use super::may_clear_pagerank_cache;

    /// The shared PageRank cache is evicted by power users only: an ordinary signed-in user
    /// and an anonymous caller are both refused (register VC-19 Open, 2026-11-06).
    #[test]
    fn only_a_power_user_may_clear_the_shared_pagerank_cache() {
        assert!(may_clear_pagerank_cache(Some(true)));
        assert!(!may_clear_pagerank_cache(Some(false)));
        assert!(!may_clear_pagerank_cache(None));
    }
}
