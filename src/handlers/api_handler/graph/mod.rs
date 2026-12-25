use crate::handlers::admin_sync_handler::{pages_stored, sync_and_reload};
use crate::services::github_sync_service::GitHubSyncService;
use crate::settings::OptionalAuth;
use crate::types::vec3::Vec3Data;
use crate::AppState;
use crate::{bad_request, error_json, ok_json};
use actix_web::{web, HttpResponse, Responder};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use visionclaw_domain::models::metadata::Metadata;
use visionclaw_domain::models::node::Node;
// GraphService direct import is no longer needed as we use actors
// use crate::services::graph_service::GraphService;
use crate::actors::messages::{GetSettlementState, SettlementSnapshot};
use crate::application::graph::queries::{
    GetAutoBalanceNotifications, GetGraphData, GetNodeMap, GetPhysicsState,
};
use crate::handlers::utils::execute_in_thread;
use hexser::QueryHandler;
use visionclaw_domain::models::graph::GraphData;

/// Fold-level ladder (Wave 3) — server-side fold-plan computation.
pub mod fold;

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SettlementState {
    pub is_settled: bool,
    pub stable_frame_count: u32,
    pub kinetic_energy: f32,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NodeWithPosition {
    pub id: u32,
    pub metadata_id: String,
    pub label: String,

    pub position: Vec3Data,
    pub velocity: Vec3Data,

    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub metadata: HashMap<String, String>,

    #[serde(rename = "type")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphResponse {
    pub nodes: Vec<Node>,
    pub edges: Vec<visionclaw_domain::models::edge::Edge>,
    pub metadata: HashMap<String, Metadata>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphResponseWithPositions {
    pub nodes: Vec<NodeWithPosition>,
    pub edges: Vec<visionclaw_domain::models::edge::Edge>,
    pub metadata: HashMap<String, Metadata>,
    pub settlement_state: SettlementState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginatedGraphResponse {
    pub nodes: Vec<Node>,
    pub edges: Vec<visionclaw_domain::models::edge::Edge>,
    pub metadata: HashMap<String, Metadata>,
    pub total_pages: usize,
    pub current_page: usize,
    pub total_items: usize,
    pub page_size: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GraphQuery {
    pub query: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub sort: Option<String>,
    pub filter: Option<String>,
    pub graph_type: Option<String>,
    /// When `true`, drop `linked_page` wikilink-stub nodes (and edges touching
    /// them) from the response at source. Mirrors the client `nodeFilter
    /// .includeLinkedPages` gate so the dominant stub population (≈14.7k of
    /// 17.1k nodes) is never transferred when it will only be hidden anyway.
    /// Absent ⇒ no stub filtering (back-compat default).
    pub exclude_linked_pages: Option<bool>,
    /// The caller's own node-filter snapshot, as JSON: the same body it sends as
    /// `filter_update` on `/wss` (ADR-2183 D2, ADR-2192). With `enabled && server_remove`
    /// the nodes its stream drops (failing predicates, beyond `max_nodes`) are dropped here
    /// too, through the same function, so a REST reload cannot re-expand a thinned view.
    /// Absent ⇒ no removal (the XR client and other callers only grey).
    pub node_filter: Option<String>,
    /// When `true`, answer only the nodes, without edges or metadata. A client that already holds
    /// the graph and has no position stream asks this way to move its nodes (ADR-2251); the edges
    /// and metadata are most of the body. Absent ⇒ the whole graph.
    pub positions_only: Option<bool>,
}

/// The three node populations, mirroring the wire flag bits in
/// `src/utils/binary_protocol.rs` (AGENT `0x80000000`, KNOWLEDGE `0x40000000`,
/// ONTOLOGY via `ONTOLOGY_TYPE_MASK 0x1C000000`). On the REST path node ids are
/// carried *unflagged* (flags are applied only at binary-encode time), so the
/// authoritative classifier here is `node_type` (the SSOT after the T1 fix),
/// with a metadata fallback. `graph_type` absent ⇒ no filtering (all nodes).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PopulationFilter {
    Agent,
    Knowledge,
    Ontology,
}

impl PopulationFilter {
    fn parse(raw: Option<&str>) -> Option<Self> {
        match raw {
            Some("agent") => Some(Self::Agent),
            Some("knowledge") => Some(Self::Knowledge),
            Some("ontology") => Some(Self::Ontology),
            _ => None, // absent / unknown ⇒ no filter
        }
    }

    /// True if a node belongs to this population. Corresponds bit-for-bit to the
    /// `binary_protocol::is_agent_node` / `is_knowledge_node` / `is_ontology_node`
    /// predicates the wire encoder applies, expressed over `node_type`.
    fn matches(self, node_type: Option<&str>, metadata: &HashMap<String, String>) -> bool {
        let nt = node_type.unwrap_or("");
        match self {
            // AGENT_NODE_FLAG (0x80000000)
            Self::Agent => nt == "agent" || nt == "bot" || metadata.contains_key("agentType"),
            // KNOWLEDGE_NODE_FLAG (0x40000000)
            Self::Knowledge => nt == "page" || nt == "linked_page" || nt.is_empty(),
            // ONTOLOGY_TYPE_MASK (0x1C000000) — class/individual/property subtypes
            Self::Ontology => {
                nt.starts_with("owl_")
                    || nt == "ontology_node"
                    || metadata.contains_key("owl_class_iri")
            }
        }
    }
}

/// Fetch the honest, live physics settlement telemetry from the GPU force-compute
/// actor. Returns `None` when the actor is not yet available or no physics tick
/// has produced positions, so callers fall back to run-state-derived defaults.
async fn fetch_settlement(state: &web::Data<AppState>) -> Option<SettlementSnapshot> {
    let gpu_addr = state.get_gpu_compute_addr().await?;
    match gpu_addr.send(GetSettlementState).await {
        Ok(Ok(snapshot)) => Some(snapshot),
        Ok(Err(e)) => {
            debug!("GetSettlementState returned no telemetry yet: {}", e);
            None
        }
        Err(e) => {
            warn!("Mailbox error querying settlement state: {}", e);
            None
        }
    }
}

/// Build the client-facing `SettlementState` from live telemetry when present,
/// else from run-state truth (`is_settled = !running`, zeroed counters). Honest:
/// never claims settled/KE=0 while the GPU actor reports motion.
fn build_settlement_state(
    settlement: Option<&SettlementSnapshot>,
    physics_running: bool,
) -> SettlementState {
    match settlement {
        Some(s) => SettlementState {
            is_settled: s.is_settled,
            stable_frame_count: s.stable_frame_count,
            kinetic_energy: s.kinetic_energy as f32,
        },
        None => SettlementState {
            is_settled: !physics_running,
            stable_frame_count: 0,
            kinetic_energy: 0.0,
        },
    }
}

/// Compact physics state for status displays: `GET /api/graph/settlement`.
///
/// Both clients show "settling / settled / GPU unavailable" without pulling the whole
/// graph (`/api/graph/data` is tens of MB). `telemetry_live` says whether the GPU actor
/// answered; when false the settlement fields are run-state fallbacks, not measurements.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsStateSummary {
    pub settlement_state: SettlementState,
    pub telemetry_live: bool,
    pub physics_running: bool,
    /// There is no engine, as without a graphics card: stopped, and not because somebody paused it.
    pub engine_missing: bool,
    /// The engine is there but stopped after errors. A changed force starts it again.
    pub engine_failed: bool,
}

pub fn physics_state_summary(settlement: Option<&SettlementSnapshot>) -> PhysicsStateSummary {
    let physics_running = settlement.map(|s| s.physics_running).unwrap_or(false);
    PhysicsStateSummary {
        settlement_state: build_settlement_state(settlement, physics_running),
        telemetry_live: settlement.is_some(),
        physics_running,
        engine_missing: settlement.is_some_and(|s| s.engine_missing),
        engine_failed: settlement.is_some_and(|s| s.engine_failed),
    }
}

pub async fn get_physics_state_summary(state: web::Data<AppState>) -> impl Responder {
    // The GPU actor is the only source of truth for both the numbers and whether the loop is
    // running. (The graph repository's `get_physics_state` is a stub returning "not running".)
    let settlement = fetch_settlement(&state).await;
    HttpResponse::Ok().json(physics_state_summary(settlement.as_ref()))
}

/// The 503 answered while the stored graph is not served: `graph_loading` (retry
/// shortly) or `graph_load_failed`. `None` once the graph is ready.
pub(crate) fn graph_not_ready_response(
    load: crate::actors::graph_readiness::GraphLoad,
) -> Option<HttpResponse> {
    use crate::actors::graph_readiness::GraphLoad;
    let (code, message) = match load {
        GraphLoad::Ready => return None,
        GraphLoad::Loading => (
            "graph_loading",
            "The stored graph is still loading; retry shortly.",
        ),
        GraphLoad::Failed => ("graph_load_failed", "The stored graph failed to load."),
    };
    Some(
        HttpResponse::ServiceUnavailable()
            .insert_header(("Retry-After", "5"))
            .json(serde_json::json!({ "error": code, "message": message })),
    )
}

/// The answer of every route that serves the graph while there is none to serve: the listener is up
/// before the stored graph is loaded and placed. Waits (bounded) for it, rather than have an empty
/// graph or old positions taken for the real thing. `None` once the graph is ready.
pub(crate) async fn graph_unavailable(state: &AppState) -> Option<HttpResponse> {
    let load = state
        .graph_readiness
        .wait(crate::actors::graph_readiness::REST_GRAPH_WAIT)
        .await;
    graph_not_ready_response(load)
}

pub async fn get_graph_data(
    state: web::Data<AppState>,
    query: web::Query<GraphQuery>,
    caller: OptionalAuth,
) -> impl Responder {
    info!(
        "Received request for graph data (CQRS Phase 1D), graph_type={:?}",
        query.graph_type
    );

    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok(unavailable);
    }

    let graph_handler = state.graph_query_handlers.get_graph_data.clone();
    let node_map_handler = state.graph_query_handlers.get_node_map.clone();
    let physics_handler = state.graph_query_handlers.get_physics_state.clone();

    let graph_future =
        execute_in_thread(move || graph_handler.handle(GetGraphData).map_err(Box::new));
    let node_map_future =
        execute_in_thread(move || node_map_handler.handle(GetNodeMap).map_err(Box::new));
    let physics_future =
        execute_in_thread(move || physics_handler.handle(GetPhysicsState).map_err(Box::new));

    // Live physics settlement telemetry, fetched concurrently with the CQRS
    // queries. `None` ⇒ GPU actor not up / no tick yet ⇒ run-state fallback.
    let settlement_future = fetch_settlement(&state);

    let (graph_result, node_map_result, physics_result, settlement) = tokio::join!(
        graph_future,
        node_map_future,
        physics_future,
        settlement_future
    );

    match (graph_result, node_map_result, physics_result) {
        (Ok(Ok(graph_data)), Ok(Ok(_node_map)), Ok(Ok(physics_state))) => {
            debug!(
                "Preparing enhanced graph response with {} nodes, {} edges, physics state: {:?}",
                graph_data.nodes.len(),
                graph_data.edges.len(),
                physics_state
            );

            let removal = match query
                .node_filter
                .as_deref()
                .map(removal_filter_from_snapshot)
            {
                Some(Ok(f)) => f,
                Some(Err(e)) => {
                    return Ok(HttpResponse::BadRequest().json(serde_json::json!({ "error": e })))
                }
                None => None,
            };
            let (filtered_nodes, filtered_edges, visible_metadata) = graph_data_projection(
                &graph_data,
                &query,
                caller_pubkey(&caller),
                visionclaw_domain::utils::visibility_filter::filter_enabled(),
                removal.as_ref(),
            );

            let response = GraphResponseWithPositions {
                nodes: filtered_nodes,
                edges: filtered_edges,
                metadata: visible_metadata,
                // Honest settlement telemetry from the GPU force-compute actor;
                // falls back to run-state truth only when no telemetry exists.
                settlement_state: build_settlement_state(
                    settlement.as_ref(),
                    settlement
                        .as_ref()
                        .map(|snap| snap.physics_running)
                        .unwrap_or(false),
                ),
            };

            info!(
                "Sending graph data with {} nodes (CQRS query handlers)",
                response.nodes.len()
            );

            ok_json!(response)
        }
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
            error!("Thread execution error: {}", e);
            Ok::<HttpResponse, actix_web::Error>(
                HttpResponse::InternalServerError()
                    .json(serde_json::json!({"error": "Internal server error"})),
            )
        }
        (Ok(Err(e)), _, _) | (_, Ok(Err(e)), _) | (_, _, Ok(Err(e))) => {
            error!("Failed to fetch graph data (CQRS): {}", e);
            Ok(HttpResponse::InternalServerError()
                .json(serde_json::json!({"error": "Failed to retrieve graph data"})))
        }
    }
}

/// The removal filter a `node_filter` snapshot describes: parsed with the `/wss`
/// `filter_update` parser and mapped with the coordinator's own function, so REST and the
/// stream read the same filter the same way. `None` unless it asks for server removal.
pub(crate) fn removal_filter_from_snapshot(
    json: &str,
) -> Result<Option<crate::actors::client_coordinator_actor::ClientFilter>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("node_filter is not JSON: {}", e))?;
    let update =
        crate::handlers::socket_flow_handler::filter_auth::filter_update_from_wire(0, &value);
    let mut filter = crate::actors::client_coordinator_actor::ClientFilter::default();
    crate::actors::client_filter::apply_filter_update(&mut filter, &update)?;
    Ok((filter.enabled && filter.server_remove).then_some(filter))
}

/// The `GET /api/graph/data` node, edge and metadata projection for one caller: the ADR-060
/// visibility gate (the same `visible_subgraph` the `/wss` load applies), then the population and
/// linked-page filters, then, when `removal` is given, the node filter's server-side removal
/// (the same `recompute_filtered_nodes` the `/wss` stream uses), then the edges with both
/// endpoints kept.
pub(crate) fn graph_data_projection(
    graph_data: &Arc<GraphData>,
    query: &GraphQuery,
    caller_pubkey: Option<&str>,
    visibility_filter_on: bool,
    removal: Option<&crate::actors::client_coordinator_actor::ClientFilter>,
) -> (
    Vec<NodeWithPosition>,
    Vec<visionclaw_domain::models::edge::Edge>,
    HashMap<String, Metadata>,
) {
    let graph_data = &visionclaw_domain::utils::visibility_filter::visible_subgraph(
        graph_data,
        caller_pubkey,
        visibility_filter_on,
    );
    let nodes_with_positions: Vec<NodeWithPosition> = graph_data
        .nodes
        .iter()
        .map(|node| NodeWithPosition {
            id: node.id,
            metadata_id: node.metadata_id.clone(),
            label: node.label.clone(),
            position: node.data.position().into(),
            velocity: node.data.velocity().into(),
            metadata: node.metadata.clone(),
            node_type: node.node_type.clone(),
            size: node.size,
            color: node.color.clone(),
            weight: node.weight,
            group: node.group.clone(),
        })
        .collect();

    // Server-side population filtering (PRD-018 WS-4). `graph_type`
    // absent ⇒ all nodes (behaviour unchanged). Population membership is
    // defined by `PopulationFilter`, which mirrors the binary-protocol
    // flag bits so the REST and wire classifications agree.
    let population = PopulationFilter::parse(query.graph_type.as_deref());
    // linked_page stub gate (mirrors client nodeFilter.includeLinkedPages).
    // Authoritative origin is metadata["type"] (matches the client
    // `nodePopulationType` precedence), with node_type as the fallback.
    let exclude_linked_pages = query.exclude_linked_pages.unwrap_or(false);
    let filtered_nodes: Vec<NodeWithPosition> = nodes_with_positions
        .into_iter()
        .filter(|node| match population {
            Some(p) => p.matches(node.node_type.as_deref(), &node.metadata),
            None => true,
        })
        .filter(|node| {
            if !exclude_linked_pages {
                return true;
            }
            let origin = node
                .metadata
                .get("type")
                .map(String::as_str)
                .or(node.node_type.as_deref())
                .unwrap_or("");
            origin != "linked_page"
        })
        .collect();

    // ADR-2192: the stream's server-side removal, through the stream's function, with this
    // view's population admitted first so the cap keeps the best N of what was asked for.
    let filtered_nodes = match removal {
        Some(filter) => {
            let mut filter = filter.clone();
            let admit = |node: &visionclaw_domain::models::node::Node| {
                population.map_or(true, |p| {
                    p.matches(node.node_type.as_deref(), &node.metadata)
                }) && !(exclude_linked_pages && node.population_type() == Some("linked_page"))
            };
            crate::actors::client_filter::recompute_filtered_nodes_admitting(
                &mut filter,
                graph_data,
                &admit,
            );
            filtered_nodes
                .into_iter()
                .filter(|n| filter.admits(n.id))
                .collect()
        }
        None => filtered_nodes,
    };

    // Only now: the filters above read node metadata.
    if query.positions_only.unwrap_or(false) {
        let mut nodes = filtered_nodes;
        for node in &mut nodes {
            node.metadata.clear();
        }
        return (nodes, Vec::new(), HashMap::new());
    }

    // Filter edges to only include those connecting filtered nodes
    let filtered_node_ids: std::collections::HashSet<u32> =
        filtered_nodes.iter().map(|n| n.id).collect();
    let filtered_edges: Vec<_> = graph_data
        .edges
        .iter()
        .filter(|e| filtered_node_ids.contains(&e.source) && filtered_node_ids.contains(&e.target))
        .cloned()
        .collect();

    (filtered_nodes, filtered_edges, graph_data.metadata.clone())
}

pub async fn get_paginated_graph_data(
    state: web::Data<AppState>,
    query: web::Query<GraphQuery>,
    caller: OptionalAuth,
) -> impl Responder {
    info!(
        "Received request for paginated graph data (CQRS Phase 1D): {:?}",
        query
    );

    let page = query.page.map(|p| p.saturating_sub(1)).unwrap_or(0);
    let page_size = query.page_size.unwrap_or(100);

    if page_size == 0 {
        error!("Invalid page size: {}", page_size);
        return bad_request!("Page size must be greater than 0");
    }
    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok(unavailable);
    }

    let graph_handler = state.graph_query_handlers.get_graph_data.clone();
    let graph_result =
        execute_in_thread(move || graph_handler.handle(GetGraphData).map_err(Box::new)).await;

    // Gate first, so the page counts and `total_items` describe only what this caller may see.
    let graph_data_owned = match graph_result {
        Ok(Ok(g_owned)) => caller_view(&g_owned, &caller),
        Ok(Err(e)) => {
            error!("Failed to get graph data for pagination (CQRS): {}", e);
            return Ok(HttpResponse::InternalServerError()
                .json(serde_json::json!({"error": "Failed to retrieve graph data"})));
        }
        Err(e) => {
            error!("Thread execution error: {}", e);
            return Ok(HttpResponse::InternalServerError()
                .json(serde_json::json!({"error": "Internal server error"})));
        }
    };

    let total_items = graph_data_owned.nodes.len();

    if total_items == 0 {
        debug!("Graph is empty");
        return ok_json!(PaginatedGraphResponse {
            nodes: Vec::new(),
            edges: Vec::new(),
            metadata: HashMap::new(),
            total_pages: 0,
            current_page: 1,
            total_items: 0,
            page_size,
        });
    }

    let total_pages = total_items.div_ceil(page_size);

    if page >= total_pages {
        warn!(
            "Requested page {} exceeds total pages {}",
            page + 1,
            total_pages
        );
        return bad_request!(
            "Page {} exceeds total available pages {}",
            page + 1,
            total_pages
        );
    }

    let start = page * page_size;
    let end = std::cmp::min(start + page_size, total_items);

    debug!(
        "Calculating slice from {} to {} out of {} total items",
        start, end, total_items
    );

    let page_nodes = graph_data_owned.nodes[start..end].to_vec();

    let node_ids: std::collections::HashSet<_> = page_nodes.iter().map(|node| node.id).collect();

    let relevant_edges: Vec<_> = graph_data_owned
        .edges
        .iter()
        .filter(|edge| node_ids.contains(&edge.source) || node_ids.contains(&edge.target))
        .cloned()
        .collect();

    debug!(
        "Found {} relevant edges for {} nodes (CQRS)",
        relevant_edges.len(),
        page_nodes.len()
    );

    let response = PaginatedGraphResponse {
        nodes: page_nodes,
        edges: relevant_edges,
        metadata: graph_data_owned.metadata.clone(),
        total_pages,
        current_page: page + 1,
        total_items,
        page_size,
    };

    ok_json!(response)
}

pub async fn refresh_graph(state: web::Data<AppState>, caller: OptionalAuth) -> impl Responder {
    info!("Received request to refresh graph (CQRS Phase 1D)");
    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok(unavailable);
    }

    let graph_handler = state.graph_query_handlers.get_graph_data.clone();
    let graph_result =
        execute_in_thread(move || graph_handler.handle(GetGraphData).map_err(Box::new)).await;

    match graph_result {
        Ok(Ok(graph_data_owned)) => {
            let graph_data_owned = caller_view(&graph_data_owned, &caller);
            debug!(
                "Returning current graph state with {} nodes and {} edges (CQRS)",
                graph_data_owned.nodes.len(),
                graph_data_owned.edges.len()
            );

            let response = GraphResponse {
                nodes: graph_data_owned.nodes.clone(),
                edges: graph_data_owned.edges.clone(),
                metadata: graph_data_owned.metadata.clone(),
            };

            ok_json!(serde_json::json!({
                "success": true,
                "message": "Graph data retrieved successfully",
                "data": response
            }))
        }
        Ok(Err(e)) => {
            error!("Failed to get current graph data (CQRS): {}", e);
            error_json!("Failed to retrieve current graph data")
        }
        Err(e) => {
            error!("Thread execution error: {}", e);
            error_json!("Internal server error")
        }
    }
}

/// `POST /api/graph/update`: sync the configured corpus and reload the graph.
pub async fn update_graph(
    state: web::Data<AppState>,
    sync_service: web::Data<Arc<GitHubSyncService>>,
) -> impl Responder {
    info!("Received request to update graph");

    match sync_and_reload(
        &sync_service,
        state.graph_service_addr.clone().recipient(),
        false,
    )
    .await
    .and_then(pages_stored)
    {
        Ok((pages, _)) if pages.is_empty() => ok_json!(serde_json::json!({
            "success": true,
            "message": "No updates needed"
        })),
        Ok((pages, errors)) => {
            let mut reply = serde_json::json!({
                "success": true,
                "message": format!("Graph updated with {} new files", pages.len())
            });
            if errors > 0 {
                reply["errors"] = serde_json::json!(errors);
            }
            ok_json!(reply)
        }
        Err(e) => {
            error!("Failed to fetch and process files: {}", e);
            Ok(HttpResponse::InternalServerError().json(serde_json::json!({
                "success": false,
                "error": format!("Failed to fetch and process files: {}", e)
            })))
        }
    }
}

// Auto-balance notifications endpoint
pub async fn get_auto_balance_notifications(
    state: web::Data<AppState>,
    query: web::Query<serde_json::Value>,
) -> impl Responder {
    let since_timestamp = query.get("since").and_then(|v| v.as_i64());

    info!("Fetching auto-balance notifications (CQRS Phase 1D)");

    let handler = state
        .graph_query_handlers
        .get_auto_balance_notifications
        .clone();
    let query_obj = GetAutoBalanceNotifications { since_timestamp };

    let result = execute_in_thread(move || handler.handle(query_obj).map_err(Box::new)).await;

    match result {
        Ok(Ok(notifications)) => ok_json!(serde_json::json!({
            "success": true,
            "notifications": notifications
        })),
        Ok(Err(e)) => {
            error!("Failed to get auto-balance notifications (CQRS): {}", e);
            error_json!("Failed to retrieve notifications")
        }
        Err(e) => {
            error!("Thread execution error: {}", e);
            error_json!("Internal server error")
        }
    }
}

/// The `/positions` body for a caller. `visible` is the caller's visible node ids when the
/// filter is on: positions are filtered to them, and `numNodes` and the bounding box are taken
/// over what is left, so a hidden node's position shapes nothing in the reply (ADR-060).
/// `settled`, `stableFrameCount` and `kineticEnergy` are the simulation's own convergence
/// telemetry, carry no node identity or position, and are the values `/api/graph/settlement`
/// and the `/api/graph/data` `settlementState` already serve to every caller.
fn positions_reply(
    snapshot: &crate::actors::messages::CurrentPositionsSnapshot,
    visible: Option<&std::collections::HashSet<u32>>,
) -> serde_json::Value {
    let kept: Vec<&(u32, f32, f32, f32)> = snapshot
        .positions
        .iter()
        .filter(|(id, _, _, _)| visible.is_none_or(|v| v.contains(id)))
        .collect();
    let bounding_box = if visible.is_none() {
        snapshot.bounding_box.clone()
    } else if kept.is_empty() {
        crate::actors::messages::BoundingBox {
            min_x: 0.0,
            min_y: 0.0,
            min_z: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            max_z: 0.0,
        }
    } else {
        kept.iter().fold(
            crate::actors::messages::BoundingBox {
                min_x: f32::MAX,
                min_y: f32::MAX,
                min_z: f32::MAX,
                max_x: f32::MIN,
                max_y: f32::MIN,
                max_z: f32::MIN,
            },
            |b, &&(_, x, y, z)| crate::actors::messages::BoundingBox {
                min_x: b.min_x.min(x),
                min_y: b.min_y.min(y),
                min_z: b.min_z.min(z),
                max_x: b.max_x.max(x),
                max_y: b.max_y.max(y),
                max_z: b.max_z.max(z),
            },
        )
    };
    let positions: Vec<serde_json::Value> = kept
        .iter()
        .map(|(id, x, y, z)| serde_json::json!({ "id": id, "x": x, "y": y, "z": z }))
        .collect();
    serde_json::json!({
        "success": true,
        "data": {
            "positions": positions,
            "metadata": {
                "numNodes": positions.len(),
                "settled": snapshot.settled,
                "stableFrameCount": snapshot.stable_frame_count,
                "kineticEnergy": snapshot.kinetic_energy,
                "boundingBox": {
                    "min": {
                        "x": bounding_box.min_x,
                        "y": bounding_box.min_y,
                        "z": bounding_box.min_z
                    },
                    "max": {
                        "x": bounding_box.max_x,
                        "y": bounding_box.max_y,
                        "z": bounding_box.max_z
                    }
                }
            }
        }
    })
}

/// Return the current GPU-computed node positions (not the initial loaded zeros).
///
/// `GET /api/graph/positions`
pub async fn get_graph_positions(
    state: web::Data<AppState>,
    caller: OptionalAuth,
) -> impl Responder {
    // Acquire ForceComputeActor address
    let gpu_addr = match state.get_gpu_compute_addr().await {
        Some(addr) => addr,
        None => {
            return HttpResponse::ServiceUnavailable().json(serde_json::json!({
                "success": false,
                "error": "GPU compute actor not available"
            }));
        }
    };

    use crate::actors::messages::GetCurrentPositions;

    match gpu_addr.send(GetCurrentPositions).await {
        Ok(Ok(snapshot)) => {
            // ADR-060: the snapshot is keyed by node id (`GetCurrentPositions` maps each GPU slot
            // to its node id and skips unmapped slots), so the caller's visible node ids filter
            // it. No graph snapshot means no visibility decision: fail closed.
            let visible: Option<std::collections::HashSet<u32>> =
                if visionclaw_domain::utils::visibility_filter::filter_enabled() {
                    match fetch_graph_snapshot(&state, &caller).await {
                        Ok(graph) => Some(graph.nodes.iter().map(|n| n.id).collect()),
                        Err(e) => {
                            error!(
                                "positions: graph snapshot unavailable for the visibility gate: {}",
                                e
                            );
                            return HttpResponse::ServiceUnavailable().json(serde_json::json!({
                                "success": false,
                                "error": "Graph state not available"
                            }));
                        }
                    }
                } else {
                    None
                };
            HttpResponse::Ok().json(positions_reply(&snapshot, visible.as_ref()))
        }
        Ok(Err(e)) => {
            warn!("GetCurrentPositions returned error: {}", e);
            HttpResponse::Ok().json(serde_json::json!({
                "success": false,
                "error": e
            }))
        }
        Err(e) => {
            error!("Mailbox error sending GetCurrentPositions: {}", e);
            HttpResponse::InternalServerError().json(serde_json::json!({
                "success": false,
                "error": format!("Actor mailbox error: {}", e)
            }))
        }
    }
}

// ---------------------------------------------------------------------------
// Graph2VR "predicate-count-first expansion" (relations + expand)
// ---------------------------------------------------------------------------
//
// Two read-only endpoints that let a client browse the graph one predicate at a
// time (the Graph2VR interaction model): first ask "what relations does this
// node have, and how many of each?" (`/relations`), then pull just the
// neighbours along one chosen predicate/direction (`/expand`). Both operate over
// the in-memory `GraphData` obtained via the same `GetGraphData` CQRS query the
// other read endpoints use, so they see exactly the live graph.

/// Untyped edges (no `edge_type`) are grouped under this synthetic predicate.
const UNTYPED_EDGE_GROUP: &str = "linked";

/// Group key for an edge: its `edge_type` predicate, or `linked` when untyped.
fn edge_group_key(edge: &visionclaw_domain::models::edge::Edge) -> &str {
    match edge.edge_type.as_deref() {
        Some(t) if !t.is_empty() => t,
        _ => UNTYPED_EDGE_GROUP,
    }
}

/// Human-readable form of an edge-type key. Snake/kebab tokens become
/// space-separated Capitalised words (`is_subclass_of` -> `Is Subclass Of`);
/// anything already spaced is title-cased word-by-word.
fn prettify_edge_label(key: &str) -> String {
    let words: Vec<String> = key
        .split(['_', '-', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        key.to_string()
    } else {
        words.join(" ")
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RelationCount {
    pub edge_type: String,
    pub label: String,
    pub count: u32,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct RelationsResponse {
    pub outgoing: Vec<RelationCount>,
    pub incoming: Vec<RelationCount>,
}

/// Aggregate the edges incident to `node_id`, grouped by predicate and split by
/// direction. Outgoing = edge.source == node_id, incoming = edge.target ==
/// node_id (a self-loop contributes to both). Within each direction the counts
/// are returned heaviest-first (highest count), ties broken alphabetically by
/// edge type for deterministic output — this is the "predicate-count-first"
/// ordering Graph2VR presents to the user.
fn aggregate_relations(
    edges: &[visionclaw_domain::models::edge::Edge],
    node_id: u32,
) -> RelationsResponse {
    use std::collections::BTreeMap;
    let mut outgoing: BTreeMap<String, u32> = BTreeMap::new();
    let mut incoming: BTreeMap<String, u32> = BTreeMap::new();

    for edge in edges {
        let key = edge_group_key(edge);
        if edge.source == node_id {
            *outgoing.entry(key.to_string()).or_insert(0) += 1;
        }
        if edge.target == node_id {
            *incoming.entry(key.to_string()).or_insert(0) += 1;
        }
    }

    fn to_sorted(map: BTreeMap<String, u32>) -> Vec<RelationCount> {
        let mut v: Vec<RelationCount> = map
            .into_iter()
            .map(|(edge_type, count)| RelationCount {
                label: prettify_edge_label(&edge_type),
                edge_type,
                count,
            })
            .collect();
        // Heaviest predicate-count first; alphabetical by type on ties.
        v.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.edge_type.cmp(&b.edge_type))
        });
        v
    }

    RelationsResponse {
        outgoing: to_sorted(outgoing),
        incoming: to_sorted(incoming),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandRequest {
    pub edge_type: String,
    pub direction: ExpandDirection,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExpandDirection {
    Outgoing,
    Incoming,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExpandNode {
    pub id: u32,
    pub metadata_id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_type: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExpandEdge {
    pub source: u32,
    pub target: u32,
    pub edge_type: String,
    pub weight: f32,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ExpandResponse {
    pub nodes: Vec<ExpandNode>,
    pub edges: Vec<ExpandEdge>,
}

const EXPAND_DEFAULT_LIMIT: u32 = 25;
const EXPAND_MAX_LIMIT: u32 = 500;

/// Clamp an optional caller limit to `[1, EXPAND_MAX_LIMIT]`, defaulting to
/// `EXPAND_DEFAULT_LIMIT` when absent. A supplied `0` is treated as the default
/// rather than an empty page (defensive: avoids a silently useless response).
fn clamp_expand_limit(limit: Option<u32>) -> u32 {
    match limit {
        None | Some(0) => EXPAND_DEFAULT_LIMIT,
        Some(n) => n.min(EXPAND_MAX_LIMIT),
    }
}

/// Pure expansion core: neighbours of `node_id` along edges whose group key
/// equals `edge_type`, in `direction`, heaviest-weight first, capped at `limit`.
/// `node_lookup` resolves a neighbour id to its `(metadata_id, label,
/// node_type)`; unknown neighbours are skipped (a dangling edge target must not
/// fabricate a node). Read-only — never mutates the graph.
fn expand_neighbours<'a, F>(
    edges: &[visionclaw_domain::models::edge::Edge],
    node_id: u32,
    edge_type: &str,
    direction: ExpandDirection,
    limit: u32,
    mut node_lookup: F,
) -> ExpandResponse
where
    F: FnMut(u32) -> Option<(&'a str, &'a str, Option<String>)>,
{
    if limit == 0 {
        return ExpandResponse {
            nodes: Vec::new(),
            edges: Vec::new(),
        };
    }

    // Bounded top-k selection: the limit is pushed *into* the scan so memory
    // stays O(limit), not O(matches). A single O(edges) pass feeds a
    // `limit`-sized min-heap whose top is always the current worst-ranked edge
    // (lowest weight, ties broken by later position); once full, each new match
    // evicts that worst element. This caps allocation regardless of how many
    // edges of the requested predicate exist (DoS surface with 145k+ edges).
    struct HeapItem<'e> {
        weight: f32,
        seq: u32,
        edge: &'e visionclaw_domain::models::edge::Edge,
    }
    impl<'e> PartialEq for HeapItem<'e> {
        fn eq(&self, other: &Self) -> bool {
            self.weight.to_bits() == other.weight.to_bits() && self.seq == other.seq
        }
    }
    impl<'e> Eq for HeapItem<'e> {}
    impl<'e> Ord for HeapItem<'e> {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            // Max-heap where the "greatest" (top) is the WORST-ranked edge:
            // lower weight is worse; on a weight tie the later (higher seq) is
            // worse, so equal-weight ties keep earlier edges (stable ordering).
            other
                .weight
                .total_cmp(&self.weight)
                .then_with(|| self.seq.cmp(&other.seq))
        }
    }
    impl<'e> PartialOrd for HeapItem<'e> {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    let mut heap: std::collections::BinaryHeap<HeapItem> = std::collections::BinaryHeap::new();
    let limit_usize = limit as usize;
    let mut seq: u32 = 0;
    for edge in edges.iter() {
        if edge_group_key(edge) != edge_type {
            continue;
        }
        let matches_dir = match direction {
            ExpandDirection::Outgoing => edge.source == node_id,
            ExpandDirection::Incoming => edge.target == node_id,
        };
        if !matches_dir {
            continue;
        }
        heap.push(HeapItem {
            weight: edge.weight,
            seq,
            edge,
        });
        seq = seq.wrapping_add(1);
        if heap.len() > limit_usize {
            heap.pop(); // evict current worst
        }
    }

    // Drain and order heaviest-weight first (ties keep earlier position).
    let mut matched: Vec<HeapItem> = heap.into_vec();
    matched.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.seq.cmp(&b.seq))
    });

    let mut nodes: Vec<ExpandNode> = Vec::new();
    let mut out_edges: Vec<ExpandEdge> = Vec::new();
    let mut seen_nodes: std::collections::HashSet<u32> = std::collections::HashSet::new();

    for item in matched.into_iter() {
        let edge = item.edge;
        let neighbour = match direction {
            ExpandDirection::Outgoing => edge.target,
            ExpandDirection::Incoming => edge.source,
        };
        if let Some((metadata_id, label, node_type)) = node_lookup(neighbour) {
            if seen_nodes.insert(neighbour) {
                nodes.push(ExpandNode {
                    id: neighbour,
                    metadata_id: metadata_id.to_string(),
                    label: label.to_string(),
                    node_type,
                });
            }
            out_edges.push(ExpandEdge {
                source: edge.source,
                target: edge.target,
                edge_type: edge_group_key(edge).to_string(),
                weight: edge.weight,
            });
        }
    }

    ExpandResponse {
        nodes,
        edges: out_edges,
    }
}

/// Fetch the live in-memory graph snapshot directly from the `GraphStateActor`
/// in the handler's own async context — no per-request Tokio runtime.
///
/// The CQRS `GetGraphData` *query handler* spins up a fresh `tokio::runtime::
/// Runtime` on every call (it is a sync `QueryHandler`); for a public,
/// unauthenticated route that scans every edge that is a needless per-request
/// cost and a DoS lever. We instead resolve the actor address from the
/// supervisor and `send` the `GetGraphData` actor message asynchronously. The
/// result is an `Arc<GraphData>` clone — cheap, no graph copy.
async fn fetch_graph_snapshot(
    state: &web::Data<AppState>,
    caller: &OptionalAuth,
) -> Result<Arc<GraphData>, String> {
    fetch_graph_view(state, caller)
        .await
        .map(|(graph, _)| graph)
}

/// [`fetch_graph_snapshot`], plus whether the caller's view is the whole graph (`true` when the
/// visibility gate removed nothing). A cache shared across callers may only hold whole-graph
/// results, since a per-caller view can carry that caller's private ids.
pub(super) async fn fetch_graph_view(
    state: &web::Data<AppState>,
    caller: &OptionalAuth,
) -> Result<(Arc<GraphData>, bool), String> {
    use crate::actors::messages::{GetGraphData as ActorGetGraphData, GetGraphStateActor};

    let actor = state
        .graph_service_addr
        .send(GetGraphStateActor)
        .await
        .map_err(|e| format!("supervisor mailbox error: {}", e))?
        .ok_or_else(|| "GraphStateActor not initialised in supervisor".to_string())?;

    let graph = actor
        .send(ActorGetGraphData)
        .await
        .map_err(|e| format!("graph actor mailbox error: {}", e))??;
    let view = caller_view(&graph, caller);
    // By the nodes, not by whether it is the same graph: the view is another one as soon as a link
    // to a page that nobody sees was cut out of some text, and everybody who sees every node gets
    // that same view.
    let whole = view.nodes.len() == graph.nodes.len();
    Ok((view, whole))
}

use crate::handlers::graph_access::{caller_pubkey, caller_view};

/// `GET /api/graph/node/{id}/relations`
///
/// Predicate-count summary for one node: for each edge-type incident to the
/// node, how many outgoing and incoming edges of that type exist. 404 if the
/// node id is not present in the graph.
///
/// The `{id}` may arrive as a *flagged wire id* from an XR/binary client (bits
/// 26-31 carry node-type flags); it is masked with `NODE_ID_MASK` back to the
/// bare 26-bit id before lookup so a flagged id does not spuriously 404.
pub async fn get_node_relations(
    state: web::Data<AppState>,
    path: web::Path<u32>,
    caller: OptionalAuth,
) -> impl Responder {
    let node_id = path.into_inner() & crate::utils::binary_protocol::NODE_ID_MASK;

    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok::<HttpResponse, actix_web::Error>(unavailable);
    }
    let graph_data = match fetch_graph_snapshot(&state, &caller).await {
        Ok(g) => g,
        Err(e) => {
            error!("Failed to get graph data for relations: {}", e);
            return Ok::<HttpResponse, actix_web::Error>(
                HttpResponse::InternalServerError()
                    .json(serde_json::json!({"error": "Failed to retrieve graph data"})),
            );
        }
    };

    if !graph_data.nodes.iter().any(|n| n.id == node_id) {
        return Ok(HttpResponse::NotFound()
            .json(serde_json::json!({"error": format!("Node {} not found", node_id)})));
    }

    let response = aggregate_relations(&graph_data.edges, node_id);
    Ok(HttpResponse::Ok().json(response))
}

/// `POST /api/graph/node/{id}/expand`
///
/// Neighbours of a node along one predicate/direction, capped and heaviest-
/// weight first. Read-only. 404 if the node id is unknown. `{id}` is masked with
/// `NODE_ID_MASK` (see `get_node_relations`) to accept flagged wire ids.
pub async fn expand_node(
    state: web::Data<AppState>,
    path: web::Path<u32>,
    body: web::Json<ExpandRequest>,
    caller: OptionalAuth,
) -> impl Responder {
    let node_id = path.into_inner() & crate::utils::binary_protocol::NODE_ID_MASK;
    let req = body.into_inner();
    let limit = clamp_expand_limit(req.limit);

    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok::<HttpResponse, actix_web::Error>(unavailable);
    }
    let graph_data = match fetch_graph_snapshot(&state, &caller).await {
        Ok(g) => g,
        Err(e) => {
            error!("Failed to get graph data for expand: {}", e);
            return Ok::<HttpResponse, actix_web::Error>(
                HttpResponse::InternalServerError()
                    .json(serde_json::json!({"error": "Failed to retrieve graph data"})),
            );
        }
    };

    if !graph_data.nodes.iter().any(|n| n.id == node_id) {
        return Ok(HttpResponse::NotFound()
            .json(serde_json::json!({"error": format!("Node {} not found", node_id)})));
    }

    // Index nodes by id for neighbour resolution.
    let node_index: HashMap<u32, &Node> = graph_data.nodes.iter().map(|n| (n.id, n)).collect();

    let response = expand_neighbours(
        &graph_data.edges,
        node_id,
        &req.edge_type,
        req.direction,
        limit,
        |nid| {
            node_index.get(&nid).map(|n| {
                (
                    n.metadata_id.as_str(),
                    n.label.as_str(),
                    n.node_type.clone(),
                )
            })
        },
    );

    Ok(HttpResponse::Ok().json(response))
}

// ---------------------------------------------------------------------------
// Visual query builder — pattern match (POST /api/graph/query/pattern)
// ---------------------------------------------------------------------------
//
// The XR "visual query builder" marks nodes/edges of the *visible* graph as
// query variables in-place; the marked pattern IS a query. This endpoint
// enumerates the bindings of such a pattern over the live in-memory typed graph
// — the same `Arc<GraphData>` snapshot the `/relations` and `/expand` reads use
// (`fetch_graph_snapshot`), so a binding count matches exactly what the user
// sees on screen. We deliberately DO NOT translate to SPARQL/oxigraph: that
// store holds only the OWL ontology, not the graph node/edge instances, so its
// counts would not equal the visible graph.
//
// A pattern is a list of directed triples `{src, edgeType, tgt}`. Each of `src`
// and `tgt` is either a concrete node id (JSON number, masked with
// `NODE_ID_MASK` to accept flagged XR wire ids) or a variable (JSON string, by
// convention `?vN`). `edgeType` is either a concrete predicate (matched via
// `edge_group_key`, so `"linked"`/empty matches untyped edges) or a wildcard
// (`"*"` / `"any"`) matching any predicate. Named edge variables are NOT
// supported in v1 — an edge is fixed or wildcard.
//
// A binding is an assignment of node variables to ids; because there are no
// edge variables, two parallel edges between the same endpoints collapse to one
// binding (deduped by the variable tuple). Concrete-only patterns yield exactly
// one binding (satisfiable) or zero.

const QUERY_DEFAULT_LIMIT: u32 = 24;
const QUERY_MAX_LIMIT: u32 = 500;
/// Max distinct bindings enumerated before the scan is cut short (`truncated`).
const QUERY_SCAN_CAP: usize = 5000;
/// Max candidate-edge examinations before the scan is cut short (`truncated`).
/// Bounds worst-case work on wildcard-heavy patterns over 145k+ edges — the
/// same DoS posture as `/expand`'s bounded heap.
const QUERY_STEP_CAP: usize = 2_000_000;
/// Max triples in one pattern. The join recurses one frame per triple, so this
/// also bounds recursion depth (16 frames is negligible stack) — closing the
/// "unbounded triples → stack overflow" hole. Far above any real pattern.
const MAX_PATTERN_TRIPLES: usize = 16;
/// Max distinct variables in one pattern (node + would-be edge vars).
const MAX_PATTERN_VARS: usize = 8;

/// One term of a pattern triple endpoint: a concrete id (number) or a variable
/// (string). Untagged so the wire is `123` or `"?v1"` with no discriminator.
#[derive(Debug, Deserialize, Clone)]
#[serde(untagged)]
pub enum PatternTerm {
    Id(u32),
    Var(String),
}

/// One directed pattern triple `src -[edgeType]-> tgt`.
#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PatternTriple {
    pub src: PatternTerm,
    pub edge_type: String,
    pub tgt: PatternTerm,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternQueryRequest {
    pub triples: Vec<PatternTriple>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub count_only: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PatternQueryResponse {
    /// Node variable names in first-seen order (parallel to each binding's keys).
    pub vars: Vec<String>,
    /// Total distinct bindings found (capped at `QUERY_SCAN_CAP`).
    pub binding_count: u32,
    /// True when enumeration hit a scan/step cap and `binding_count` is a floor,
    /// not the exact total.
    pub truncated: bool,
    /// Materialised bindings (var name → node id), at most `limit`. Empty when
    /// `countOnly`. When `bindings.len() < binding_count` the caller is seeing
    /// the first page.
    pub bindings: Vec<std::collections::BTreeMap<String, u32>>,
}

/// Clamp an optional caller limit to `[1, QUERY_MAX_LIMIT]`, defaulting to
/// `QUERY_DEFAULT_LIMIT` when absent or 0.
fn clamp_query_limit(limit: Option<u32>) -> u32 {
    match limit {
        None | Some(0) => QUERY_DEFAULT_LIMIT,
        Some(n) => n.min(QUERY_MAX_LIMIT),
    }
}

/// True when an `edgeType` string denotes a wildcard predicate (`"*"`/`"any"`).
fn is_wildcard_predicate(edge_type: &str) -> bool {
    let t = edge_type.trim();
    t == "*" || t.eq_ignore_ascii_case("any")
}

/// A pattern term resolved against the collected variable list: either a fixed
/// (already masked) id, or an index into the `vars` vec.
#[derive(Clone, Copy)]
enum ResolvedTerm {
    Id(u32),
    Var(usize),
}

/// A resolved triple: endpoints as [`ResolvedTerm`]s, predicate as `Some(key)`
/// (matched via `edge_group_key`) or `None` for wildcard.
struct ResolvedTriple {
    src: ResolvedTerm,
    tgt: ResolvedTerm,
    pred: Option<String>,
}

/// Resolve one wire term, interning variables into `vars` in first-seen order.
fn resolve_term(
    term: &PatternTerm,
    mask: u32,
    vars: &mut Vec<String>,
    var_index: &mut HashMap<String, usize>,
) -> Result<ResolvedTerm, String> {
    match term {
        PatternTerm::Id(id) => Ok(ResolvedTerm::Id(id & mask)),
        PatternTerm::Var(name) => {
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err("variable name must be non-empty".to_string());
            }
            let idx = *var_index.entry(name.clone()).or_insert_with(|| {
                vars.push(name.clone());
                vars.len() - 1
            });
            Ok(ResolvedTerm::Var(idx))
        }
    }
}

/// If a term is already pinned to a concrete id (a literal id, or a variable
/// already bound in `binding`), return it — used to pick the most selective
/// candidate index for the next triple.
fn known_id(term: &ResolvedTerm, binding: &[Option<u32>]) -> Option<u32> {
    match term {
        ResolvedTerm::Id(id) => Some(*id),
        ResolvedTerm::Var(vi) => binding[*vi],
    }
}

/// Mutable state carried through the backtracking join.
struct Joiner<'a> {
    edges: &'a [visionclaw_domain::models::edge::Edge],
    by_source: &'a HashMap<u32, Vec<usize>>,
    by_target: &'a HashMap<u32, Vec<usize>>,
    by_pred: &'a HashMap<&'a str, Vec<usize>>,
    all_indices: &'a [usize],
    triples: &'a [ResolvedTriple],
    seen: std::collections::HashSet<Vec<u32>>,
    order: Vec<Vec<u32>>,
    steps: usize,
    hit_cap: bool,
}

impl<'a> Joiner<'a> {
    /// Recurse over triple `ti`, extending `binding`. On a complete, previously
    /// unseen assignment, record the variable tuple. Sets `hit_cap` (and stops)
    /// when a scan/step cap is reached.
    fn rec(&mut self, ti: usize, binding: &mut Vec<Option<u32>>) {
        if self.hit_cap {
            return;
        }
        if ti == self.triples.len() {
            let tuple: Vec<u32> = binding.iter().map(|x| x.expect("all vars bound")).collect();
            if self.seen.insert(tuple.clone()) {
                self.order.push(tuple);
                if self.order.len() >= QUERY_SCAN_CAP {
                    self.hit_cap = true;
                }
            }
            return;
        }
        let t = &self.triples[ti];
        // Pick the most selective candidate set: pin on a known source, else a
        // known target, else the predicate bucket, else (wildcard, both free)
        // the whole edge list.
        let cand: &[usize] = if let Some(id) = known_id(&t.src, binding) {
            self.by_source.get(&id).map(|v| v.as_slice()).unwrap_or(&[])
        } else if let Some(id) = known_id(&t.tgt, binding) {
            self.by_target.get(&id).map(|v| v.as_slice()).unwrap_or(&[])
        } else if let Some(p) = &t.pred {
            self.by_pred
                .get(p.as_str())
                .map(|v| v.as_slice())
                .unwrap_or(&[])
        } else {
            self.all_indices
        };

        for &ei in cand {
            self.steps += 1;
            if self.steps > QUERY_STEP_CAP {
                self.hit_cap = true;
                return;
            }
            let e = &self.edges[ei];
            if let Some(p) = &t.pred {
                if edge_group_key(e) != p.as_str() {
                    continue;
                }
            }
            // Bind/check source.
            let mut bound_src: Option<usize> = None;
            match &t.src {
                ResolvedTerm::Id(id) => {
                    if e.source != *id {
                        continue;
                    }
                }
                ResolvedTerm::Var(vi) => match binding[*vi] {
                    Some(b) => {
                        if e.source != b {
                            continue;
                        }
                    }
                    None => {
                        binding[*vi] = Some(e.source);
                        bound_src = Some(*vi);
                    }
                },
            }
            // Bind/check target (may reference the same var just bound above).
            let mut bound_tgt: Option<usize> = None;
            let mut ok = true;
            match &t.tgt {
                ResolvedTerm::Id(id) => {
                    if e.target != *id {
                        ok = false;
                    }
                }
                ResolvedTerm::Var(vi) => match binding[*vi] {
                    Some(b) => {
                        if e.target != b {
                            ok = false;
                        }
                    }
                    None => {
                        binding[*vi] = Some(e.target);
                        bound_tgt = Some(*vi);
                    }
                },
            }
            if ok {
                self.rec(ti + 1, binding);
            }
            if let Some(vi) = bound_tgt {
                binding[vi] = None;
            }
            if let Some(vi) = bound_src {
                binding[vi] = None;
            }
            if self.hit_cap {
                return;
            }
        }
    }
}

/// Pure pattern-match core: enumerate distinct variable bindings of `triples`
/// over `edges`. `limit` caps the materialised `bindings` (ignored when
/// `count_only`); `binding_count`/`truncated` are identical regardless of
/// `count_only` (same enumeration), giving countOnly/full parity. Off-actor and
/// unit-tested directly.
fn match_pattern(
    edges: &[visionclaw_domain::models::edge::Edge],
    triples: &[PatternTriple],
    limit: u32,
    count_only: bool,
) -> Result<PatternQueryResponse, String> {
    if triples.is_empty() {
        return Err("pattern must contain at least one triple".to_string());
    }
    // Hard shape caps (rejected as 400 by the handler). The join recurses one
    // frame per triple, so bounding the triple count bounds recursion depth —
    // `MAX_PATTERN_TRIPLES` frames is trivial stack, closing the "unbounded
    // triples → stack overflow before the step cap" hole. A real visual-builder
    // pattern is a handful of triples over a handful of variables; these caps sit
    // far above any legitimate use.
    if triples.len() > MAX_PATTERN_TRIPLES {
        return Err(format!(
            "pattern has {} triples; the maximum is {}",
            triples.len(),
            MAX_PATTERN_TRIPLES
        ));
    }

    let mask = crate::utils::binary_protocol::NODE_ID_MASK;
    let mut vars: Vec<String> = Vec::new();
    let mut var_index: HashMap<String, usize> = HashMap::new();
    let mut resolved: Vec<ResolvedTriple> = Vec::with_capacity(triples.len());
    for t in triples {
        let src = resolve_term(&t.src, mask, &mut vars, &mut var_index)?;
        let tgt = resolve_term(&t.tgt, mask, &mut vars, &mut var_index)?;
        if vars.len() > MAX_PATTERN_VARS {
            return Err(format!(
                "pattern has more than {} variables",
                MAX_PATTERN_VARS
            ));
        }
        let pred = if is_wildcard_predicate(&t.edge_type) {
            None
        } else if t.edge_type.trim().is_empty() {
            // Empty predicate matches untyped edges (edge_group_key -> "linked").
            Some(UNTYPED_EDGE_GROUP.to_string())
        } else {
            Some(t.edge_type.trim().to_string())
        };
        resolved.push(ResolvedTriple { src, tgt, pred });
    }

    // Static selectivity ordering: most-constrained triples first so the join
    // prunes early. (Correctness is order-independent; this is a perf heuristic.)
    resolved.sort_by(|a, b| {
        fn score(t: &ResolvedTriple) -> u8 {
            let s = matches!(t.src, ResolvedTerm::Id(_)) as u8;
            let g = matches!(t.tgt, ResolvedTerm::Id(_)) as u8;
            let p = t.pred.is_some() as u8;
            s + g + p
        }
        score(b).cmp(&score(a))
    });

    // Indices over the edge slice (built once).
    let mut by_source: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut by_target: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut by_pred: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        by_source.entry(e.source).or_default().push(i);
        by_target.entry(e.target).or_default().push(i);
        by_pred.entry(edge_group_key(e)).or_default().push(i);
    }
    let all_indices: Vec<usize> = (0..edges.len()).collect();

    let mut joiner = Joiner {
        edges,
        by_source: &by_source,
        by_target: &by_target,
        by_pred: &by_pred,
        all_indices: &all_indices,
        triples: &resolved,
        seen: std::collections::HashSet::new(),
        order: Vec::new(),
        steps: 0,
        hit_cap: false,
    };
    let mut binding: Vec<Option<u32>> = vec![None; vars.len()];
    joiner.rec(0, &mut binding);

    let binding_count = joiner.order.len() as u32;
    let truncated = joiner.hit_cap;
    let bindings = if count_only {
        Vec::new()
    } else {
        joiner
            .order
            .iter()
            .take(limit as usize)
            .map(|tuple| {
                let mut m = std::collections::BTreeMap::new();
                for (vi, name) in vars.iter().enumerate() {
                    m.insert(name.clone(), tuple[vi]);
                }
                m
            })
            .collect()
    };

    Ok(PatternQueryResponse {
        vars,
        binding_count,
        truncated,
        bindings,
    })
}

/// `POST /api/graph/query/pattern`
///
/// Enumerate bindings of a triple pattern over the live in-memory typed graph.
/// Read-only. `countOnly:true` returns the count/truncated flags without
/// materialising bindings (the HUD live-count-preview path). 400 on an empty
/// pattern or an empty variable name.
pub async fn query_pattern(
    state: web::Data<AppState>,
    body: web::Json<PatternQueryRequest>,
    caller: OptionalAuth,
) -> impl Responder {
    let req = body.into_inner();
    let limit = clamp_query_limit(req.limit);

    if let Some(unavailable) = graph_unavailable(&state).await {
        return Ok::<HttpResponse, actix_web::Error>(unavailable);
    }
    let graph_data = match fetch_graph_snapshot(&state, &caller).await {
        Ok(g) => g,
        Err(e) => {
            error!("Failed to get graph data for pattern query: {}", e);
            return Ok::<HttpResponse, actix_web::Error>(
                HttpResponse::InternalServerError()
                    .json(serde_json::json!({"error": "Failed to retrieve graph data"})),
            );
        }
    };

    match match_pattern(&graph_data.edges, &req.triples, limit, req.count_only) {
        Ok(response) => Ok(HttpResponse::Ok().json(response)),
        Err(msg) => Ok(HttpResponse::BadRequest().json(serde_json::json!({"error": msg}))),
    }
}

// Configure routes using snake_case
/// SECURITY: Graph mutation operations require authentication
pub fn config(cfg: &mut web::ServiceConfig) {
    use crate::middleware::unsigned_write_audit::{Surface, UnsignedWriteAudit};
    use crate::middleware::{RateLimit, RequireAuth};

    // actix-web claims a route prefix for the FIRST registered `web::scope("/graph")`
    // and routes defined in later same-prefix scopes return 404. Mixed-auth on one
    // prefix must therefore live in a SINGLE scope with per-resource `.wrap()`.
    cfg.service(
        web::scope("/graph")
            .wrap(RateLimit::per_minute(600)) // Rate limit: 600 requests/min (10/sec) for public reads
            // Read operations - public with rate limiting
            .route("/settlement", web::get().to(get_physics_state_summary))
            .route("/data", web::get().to(get_graph_data))
            .route("/data/paginated", web::get().to(get_paginated_graph_data))
            .route("/positions", web::get().to(get_graph_positions))
            // Fold-level ladder (Wave 3): read-only fold plan for a density
            // level. Public read, same posture as the other `/graph` reads;
            // computes a plan and mutates nothing.
            .route("/fold", web::get().to(fold::get_fold_plan))
            .route(
                "/auto-balance-notifications",
                web::get().to(get_auto_balance_notifications),
            )
            // Graph2VR predicate-count-first expansion — read-only browsing of
            // one node's relations, then neighbours along a chosen predicate.
            // Same auth posture as the other reads (public); the `/expand` POST
            // mutates nothing. Each scans every edge, so they carry a TIGHTER
            // per-resource limit (120/min) than the 600/min scope default —
            // wrapped on the resource, stacking under the scope limiter so the
            // stricter ceiling gates these two routes.
            .service(
                web::resource("/node/{id}/relations")
                    .wrap(RateLimit::per_minute(120))
                    .route(web::get().to(get_node_relations)),
            )
            .service(
                web::resource("/node/{id}/expand")
                    .wrap(RateLimit::per_minute(120))
                    .route(web::post().to(expand_node)),
            )
            // Visual query builder pattern match — read-only, scans every edge
            // (bounded), so it shares the tighter 120/min per-resource ceiling of
            // the other Graph2VR reads rather than the 600/min scope default.
            .service(
                web::resource("/query/pattern")
                    .wrap(RateLimit::per_minute(120))
                    .route(web::post().to(query_pattern)),
            )
            // S2: `/update` syncs the configured corpus into the store and reloads
            // the graph for everyone. That is an expensive
            // privileged operation, not a routine per-node edit, so it is escalated
            // to power_user (Admin). A regular NIP-98 user (Authenticated) can no
            // longer trigger a global rebuild.
            .service(
                web::resource("/update")
                    .wrap(UnsignedWriteAudit::new(Surface::CorpusReload))
                    .wrap(RequireAuth::power_user()) // Bulk reload requires power-user
                    .route(web::post().to(update_graph)),
            )
            // `/refresh` only reads the current graph state (GetGraphData) and returns
            // it; it mutates nothing, so any authenticated user may call it.
            .service(
                web::resource("/refresh")
                    .wrap(RequireAuth::authenticated()) // Read-back, any authed user
                    .route(web::post().to(refresh_graph)),
            ),
    );
}

#[cfg(test)]
mod population_filter_tests {
    use super::PopulationFilter;
    use std::collections::HashMap;

    fn md(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn absent_or_unknown_graph_type_yields_no_filter() {
        assert!(PopulationFilter::parse(None).is_none());
        assert!(PopulationFilter::parse(Some("bogus")).is_none());
    }

    #[test]
    fn knowledge_matches_pages_and_untyped() {
        let p = PopulationFilter::parse(Some("knowledge")).unwrap();
        assert!(p.matches(Some("page"), &md(&[])));
        assert!(p.matches(Some("linked_page"), &md(&[])));
        assert!(p.matches(None, &md(&[])));
        assert!(!p.matches(Some("owl_class"), &md(&[])));
        assert!(!p.matches(Some("agent"), &md(&[])));
    }

    #[test]
    fn ontology_matches_owl_and_class_iri_metadata() {
        let p = PopulationFilter::parse(Some("ontology")).unwrap();
        assert!(p.matches(Some("owl_class"), &md(&[])));
        assert!(p.matches(Some("ontology_node"), &md(&[])));
        assert!(p.matches(Some("page"), &md(&[("owl_class_iri", "urn:x")])));
        assert!(!p.matches(Some("page"), &md(&[])));
    }

    #[test]
    fn agent_matches_agent_bot_and_agenttype_metadata() {
        let p = PopulationFilter::parse(Some("agent")).unwrap();
        assert!(p.matches(Some("agent"), &md(&[])));
        assert!(p.matches(Some("bot"), &md(&[])));
        assert!(p.matches(Some("page"), &md(&[("agentType", "coder")])));
        assert!(!p.matches(Some("page"), &md(&[])));
    }
}

#[cfg(test)]
mod pattern_query_tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;

    // Directed fixture:
    //   1 -[authored]->   2
    //   1 -[authored]->   3
    //   2 -[references]-> 4
    //   3 -[references]-> 4
    //   4 -[references]-> 1        (closes a cycle 1->2->4->1 and 1->3->4->1)
    //   5 -[linked]---->  6        (untyped)
    fn fx() -> Vec<Edge> {
        vec![
            Edge::new(1, 2, 1.0).with_edge_type("authored".to_string()),
            Edge::new(1, 3, 1.0).with_edge_type("authored".to_string()),
            Edge::new(2, 4, 1.0).with_edge_type("references".to_string()),
            Edge::new(3, 4, 1.0).with_edge_type("references".to_string()),
            Edge::new(4, 1, 1.0).with_edge_type("references".to_string()),
            Edge::new(5, 6, 1.0), // untyped -> "linked"
        ]
    }

    fn var(name: &str) -> PatternTerm {
        PatternTerm::Var(name.to_string())
    }
    fn id(n: u32) -> PatternTerm {
        PatternTerm::Id(n)
    }
    fn triple(s: PatternTerm, e: &str, t: PatternTerm) -> PatternTriple {
        PatternTriple {
            src: s,
            edge_type: e.to_string(),
            tgt: t,
        }
    }

    #[test]
    fn single_triple_binds_all_matching_edges() {
        // ?a -[authored]-> ?b  => (1,2) and (1,3).
        let pat = vec![triple(var("?a"), "authored", var("?b"))];
        let r = match_pattern(&fx(), &pat, 24, false).unwrap();
        assert_eq!(r.vars, vec!["?a", "?b"]);
        assert_eq!(r.binding_count, 2);
        assert!(!r.truncated);
        let pairs: std::collections::HashSet<(u32, u32)> =
            r.bindings.iter().map(|m| (m["?a"], m["?b"])).collect();
        assert_eq!(pairs, [(1, 2), (1, 3)].into_iter().collect());
    }

    #[test]
    fn chain_join_threads_a_shared_variable() {
        // 1 -[authored]-> ?b -[references]-> ?c
        //   ?b in {2,3}; both reference 4 => (?b=2,?c=4),(?b=3,?c=4).
        let pat = vec![
            triple(id(1), "authored", var("?b")),
            triple(var("?b"), "references", var("?c")),
        ];
        let r = match_pattern(&fx(), &pat, 24, false).unwrap();
        assert_eq!(r.binding_count, 2);
        for m in &r.bindings {
            assert_eq!(m["?c"], 4);
            assert!(m["?b"] == 2 || m["?b"] == 3);
        }
    }

    #[test]
    fn cycle_pattern_closes_back_to_anchor() {
        // ?a -[authored]-> ?b -[references]-> ?c -[references]-> ?a
        // Paths: 1->2->4->1 and 1->3->4->1  => 2 bindings, ?a bound to 1.
        let pat = vec![
            triple(var("?a"), "authored", var("?b")),
            triple(var("?b"), "references", var("?c")),
            triple(var("?c"), "references", var("?a")),
        ];
        let r = match_pattern(&fx(), &pat, 24, false).unwrap();
        assert_eq!(r.binding_count, 2);
        for m in &r.bindings {
            assert_eq!(m["?a"], 1);
            assert_eq!(m["?c"], 4);
        }
    }

    #[test]
    fn wildcard_edge_matches_any_predicate() {
        // ?a -[*]-> ?b matches every edge; each edge is a distinct (a,b) pair
        // here (no parallel edges) => 6 bindings.
        let pat = vec![triple(var("?a"), "*", var("?b"))];
        let r = match_pattern(&fx(), &pat, 24, false).unwrap();
        assert_eq!(r.binding_count, 6);
        // "any" is an equivalent wildcard spelling.
        let r2 = match_pattern(&fx(), &[triple(var("?a"), "any", var("?b"))], 24, false).unwrap();
        assert_eq!(r2.binding_count, 6);
    }

    #[test]
    fn parallel_edges_collapse_to_one_binding() {
        // Two predicates between the same pair; no edge variable => one binding.
        let edges = vec![
            Edge::new(1, 2, 1.0).with_edge_type("authored".to_string()),
            Edge::new(1, 2, 1.0).with_edge_type("references".to_string()),
        ];
        let pat = vec![triple(var("?a"), "*", var("?b"))];
        let r = match_pattern(&edges, &pat, 24, false).unwrap();
        assert_eq!(r.binding_count, 1, "binding deduped by variable tuple");
    }

    #[test]
    fn count_only_parity_with_full() {
        let pat = vec![triple(var("?a"), "authored", var("?b"))];
        let full = match_pattern(&fx(), &pat, 24, false).unwrap();
        let counted = match_pattern(&fx(), &pat, 24, true).unwrap();
        assert_eq!(counted.binding_count, full.binding_count);
        assert_eq!(counted.truncated, full.truncated);
        assert_eq!(counted.vars, full.vars);
        assert!(counted.bindings.is_empty(), "countOnly omits bindings");
    }

    #[test]
    fn limit_caps_returned_bindings_but_not_count() {
        // 6 wildcard bindings, limit 2 => count 6, only 2 materialised, not
        // truncated (the scan completed; the cap is presentation paging).
        let pat = vec![triple(var("?a"), "*", var("?b"))];
        let r = match_pattern(&fx(), &pat, 2, false).unwrap();
        assert_eq!(r.binding_count, 6);
        assert_eq!(r.bindings.len(), 2);
        assert!(!r.truncated);
    }

    #[test]
    fn clamp_query_limit_defaults_and_ceilings() {
        assert_eq!(clamp_query_limit(None), QUERY_DEFAULT_LIMIT);
        assert_eq!(clamp_query_limit(Some(0)), QUERY_DEFAULT_LIMIT);
        assert_eq!(clamp_query_limit(Some(5)), 5);
        assert_eq!(clamp_query_limit(Some(99999)), QUERY_MAX_LIMIT);
    }

    #[test]
    fn scan_cap_sets_truncated() {
        // A star of authored edges 0 -> 1..=N with N > QUERY_SCAN_CAP produces
        // more distinct bindings than the cap, so enumeration is cut short.
        let n = (QUERY_SCAN_CAP + 500) as u32;
        let mut edges = Vec::with_capacity(n as usize);
        for t in 1..=n {
            edges.push(Edge::new(0, t, 1.0).with_edge_type("authored".to_string()));
        }
        let pat = vec![triple(var("?a"), "authored", var("?b"))];
        let r = match_pattern(&edges, &pat, 24, false).unwrap();
        assert!(r.truncated, "scan cap must set truncated");
        assert_eq!(r.binding_count as usize, QUERY_SCAN_CAP);
    }

    #[test]
    fn empty_pattern_is_rejected() {
        let r = match_pattern(&fx(), &[], 24, false);
        assert!(r.is_err());
    }

    #[test]
    fn too_many_triples_is_rejected() {
        // A concrete chain longer than MAX_PATTERN_TRIPLES must be refused BEFORE
        // any recursion (the stack-overflow guard), even with a tiny graph.
        let pat: Vec<PatternTriple> = (0..(MAX_PATTERN_TRIPLES as u32 + 1))
            .map(|i| triple(id(i), "authored", id(i + 1)))
            .collect();
        let r = match_pattern(&fx(), &pat, 24, false);
        assert!(r.is_err(), "over-long pattern rejected");
        assert!(r.unwrap_err().contains("triples"));
    }

    #[test]
    fn max_triples_boundary_is_accepted() {
        // Exactly MAX_PATTERN_TRIPLES is allowed (boundary, not off-by-one). Uses
        // 2 vars so the var cap isn't the thing under test.
        let pat: Vec<PatternTriple> = (0..MAX_PATTERN_TRIPLES)
            .map(|_| triple(var("?a"), "authored", var("?b")))
            .collect();
        assert!(match_pattern(&fx(), &pat, 24, false).is_ok());
    }

    #[test]
    fn too_many_variables_is_rejected() {
        // MAX_PATTERN_VARS+1 distinct variables across single-edge triples.
        let mut pat: Vec<PatternTriple> = Vec::new();
        for i in 0..=(MAX_PATTERN_VARS as u32) {
            pat.push(triple(
                var(&format!("?a{i}")),
                "authored",
                var(&format!("?b{i}")),
            ));
        }
        let r = match_pattern(&fx(), &pat, 24, false);
        assert!(r.is_err(), "over-many variables rejected");
        assert!(r.unwrap_err().contains("variable"));
    }

    #[test]
    fn empty_variable_name_is_rejected() {
        let pat = vec![triple(var("  "), "authored", var("?b"))];
        assert!(match_pattern(&fx(), &pat, 24, false).is_err());
    }

    #[test]
    fn concrete_only_pattern_is_boolean() {
        // A fully-concrete satisfiable triple => exactly one (empty) binding.
        let sat = vec![triple(id(1), "authored", id(2))];
        let r = match_pattern(&fx(), &sat, 24, false).unwrap();
        assert_eq!(r.binding_count, 1);
        assert!(r.vars.is_empty());
        assert_eq!(r.bindings.len(), 1);
        assert!(r.bindings[0].is_empty());
        // Unsatisfiable => zero bindings.
        let unsat = vec![triple(id(1), "authored", id(4))];
        let r2 = match_pattern(&fx(), &unsat, 24, false).unwrap();
        assert_eq!(r2.binding_count, 0);
        assert!(r2.bindings.is_empty());
    }

    #[test]
    fn empty_predicate_matches_untyped_edges() {
        // Untyped edge 5 -> 6 is matched by an empty edgeType ("linked" group).
        let pat = vec![triple(var("?a"), "", var("?b"))];
        let r = match_pattern(&fx(), &pat, 24, false).unwrap();
        assert_eq!(r.binding_count, 1);
        assert_eq!(r.bindings[0]["?a"], 5);
        assert_eq!(r.bindings[0]["?b"], 6);
    }
}

#[cfg(test)]
mod relations_expand_tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;

    // Small fixture: node 1 is the hub.
    //   1 -[implements]-> 2   (w 0.9)
    //   1 -[implements]-> 3   (w 0.4)
    //   1 -[requires]--->  4  (w 0.7)
    //   1 -[<untyped>]---> 5  (w 0.2)
    //   6 -[implements]-> 1   (incoming, w 0.5)
    //   7 -[requires]---> 1   (incoming, w 0.8)
    fn fixture_edges() -> Vec<Edge> {
        vec![
            Edge::new(1, 2, 0.9).with_edge_type("implements".to_string()),
            Edge::new(1, 3, 0.4).with_edge_type("implements".to_string()),
            Edge::new(1, 4, 0.7).with_edge_type("requires".to_string()),
            Edge::new(1, 5, 0.2), // untyped -> "linked"
            Edge::new(6, 1, 0.5).with_edge_type("implements".to_string()),
            Edge::new(7, 1, 0.8).with_edge_type("requires".to_string()),
        ]
    }

    fn lookup(nid: u32) -> Option<(&'static str, &'static str, Option<String>)> {
        // Deliberately omit node 3 to exercise the "unknown neighbour skipped" path.
        match nid {
            2 => Some(("meta-2", "Node Two", Some("page".to_string()))),
            4 => Some(("meta-4", "Node Four", None)),
            5 => Some(("meta-5", "Node Five", Some("linked_page".to_string()))),
            6 => Some(("meta-6", "Node Six", Some("page".to_string()))),
            7 => Some(("meta-7", "Node Seven", None)),
            _ => None,
        }
    }

    // --- edge_group_key / prettify ---

    #[test]
    fn untyped_edges_group_under_linked() {
        assert_eq!(edge_group_key(&Edge::new(1, 2, 1.0)), UNTYPED_EDGE_GROUP);
        assert_eq!(
            edge_group_key(&Edge::new(1, 2, 1.0).with_edge_type(String::new())),
            UNTYPED_EDGE_GROUP
        );
        assert_eq!(
            edge_group_key(&Edge::new(1, 2, 1.0).with_edge_type("implements".to_string())),
            "implements"
        );
    }

    #[test]
    fn prettify_edge_label_title_cases_tokens() {
        assert_eq!(prettify_edge_label("is_subclass_of"), "Is Subclass Of");
        assert_eq!(prettify_edge_label("implements"), "Implements");
        assert_eq!(prettify_edge_label("bridges-to"), "Bridges To");
        assert_eq!(prettify_edge_label("linked"), "Linked");
    }

    // --- aggregate_relations ---

    #[test]
    fn aggregate_counts_group_by_type_and_direction() {
        let r = aggregate_relations(&fixture_edges(), 1);

        // Outgoing: implements x2 (heaviest count first), requires x1, linked x1.
        assert_eq!(r.outgoing[0].edge_type, "implements");
        assert_eq!(r.outgoing[0].count, 2);
        assert_eq!(r.outgoing[0].label, "Implements");

        let requires = r
            .outgoing
            .iter()
            .find(|c| c.edge_type == "requires")
            .unwrap();
        assert_eq!(requires.count, 1);
        let linked = r
            .outgoing
            .iter()
            .find(|c| c.edge_type == UNTYPED_EDGE_GROUP)
            .unwrap();
        assert_eq!(linked.count, 1);

        // Incoming: implements x1, requires x1.
        assert_eq!(r.incoming.len(), 2);
        assert_eq!(
            r.incoming
                .iter()
                .find(|c| c.edge_type == "implements")
                .unwrap()
                .count,
            1
        );
        assert_eq!(
            r.incoming
                .iter()
                .find(|c| c.edge_type == "requires")
                .unwrap()
                .count,
            1
        );
    }

    #[test]
    fn aggregate_orders_heaviest_count_first() {
        let r = aggregate_relations(&fixture_edges(), 1);
        // First outgoing entry is the most frequent predicate.
        for w in r.outgoing.windows(2) {
            assert!(w[0].count >= w[1].count);
        }
    }

    #[test]
    fn aggregate_self_loop_counts_both_directions() {
        let edges = vec![Edge::new(1, 1, 1.0).with_edge_type("relates_to".to_string())];
        let r = aggregate_relations(&edges, 1);
        assert_eq!(r.outgoing[0].count, 1);
        assert_eq!(r.incoming[0].count, 1);
    }

    #[test]
    fn aggregate_unknown_node_yields_empty() {
        let r = aggregate_relations(&fixture_edges(), 999);
        assert!(r.outgoing.is_empty());
        assert!(r.incoming.is_empty());
    }

    // --- clamp_expand_limit ---

    #[test]
    fn clamp_defaults_and_caps() {
        assert_eq!(clamp_expand_limit(None), EXPAND_DEFAULT_LIMIT);
        assert_eq!(clamp_expand_limit(Some(0)), EXPAND_DEFAULT_LIMIT);
        assert_eq!(clamp_expand_limit(Some(10)), 10);
        assert_eq!(clamp_expand_limit(Some(1000)), EXPAND_MAX_LIMIT);
        assert_eq!(clamp_expand_limit(Some(EXPAND_MAX_LIMIT)), EXPAND_MAX_LIMIT);
    }

    // --- expand_neighbours ---

    #[test]
    fn expand_outgoing_filters_by_type_and_orders_by_weight() {
        // implements outgoing: edges to 2 (0.9) and 3 (0.4). Node 3 is unknown
        // so it is skipped from `nodes`, but node 2 comes first (heaviest).
        let resp = expand_neighbours(
            &fixture_edges(),
            1,
            "implements",
            ExpandDirection::Outgoing,
            25,
            lookup,
        );
        assert_eq!(resp.nodes.len(), 1);
        assert_eq!(resp.nodes[0].id, 2);
        assert_eq!(resp.nodes[0].metadata_id, "meta-2");
        assert_eq!(resp.nodes[0].node_type.as_deref(), Some("page"));
        // Only the resolvable edge (to node 2) is emitted.
        assert_eq!(resp.edges.len(), 1);
        assert_eq!(resp.edges[0].source, 1);
        assert_eq!(resp.edges[0].target, 2);
        assert_eq!(resp.edges[0].edge_type, "implements");
        assert!((resp.edges[0].weight - 0.9).abs() < f32::EPSILON);
    }

    #[test]
    fn expand_incoming_reads_source_side() {
        // requires incoming: edge 7 -> 1 (w 0.8).
        let resp = expand_neighbours(
            &fixture_edges(),
            1,
            "requires",
            ExpandDirection::Incoming,
            25,
            lookup,
        );
        assert_eq!(resp.nodes.len(), 1);
        assert_eq!(resp.nodes[0].id, 7);
        assert_eq!(resp.edges[0].source, 7);
        assert_eq!(resp.edges[0].target, 1);
    }

    #[test]
    fn expand_direction_isolates_matches() {
        // implements incoming: only edge 6 -> 1.
        let resp = expand_neighbours(
            &fixture_edges(),
            1,
            "implements",
            ExpandDirection::Incoming,
            25,
            lookup,
        );
        assert_eq!(resp.nodes.len(), 1);
        assert_eq!(resp.nodes[0].id, 6);
    }

    #[test]
    fn expand_untyped_edges_addressable_as_linked() {
        let resp = expand_neighbours(
            &fixture_edges(),
            1,
            UNTYPED_EDGE_GROUP,
            ExpandDirection::Outgoing,
            25,
            lookup,
        );
        assert_eq!(resp.nodes.len(), 1);
        assert_eq!(resp.nodes[0].id, 5);
        assert_eq!(resp.edges[0].edge_type, UNTYPED_EDGE_GROUP);
    }

    #[test]
    fn expand_respects_limit_heaviest_first() {
        // Three implements-outgoing edges from node 1 with distinct weights;
        // limit 2 must keep the two heaviest (targets 20 then 10), all resolvable.
        let edges = vec![
            Edge::new(1, 10, 0.3).with_edge_type("implements".to_string()),
            Edge::new(1, 20, 0.9).with_edge_type("implements".to_string()),
            Edge::new(1, 30, 0.6).with_edge_type("implements".to_string()),
        ];
        let resp = expand_neighbours(
            &edges,
            1,
            "implements",
            ExpandDirection::Outgoing,
            2,
            |nid| match nid {
                10 => Some(("m10", "Ten", None)),
                20 => Some(("m20", "Twenty", None)),
                30 => Some(("m30", "Thirty", None)),
                _ => None,
            },
        );
        assert_eq!(resp.edges.len(), 2);
        assert_eq!(resp.edges[0].target, 20); // 0.9
        assert_eq!(resp.edges[1].target, 30); // 0.6
    }

    #[test]
    fn expand_no_matching_type_is_empty() {
        let resp = expand_neighbours(
            &fixture_edges(),
            1,
            "nonexistent",
            ExpandDirection::Outgoing,
            25,
            lookup,
        );
        assert!(resp.nodes.is_empty());
        assert!(resp.edges.is_empty());
    }

    // --- flagged wire-id masking (bits 26-31 carry type flags) ---

    #[test]
    fn node_id_mask_strips_wire_flags() {
        use crate::utils::binary_protocol::NODE_ID_MASK;
        // AGENT_NODE_FLAG 0x80000000, KNOWLEDGE 0x40000000, ontology bits 26-28.
        let bare: u32 = 42;
        for flag in [0x8000_0000u32, 0x4000_0000, 0x1C00_0000, 0x0400_0000] {
            let flagged = bare | flag;
            assert_eq!(flagged & NODE_ID_MASK, bare, "flag {:#x}", flag);
        }
        // A bare id round-trips unchanged.
        assert_eq!(bare & NODE_ID_MASK, bare);
    }

    // --- camelCase wire contract: relation output must feed expansion input ---

    #[test]
    fn relation_count_serialises_camel_case() {
        let rc = RelationCount {
            edge_type: "is_subclass_of".to_string(),
            label: "Is Subclass Of".to_string(),
            count: 3,
        };
        let json = serde_json::to_string(&rc).unwrap();
        assert!(json.contains("\"edgeType\""), "got {}", json);
        assert!(!json.contains("edge_type"));
    }

    #[test]
    fn expand_request_deserialises_camel_case() {
        // The exact shape a client builds from a RelationCount entry.
        let body = r#"{"edgeType":"implements","direction":"outgoing","limit":10}"#;
        let req: ExpandRequest = serde_json::from_str(body).unwrap();
        assert_eq!(req.edge_type, "implements");
        assert_eq!(req.direction, ExpandDirection::Outgoing);
        assert_eq!(req.limit, Some(10));
    }

    #[test]
    fn expand_node_and_edge_serialise_camel_case() {
        let n = ExpandNode {
            id: 7,
            metadata_id: "meta-7".to_string(),
            label: "Seven".to_string(),
            node_type: Some("page".to_string()),
        };
        let nj = serde_json::to_string(&n).unwrap();
        assert!(nj.contains("\"metadataId\""));
        assert!(nj.contains("\"nodeType\""));

        let e = ExpandEdge {
            source: 1,
            target: 7,
            edge_type: "implements".to_string(),
            weight: 0.5,
        };
        let ej = serde_json::to_string(&e).unwrap();
        assert!(ej.contains("\"edgeType\""));
        assert!(!ej.contains("edge_type"));
    }
}

#[cfg(test)]
mod physics_state_summary_tests {
    use super::*;

    #[test]
    fn live_telemetry_is_reported_as_measured() {
        let snap = SettlementSnapshot {
            is_settled: false,
            stable_frame_count: 3,
            kinetic_energy: 0.207,
            physics_running: true,
            iterations: 0,
            engine_missing: false,
            engine_failed: false,
        };
        let s = physics_state_summary(Some(&snap));
        assert!(s.telemetry_live && s.physics_running);
        assert!(!s.settlement_state.is_settled);
        assert_eq!(s.settlement_state.stable_frame_count, 3);
        assert!((s.settlement_state.kinetic_energy - 0.207).abs() < 1e-6);
    }

    #[test]
    fn without_telemetry_the_numbers_are_flagged_as_fallbacks() {
        let none = physics_state_summary(None);
        assert!(
            !none.telemetry_live,
            "no GPU answer must not look like a measurement"
        );
        assert!(
            !none.physics_running,
            "without the GPU actor nothing can claim to be running"
        );
        let paused_snap = SettlementSnapshot {
            is_settled: true,
            stable_frame_count: 90,
            kinetic_energy: 0.0,
            physics_running: false,
            iterations: 0,
            engine_missing: false,
            engine_failed: false,
        };
        let paused = physics_state_summary(Some(&paused_snap));
        assert!(
            paused.telemetry_live && !paused.physics_running && paused.settlement_state.is_settled
        );
        assert!(!paused.engine_missing && !paused.engine_failed);
        let broken = SettlementSnapshot {
            engine_failed: true,
            ..paused_snap.clone()
        };
        assert!(physics_state_summary(Some(&broken)).engine_failed);
        let no_card = SettlementSnapshot {
            engine_missing: true,
            ..paused_snap
        };
        assert!(physics_state_summary(Some(&no_card)).engine_missing);
    }

    #[test]
    fn wire_names_are_camel_case() {
        let j = serde_json::to_value(physics_state_summary(None)).unwrap();
        assert!(
            j.get("settlementState").is_some()
                && j.get("telemetryLive").is_some()
                && j.get("physicsRunning").is_some()
                && j["engineMissing"] == false
                && j["engineFailed"] == false,
            "{j}"
        );
        assert!(j["settlementState"].get("kineticEnergy").is_some());
    }
}

/// ADR-2184 D1 precondition: the REST graph read and the `/wss` `initialGraphLoad` must expose the
/// same nodes to the same caller. One fixture, three callers, compared end to end.
#[cfg(test)]
mod visibility_parity_tests {
    use super::{graph_data_projection, GraphQuery};
    use crate::handlers::socket_flow_handler::types::initial_graph_load_projection;
    use std::collections::BTreeSet;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::graph::GraphData;
    use visionclaw_domain::models::metadata::Metadata;
    use visionclaw_domain::models::node::Node;

    const OWNER_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn node(id: u32, metadata_id: &str) -> Node {
        Node::new_with_id(metadata_id.to_string(), Some(id))
    }

    /// Node 1 public, node 2 private and owned by A, node 3 private with no known owner.
    /// Edges: 1-2 (touches A's private node), 1-3 (touches the unowned node), 2-3.
    fn fixture() -> GraphData {
        let mut public = node(1, "public.md");
        public
            .metadata
            .insert("public".to_string(), "true".to_string());
        let mut private_a = node(2, "private-a.md");
        private_a
            .metadata
            .insert("owner_pubkey".to_string(), OWNER_A.to_string());
        let unowned = node(3, "unowned.md");

        let mut graph = GraphData::new();
        for n in [public, private_a, unowned] {
            graph.metadata.insert(
                n.metadata_id.clone(),
                Metadata {
                    file_name: n.metadata_id.clone(),
                    ..Metadata::default()
                },
            );
            graph.nodes.push(n);
        }
        graph.edges = vec![
            Edge::new(1, 2, 1.0),
            Edge::new(1, 3, 1.0),
            Edge::new(2, 3, 1.0),
        ];
        graph
    }

    fn no_filters() -> GraphQuery {
        GraphQuery {
            query: None,
            page: None,
            page_size: None,
            sort: None,
            filter: None,
            graph_type: None,
            exclude_linked_pages: None,
            node_filter: None,
            positions_only: None,
        }
    }

    /// A client without the position stream asks again only to move the nodes it holds
    /// (ADR-2251): the same nodes, without the edges and metadata that make up most of the body.
    #[test]
    fn positions_only_keeps_the_nodes_and_drops_what_a_repeat_does_not_read() {
        let graph = std::sync::Arc::new(fixture());
        let query = actix_web::web::Query::<GraphQuery>::from_query("positions_only=true")
            .expect("query")
            .into_inner();
        let (full, edges, _) =
            graph_data_projection(&graph, &no_filters(), Some(OWNER_A), true, None);
        assert!(!edges.is_empty());
        let (nodes, edges, metadata) =
            graph_data_projection(&graph, &query, Some(OWNER_A), true, None);
        let identity = |n: &[super::NodeWithPosition]| {
            n.iter()
                .map(|n| {
                    (
                        n.id,
                        n.label.clone(),
                        n.position.x,
                        n.position.y,
                        n.position.z,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(identity(&nodes), identity(&full));
        assert!(nodes.iter().all(|n| n.metadata.is_empty()));
        assert!(edges.is_empty() && metadata.is_empty());
        // the visibility gate is unchanged
        let (anonymous, _, _) = graph_data_projection(&graph, &query, None, true, None);
        assert!(anonymous.len() < nodes.len());
    }

    type View = (BTreeSet<u32>, BTreeSet<(u32, u32)>, BTreeSet<String>);

    fn rest_view(graph: &GraphData, caller: Option<&str>) -> View {
        let graph = std::sync::Arc::new(graph.clone());
        let (nodes, edges, metadata) =
            graph_data_projection(&graph, &no_filters(), caller, true, None);
        (
            nodes.iter().map(|n| n.id).collect(),
            edges.iter().map(|e| (e.source, e.target)).collect(),
            metadata.keys().cloned().collect(),
        )
    }

    fn wss_view(graph: &GraphData, caller: Option<&str>) -> View {
        let (nodes, edges) = initial_graph_load_projection(
            &std::sync::Arc::new(graph.clone()),
            caller,
            true,
            usize::MAX,
        );
        (
            nodes.iter().map(|n| n.id).collect(),
            edges.iter().map(|e| (e.source_id, e.target_id)).collect(),
            nodes.iter().map(|n| n.metadata_id.clone()).collect(),
        )
    }

    /// Re-review N1: `/wss` must apply the same page-name scrub as REST. Visible node 1 names
    /// the hidden unowned page in `is_subclass_of` and `tags`; its plain `domain` text that
    /// shares the name must survive (N3).
    #[test]
    fn wss_node_metadata_is_scrubbed_like_rest() {
        let mut graph = fixture();
        let m = &mut graph.nodes[0].metadata;
        m.insert("is_subclass_of".into(), "Thing,unowned".into());
        m.insert("tags".into(), "unowned, public".into());
        m.insert("domain".into(), "unowned".into());

        let (wss_nodes, _) = initial_graph_load_projection(
            &std::sync::Arc::new(graph.clone()),
            None,
            true,
            usize::MAX,
        );
        let wss = &wss_nodes.iter().find(|n| n.id == 1).unwrap().metadata;
        assert_eq!(wss.get("is_subclass_of").map(String::as_str), Some("Thing"));
        assert_eq!(wss.get("tags").map(String::as_str), Some("public"));
        assert_eq!(wss.get("domain").map(String::as_str), Some("unowned"));

        let (rest_nodes, _, _) =
            graph_data_projection(&std::sync::Arc::new(graph), &no_filters(), None, true, None);
        let rest = &rest_nodes.iter().find(|n| n.id == 1).unwrap().metadata;
        assert_eq!(
            wss, rest,
            "/wss and REST must send the same scrubbed node metadata"
        );
    }

    fn assert_parity(caller: Option<&str>, expected_nodes: &[u32]) {
        let graph = fixture();
        let rest = rest_view(&graph, caller);
        let wss = wss_view(&graph, caller);
        assert_eq!(
            wss.0,
            expected_nodes.iter().copied().collect::<BTreeSet<u32>>(),
            "the /wss gate itself must give the expected nodes"
        );
        assert_eq!(
            rest, wss,
            "REST /api/graph/data must match /wss initialGraphLoad"
        );
    }

    /// ADR-2192: with the caller's filter snapshot asking for removal, a REST load drops
    /// exactly the nodes the `/wss` filter reply drops for the same filter (here the
    /// `max_nodes` cap), through the same function; with `graph_type` set the cap keeps the
    /// best N of that population, not fewer; without a snapshot nothing is removed.
    #[test]
    fn rest_removal_matches_the_stream_filter_and_is_opt_in() {
        let mut graph = GraphData::new();
        for (id, q, ty) in [
            (1u32, "0.9", "page"),
            (2, "0.2", "page"),
            (3, "0.7", "page"),
            (4, "0.95", "owl_class"),
        ] {
            let mut n =
                visionclaw_domain::models::node::Node::new_with_id(format!("p{id}"), Some(id));
            n.metadata.insert("quality_score".into(), q.into());
            n.node_type = Some(ty.into());
            graph.nodes.push(n);
        }
        graph
            .edges
            .push(visionclaw_domain::models::edge::Edge::new(1, 3, 1.0));
        graph
            .edges
            .push(visionclaw_domain::models::edge::Edge::new(1, 2, 1.0));
        let arc = std::sync::Arc::new(graph);
        let snapshot =
            r#"{"enabled":true,"server_remove":true,"filter_by_quality":false,"max_nodes":2}"#;
        let removal = super::removal_filter_from_snapshot(snapshot)
            .unwrap()
            .unwrap();

        let (nodes, _, _) = graph_data_projection(&arc, &no_filters(), None, false, Some(&removal));
        let ids: BTreeSet<u32> = nodes.iter().map(|n| n.id).collect();
        let mut stream_filter = removal.clone();
        let (wss_nodes, _) = crate::actors::client_coordinator_actor::filter_update_reply(
            &mut stream_filter,
            &arc,
            None,
            false,
        );
        let wss: BTreeSet<u32> = wss_nodes.iter().map(|n| n.id).collect();
        assert_eq!(ids, wss, "REST removal must match the /wss filter reply");
        assert_eq!(ids, [1, 4].into_iter().collect::<BTreeSet<u32>>());

        // graph_type=knowledge: the best two *pages*, not the pages left in a global top two.
        let mut q = no_filters();
        q.graph_type = Some("knowledge".into());
        let (pages, edges, _) = graph_data_projection(&arc, &q, None, false, Some(&removal));
        let ids: BTreeSet<u32> = pages.iter().map(|n| n.id).collect();
        assert_eq!(ids, [1, 3].into_iter().collect::<BTreeSet<u32>>());
        assert_eq!(edges.len(), 1, "only the edge between kept nodes");

        // Not asking for server removal: no filter; no snapshot: nothing removed.
        let grey_only = r#"{"enabled":true,"server_remove":false,"max_nodes":1}"#;
        assert!(super::removal_filter_from_snapshot(grey_only)
            .unwrap()
            .is_none());
        assert!(super::removal_filter_from_snapshot("not json").is_err());
        let (all, _, _) = graph_data_projection(&arc, &no_filters(), None, false, None);
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn rest_graph_data_matches_wss_for_an_anonymous_caller() {
        assert_parity(None, &[1]);
    }

    #[test]
    fn rest_graph_data_matches_wss_for_a_non_owner() {
        assert_parity(Some(OTHER_B), &[1]);
    }

    #[test]
    fn rest_graph_data_matches_wss_for_the_owner() {
        assert_parity(Some(OWNER_A), &[1, 2]);
    }

    /// ADR-2184/2185: the temporal keys a node takes from its `Metadata` reach the caller on both
    /// the REST load and the `/wss` load, with identical values.
    #[test]
    fn temporal_metadata_keys_reach_both_graph_loads() {
        use chrono::{TimeZone, Utc};
        let mut graph = fixture();
        let meta = Metadata {
            last_modified: Some(Utc.with_ymd_and_hms(2026, 11, 6, 9, 30, 0).unwrap()),
            last_commit: Some(Utc.with_ymd_and_hms(2026, 11, 5, 18, 0, 0).unwrap()),
            change_count: Some(3),
            ..Metadata::default()
        };
        meta.temporal_keys().write(&mut graph.nodes[0].metadata);
        let expected = [
            ("last_modified", "2026-11-06T09:30:00Z"),
            ("last_commit", "2026-11-05T18:00:00Z"),
            ("change_count", "3"),
        ];

        let arc = std::sync::Arc::new(graph.clone());
        let (rest_nodes, _, _) = graph_data_projection(&arc, &no_filters(), None, true, None);
        let (wss_nodes, _) = initial_graph_load_projection(
            &std::sync::Arc::new(graph.clone()),
            None,
            true,
            usize::MAX,
        );
        let rest = rest_nodes
            .iter()
            .find(|n| n.id == 1)
            .expect("public node on REST");
        let wss = wss_nodes
            .iter()
            .find(|n| n.id == 1)
            .expect("public node on /wss");
        for (key, value) in expected {
            assert_eq!(
                rest.metadata.get(key).map(String::as_str),
                Some(value),
                "REST {key}"
            );
            assert_eq!(
                wss.metadata.get(key).map(String::as_str),
                Some(value),
                "/wss {key}"
            );
        }
    }
}

#[cfg(test)]
mod positions_reply_tests {
    use super::positions_reply;
    use crate::actors::messages::{BoundingBox, CurrentPositionsSnapshot};

    /// Visible 0 and 1 near the origin; when `with_hidden`, hidden 2 far away and moving fast.
    fn snapshot(with_hidden: bool) -> CurrentPositionsSnapshot {
        let mut positions = vec![(0, 0.0, 0.0, 0.0), (1, 1.0, 1.0, 1.0)];
        let (mut max, mut ke) = (1.0, 0.5);
        if with_hidden {
            positions.push((2, 100.0, 100.0, 100.0));
            max = 100.0;
            ke = 40.0;
        }
        CurrentPositionsSnapshot {
            num_nodes: positions.len() as u32,
            positions,
            settled: false,
            kinetic_energy: ke,
            stable_frame_count: 0,
            bounding_box: BoundingBox {
                min_x: 0.0,
                min_y: 0.0,
                min_z: 0.0,
                max_x: max,
                max_y: max,
                max_z: max,
            },
        }
    }

    /// Review VC-04 Open: under the gate the positions were filtered but the bounding box still
    /// covered the hidden node. A hidden node's position must shape nothing in the reply.
    #[test]
    fn a_hidden_node_shapes_no_positions_aggregate() {
        let visible: std::collections::HashSet<u32> = [0, 1].into_iter().collect();
        let hidden = positions_reply(&snapshot(true), Some(&visible));
        let absent = positions_reply(&snapshot(false), Some(&visible));
        assert_eq!(hidden["data"]["positions"], absent["data"]["positions"]);
        assert_eq!(
            hidden["data"]["metadata"]["numNodes"],
            absent["data"]["metadata"]["numNodes"]
        );
        assert_eq!(
            hidden["data"]["metadata"]["boundingBox"],
            absent["data"]["metadata"]["boundingBox"]
        );
        assert_eq!(hidden["data"]["metadata"]["boundingBox"]["max"]["x"], 1.0);
        assert_eq!(hidden["data"]["metadata"]["numNodes"], 2);
    }

    #[test]
    fn the_filter_off_reply_is_the_snapshot() {
        let r = positions_reply(&snapshot(true), None);
        assert_eq!(r["data"]["metadata"]["numNodes"], 3);
        assert_eq!(r["data"]["metadata"]["kineticEnergy"], 40.0);
        assert_eq!(r["data"]["metadata"]["boundingBox"]["max"]["x"], 100.0);
    }
}

#[cfg(test)]
mod boot_gate_tests {
    use super::graph_not_ready_response;
    use crate::actors::graph_readiness::GraphLoad;
    use actix_web::http::StatusCode;

    #[test]
    fn before_the_first_load_the_answer_is_503_not_an_empty_graph() {
        let r = graph_not_ready_response(GraphLoad::Loading).expect("gated");
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(r.headers().contains_key("retry-after"));
    }

    #[test]
    fn a_failed_load_is_503_and_a_loaded_graph_is_not_gated() {
        let r = graph_not_ready_response(GraphLoad::Failed).expect("gated");
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(graph_not_ready_response(GraphLoad::Ready).is_none());
    }
}
