use actix::prelude::*;
use log::{debug, info, warn};
use std::time::Instant;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{filter_enabled, node_is_visible};

use super::types::SocketFlowServer;
use crate::actors::messages::GetGraphData;

/// Whether the ADR-060 private-node drop-set filter is enabled (default ON, fail closed). One
/// definition for every path that applies it, including the position stream:
/// `visionclaw_domain::utils::visibility_filter::filter_enabled`.
pub(crate) fn pubkey_visibility_filter_enabled() -> bool {
    visionclaw_domain::utils::visibility_filter::filter_enabled()
}
/// Maximum number of nodes a single connection may hold at once: one per hand.
const MAX_DRAGGED_NODES_PER_CLIENT: usize = 2;

/// Minimum interval between drag position updates (~60 Hz cap).
const MIN_DRAG_INTERVAL_MS: u64 = 16;

/// Validate that a position is finite and within sane world-space bounds.
/// Returns `None` for NaN, Infinity, or out-of-range values (VULN-05).
fn sanitize_position(x: f32, y: f32, z: f32) -> Option<(f32, f32, f32)> {
    const MAX_BOUND: f32 = 10000.0;
    if x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && x.abs() <= MAX_BOUND
        && y.abs() <= MAX_BOUND
        && z.abs() <= MAX_BOUND
    {
        Some((x, y, z))
    } else {
        None
    }
}

/// Minimum gap between `requestInitialData` full-graph pushes on one
/// connection. A legitimate client requests initial data once per connection
/// (a reconnect-in-place after >30s is still served); anything faster is a
/// client bug or an abuse attempt and is dropped.
const INITIAL_DATA_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) fn handle_request_initial_data(
    act: &mut SocketFlowServer,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    // #2 (codex): `send_full_state_sync` triggers a full-graph fetch + quality
    // sort + binary encode. Without a guard, a client can spam
    // `requestInitialData` to force that work unbounded (a cheap DoS). Serve at
    // most once per INITIAL_DATA_COOLDOWN per connection; drop + log repeats.
    let now = std::time::Instant::now();
    if let Some(last) = act.last_initial_data_request {
        if now.duration_since(last) < INITIAL_DATA_COOLDOWN {
            warn!(
                "Dropping repeated requestInitialData from {} (<{}s since last; DoS guard)",
                act.client_ip,
                INITIAL_DATA_COOLDOWN.as_secs()
            );
            return;
        }
    }
    act.last_initial_data_request = Some(now);

    // #4: previously this only replied with an `initialDataInfo` stub telling
    // the client to call a REST endpoint first. The anonymous Godot client has
    // no REST bootstrap step, so it never received nodes/edges. Push the real
    // `initialGraphLoad` (plus state_sync + binary positions) directly, using
    // the same builder as the connect/Authenticate path
    // (`send_full_state_sync`), which respects the settings-driven
    // `initialNodeLimit` (default 3000, top-N by quality, raisable via
    // /api/settings) and — via the added visibility gate — the
    // PUBKEY_VISIBILITY_FILTER drop-set when enabled.
    info!("Client requested initial data - pushing initialGraphLoad directly");
    act.last_activity = now;
    act.send_full_state_sync(ctx);
}

// ---------------------------------------------------------------------------
// Server-side drag handling
// ---------------------------------------------------------------------------
//
// A drag is a HOLD, not a pin. The connection takes hold of a node (`HoldNodes`), the GPU keeps
// it at the hand and the rest of the graph springs around it, and when the hand lets go
// (`nodeDragEnd`, a timeout or a disconnect) the node REJOINS the simulation. A lasting anchor is
// a separate, explicit act: `nodePin` / `nodeUnpin`. Two clients, or two hands, may hold at once.

/// True when this connection may start holding `node`: it already holds it, or has a free hand.
pub(crate) fn may_hold(dragged: &std::collections::HashSet<u32>, node: u32) -> bool {
    dragged.contains(&node) || dragged.len() < MAX_DRAGGED_NODES_PER_CLIENT
}

/// How long a message waits for the graph. The connection handles nothing else meanwhile.
const GRAPH_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The node a message is about. Every answer names it by the number the client used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    asked: u32,
    node: u32,
}

/// The page a message names beside the number. A number can go to another page when the graph is
/// loaded again, and a client that has not read the new graph still uses the old one.
fn parse_page(msg: &serde_json::Value) -> Option<&str> {
    msg.get("data")?.get("metadataId")?.as_str()
}

/// The node a message means, if the caller may see it: the one that is `page` now, or without a
/// name the one numbered `asked`. A number beside a name is not used instead of it, as it means
/// another page. A node the caller may not see is as unknown as one that is not there.
fn node_meant(
    graph: &GraphData,
    asked: u32,
    page: Option<&str>,
    pubkey: Option<&str>,
    filter_on: bool,
) -> Option<u32> {
    let meant = |node: &&Node| {
        page.map_or(node.id == asked, |page| node.metadata_id == page)
            && (!filter_on || node_is_visible(node, pubkey))
    };
    // A node mostly stands at the place of its number, and only a stale one must be searched for.
    let there = graph.nodes.get(asked as usize);
    there
        .filter(|node| node.id == asked)
        .filter(meant)
        .or_else(|| graph.nodes.iter().find(meant))
        .map(|node| node.id)
}

/// A drag whose page has another number now goes on under that one, and one whose page is gone ends.
fn let_go_of_old_number(act: &mut SocketFlowServer, asked: u32, node: Option<u32>) {
    if node.is_some_and(|node| node == asked || act.dragged_nodes.contains(&node)) {
        return;
    }
    if act.dragged_nodes.remove(&asked) {
        act.drag_last_update.remove(&asked);
        act.drag_pending.remove(&asked);
        release_holds(&act.app_state, act.hold_id, vec![asked], false);
    }
}

/// Read `data.nodeId` (must fit a u32; VULN-03).
fn parse_node_id(data: &serde_json::Value) -> Option<u32> {
    match data.get("nodeId").and_then(|v| v.as_u64()) {
        Some(id) if id <= u32::MAX as u64 => Some(id as u32),
        _ => {
            warn!("[Drag] Invalid or missing nodeId");
            None
        }
    }
}

/// Read `data.position`, rejecting NaN, infinity and out-of-range values (VULN-05).
fn parse_position(data: &serde_json::Value, what: &str) -> Option<[f32; 3]> {
    let axis = |k: &str| {
        data.get("position")
            .and_then(|p| p.get(k))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32
    };
    let (x, y, z) = (axis("x"), axis("y"), axis("z"));
    match sanitize_position(x, y, z) {
        Some((x, y, z)) => Some([x, y, z]),
        None => {
            warn!("[Drag] {what}: rejecting invalid position [{x}, {y}, {z}]");
            None
        }
    }
}

/// Tell the physics actor this connection holds `holds`, and wake the orchestrator for the nodes
/// that are newly held (`wake`).
fn send_holds(
    app_state: &std::sync::Arc<crate::app_state::AppState>,
    holder: u64,
    holds: Vec<(u32, [f32; 3])>,
    wake: bool,
) -> impl std::future::Future<Output = ()> {
    let app_state = app_state.clone();
    async move {
        use crate::actors::messages::{HoldNodes, NodeInteractionMessage, NodeInteractionType};
        if wake {
            for (node_id, pos) in &holds {
                app_state
                    .graph_service_addr
                    .do_send(NodeInteractionMessage {
                        node_id: *node_id,
                        holder,
                        interaction_type: NodeInteractionType::Dragged,
                        position: Some(*pos),
                    });
            }
        }
        if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
            gpu_addr.do_send(HoldNodes { holder, holds });
        }
    }
}

/// Release `nodes` held by `holder`: the physics actor frees the ones this holder still owns and
/// opens the settle window, and the orchestrator is told so it stops treating the graph as held.
/// `disconnected` releases everything the holder owns, including nodes missing from `nodes`.
pub(crate) fn release_holds(
    app_state: &std::sync::Arc<crate::app_state::AppState>,
    holder: u64,
    nodes: Vec<u32>,
    disconnected: bool,
) {
    let app_state = app_state.clone();
    actix::spawn(async move {
        use crate::actors::messages::{
            NodeInteractionMessage, NodeInteractionType, ReleaseHolder, ReleaseNodes,
        };
        for node_id in &nodes {
            app_state
                .graph_service_addr
                .do_send(NodeInteractionMessage {
                    node_id: *node_id,
                    holder,
                    interaction_type: NodeInteractionType::Released,
                    position: None,
                });
        }
        if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
            if disconnected {
                gpu_addr.do_send(ReleaseHolder { holder });
            } else {
                gpu_addr.do_send(ReleaseNodes { holder, nodes });
            }
        }
    });
}

/// A message that changes the shared layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutWrite {
    DragStart,
    DragUpdate,
    DragEnd,
    Pin,
    Unpin,
}

impl LayoutWrite {
    pub(crate) fn from_type(kind: &str) -> Option<Self> {
        Some(match kind {
            "nodeDragStart" => Self::DragStart,
            "nodeDragUpdate" => Self::DragUpdate,
            "nodeDragEnd" => Self::DragEnd,
            "nodePin" => Self::Pin,
            "nodeUnpin" => Self::Unpin,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::DragStart => "nodeDragStart",
            Self::DragUpdate => "nodeDragUpdate",
            Self::DragEnd => "nodeDragEnd",
            Self::Pin => "nodePin",
            Self::Unpin => "nodeUnpin",
        }
    }

    fn is_pin(self) -> bool {
        matches!(self, Self::Pin | Self::Unpin)
    }

    /// Part of a drag that an earlier message began.
    fn continues_a_drag(self) -> bool {
        matches!(self, Self::DragUpdate | Self::DragEnd)
    }
}

/// The one way in to the drag and pin handlers (VULN-01, VCX-01). The caller's
/// role is read from the role store for every message, by the function REST
/// uses, so a changed role holds from the next message on a socket that is
/// already open, whichever process changed it. A drag and a pin both need Editor
/// (ADR-2245), and a read-only public demo refuses both to everyone.
///
/// The connection handles nothing else until the role is known, so its messages
/// keep their order.
pub(crate) fn handle_layout_write(
    act: &mut SocketFlowServer,
    write: LayoutWrite,
    msg: serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let pubkey = act.pubkey.clone();
    // The development token grants Admin to a key the role store may not know.
    let granted = act.dev_asserted.then(|| act.access.clone());
    let nostr = act.app_state.nostr_service.clone();
    let graph = act.app_state.graph_service_addr.send(GetGraphData);
    let role_and_graph = async move {
        let role = match (granted, pubkey, nostr) {
            (Some(access), _, _) => access,
            (None, Some(pubkey), Some(nostr)) => {
                crate::utils::auth::effective_access_level(&pubkey, &nostr).await
            }
            _ => crate::utils::auth::AccessLevel::ReadOnly,
        };
        let graph = graph.timeout(GRAPH_WAIT).await.ok().and_then(Result::ok);
        // The supervisor answers with an empty graph when it cannot reach the real one.
        let graph = graph.filter(|graph| !graph.nodes.is_empty());
        (role, graph)
    };
    let role_and_graph = actix::fut::wrap_future::<_, SocketFlowServer>(role_and_graph);
    ctx.wait(role_and_graph.map(move |(access, graph), act, ctx| {
        act.access = access;
        if let Some(refusal) = super::ws_auth::layout_refusal(
            act.pubkey.as_deref(),
            &act.access,
            write.is_pin(),
            crate::middleware::public_demo::public_demo_read_only(),
        ) {
            refuse_layout_write(act, write, &msg, refusal, ctx);
            return;
        }
        let Some(asked) = msg.get("data").and_then(parse_node_id) else {
            return;
        };
        let Some(graph) = graph else {
            let refusal = super::ws_auth::graph_not_readable(&act.access);
            refuse_layout_write(act, write, &msg, refusal, ctx);
            return;
        };
        let (page, pubkey) = (parse_page(&msg), act.pubkey.as_deref());
        let node = node_meant(&graph, asked, page, pubkey, filter_enabled());
        let_go_of_old_number(act, asked, node);
        let Some(node) = node else {
            let refusal = super::ws_auth::page_not_in_graph(&act.access);
            refuse_layout_write(act, write, &msg, refusal, ctx);
            return;
        };
        let target = Target { asked, node };
        act.layout_refusal_told = false;
        match write {
            LayoutWrite::DragStart => handle_node_drag_start(act, target, &msg, ctx),
            LayoutWrite::DragUpdate => handle_node_drag_update(act, target, &msg, ctx),
            LayoutWrite::DragEnd => handle_node_drag_end(act, target, ctx),
            LayoutWrite::Pin => handle_node_pin(act, target, &msg, ctx),
            LayoutWrite::Unpin => handle_node_unpin(act, target, ctx),
        }
    }));
}

/// Let go of whatever the caller may no longer hold, and say why. The rest of a
/// refused drag is refused without repeating it for every frame.
fn refuse_layout_write(
    act: &mut SocketFlowServer,
    write: LayoutWrite,
    msg: &serde_json::Value,
    refusal: super::ws_auth::LayoutRefusal,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    if !super::ws_auth::may_write_graph(act.pubkey.as_deref(), &act.access)
        && !act.dragged_nodes.is_empty()
    {
        let held = act.dragged_nodes.drain().collect();
        act.drag_last_update.clear();
        act.drag_pending.clear();
        release_holds(&act.app_state, act.hold_id, held, false);
    }
    if write.continues_a_drag() && act.layout_refusal_told {
        return;
    }
    act.layout_refusal_told = true;
    warn!(
        "[Layout] {} refused for {}: role {}, needs {}",
        write.name(),
        act.pubkey.as_deref().unwrap_or("anonymous"),
        refusal.role,
        refusal.requires
    );
    let node_id = msg
        .get("data")
        .and_then(|d| d.get("nodeId"))
        .and_then(|v| v.as_u64())
        .filter(|id| *id <= u32::MAX as u64);
    let frame = serde_json::json!({
        "type": "layoutWriteRefused",
        "data": {
            "action": write.name(),
            "nodeId": node_id,
            "role": refusal.role,
            "requires": refusal.requires,
            "message": refusal.message,
        },
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    ctx.text(frame.to_string());
}

/// Handle `nodeDragStart` from client.
///
/// The connection takes hold of the node at the reported position. The GPU keeps it there and
/// the neighbours spring around it; every connected client sees the result in the position
/// stream. Nothing here pins the node past the drag.
///
/// Expected message shape:
/// ```json
/// { "type": "nodeDragStart", "data": { "nodeId": 42, "position": { "x": 1.0, "y": 2.0, "z": 3.0 } } }
/// ```
fn handle_node_drag_start(
    act: &mut SocketFlowServer,
    Target {
        asked,
        node: node_id,
    }: Target,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let Some(data) = msg.get("data") else {
        warn!("[Drag] nodeDragStart missing 'data' field");
        return;
    };
    let Some(pos) = parse_position(data, "nodeDragStart") else {
        return;
    };

    // VULN-10: one node per hand
    if !may_hold(&act.dragged_nodes, node_id) {
        warn!(
            "[Drag] Client exceeded max simultaneous drags ({})",
            MAX_DRAGGED_NODES_PER_CLIENT
        );
        return;
    }

    info!(
        "[Drag] nodeDragStart: node_id={}, holder={}, pos=[{:.2}, {:.2}, {:.2}]",
        node_id, act.hold_id, pos[0], pos[1], pos[2]
    );

    act.dragged_nodes.insert(node_id);
    act.drag_last_update.insert(node_id, Instant::now());
    act.drag_pending.remove(&node_id);

    let fut = send_holds(&act.app_state, act.hold_id, vec![(node_id, pos)], true);
    ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _, _| ()));

    let ack = serde_json::json!({
        "type": "nodeDragStartAck",
        "data": { "nodeId": asked },
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    if let Ok(msg_str) = serde_json::to_string(&ack) {
        ctx.text(msg_str);
    }

    let timeout_ms = act.drag_timeout_ms;
    ctx.run_later(
        std::time::Duration::from_millis(timeout_ms + 100),
        move |act, ctx| {
            check_drag_timeout(act, node_id, ctx);
        },
    );
}

/// Handle `nodeDragUpdate` from client during an active hold.
///
/// Moves the held node on the GPU. An update that arrives inside the rate-limit interval is not
/// discarded: the newest one is kept and applied by a trailing timer (or at `nodeDragEnd`), so the
/// hand's final position always lands.
///
/// Expected message shape:
/// ```json
/// { "type": "nodeDragUpdate", "data": { "nodeId": 42, "position": { "x": 1.0, "y": 2.0, "z": 3.0 }, "timestamp": 1234567890 } }
/// ```
fn handle_node_drag_update(
    act: &mut SocketFlowServer,
    Target { node: node_id, .. }: Target,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let Some(data) = msg.get("data") else {
        return;
    };
    let Some(pos) = parse_position(data, "nodeDragUpdate") else {
        return;
    };

    // An update for a node we have no start for is an implicit start (a lost nodeDragStart).
    let implicit_start = !act.dragged_nodes.contains(&node_id);
    if implicit_start {
        debug!(
            "[Drag] dragUpdate for non-held node {}, treating as implicit drag start",
            node_id
        );
        if !may_hold(&act.dragged_nodes, node_id) {
            warn!(
                "[Drag] Client exceeded max simultaneous drags ({})",
                MAX_DRAGGED_NODES_PER_CLIENT
            );
            return;
        }
        act.dragged_nodes.insert(node_id);
        let timeout_ms = act.drag_timeout_ms;
        ctx.run_later(
            std::time::Duration::from_millis(timeout_ms + 100),
            move |act, ctx| {
                check_drag_timeout(act, node_id, ctx);
            },
        );
    }

    // VULN-02: server-side rate limit (~60 Hz per node), by coalescing rather than dropping.
    if !implicit_start {
        if let Some(last) = act.drag_last_update.get(&node_id) {
            if last.elapsed() < std::time::Duration::from_millis(MIN_DRAG_INTERVAL_MS) {
                let first_pending = act.drag_pending.insert(node_id, pos).is_none();
                if first_pending {
                    ctx.run_later(
                        std::time::Duration::from_millis(MIN_DRAG_INTERVAL_MS),
                        move |act, ctx| flush_pending_drag(act, node_id, ctx),
                    );
                }
                return;
            }
        }
    }

    act.drag_pending.remove(&node_id);
    act.drag_last_update.insert(node_id, Instant::now());

    // A drag update does exactly one thing: move the node's hold on the GPU. What every other
    // client sees is the GPU's own entitled snapshot stream. This handler used to ALSO run CPU
    // `SimulationStep`s and broadcast the whole graph as bare V3 to every session: a second,
    // un-entitled physics fighting the real one.
    let fut = send_holds(
        &act.app_state,
        act.hold_id,
        vec![(node_id, pos)],
        implicit_start,
    );
    ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _act, _ctx| {}));
}

/// Apply the newest rate-limited position for `node_id`, if one is still waiting.
fn flush_pending_drag(
    act: &mut SocketFlowServer,
    node_id: u32,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    if !act.dragged_nodes.contains(&node_id) {
        act.drag_pending.remove(&node_id);
        return;
    }
    if let Some(pos) = act.drag_pending.remove(&node_id) {
        act.drag_last_update.insert(node_id, Instant::now());
        let fut = send_holds(&act.app_state, act.hold_id, vec![(node_id, pos)], false);
        ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _act, _ctx| {}));
    }
}

/// Handle `nodeDragEnd` from client.
///
/// Lets go of the node. Unless it also carries an explicit `nodePin`, it REJOINS the simulation
/// and the graph settles around it within about two seconds; every client sees that settle in the
/// position stream. The newest rate-limited position is applied first so the node is released
/// where the hand was.
///
/// Expected message shape:
/// ```json
/// { "type": "nodeDragEnd", "data": { "nodeId": 42 } }
/// ```
fn handle_node_drag_end(
    act: &mut SocketFlowServer,
    Target {
        asked,
        node: node_id,
    }: Target,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!(
        "[Drag] nodeDragEnd: node_id={}, holder={}",
        node_id, act.hold_id
    );

    let last = act.drag_pending.remove(&node_id);
    act.dragged_nodes.remove(&node_id);
    act.drag_last_update.remove(&node_id);

    // Land the hand's last position, then release. Both go to the same actor in order.
    let holder = act.hold_id;
    let app_state = act.app_state.clone();
    let fut = async move {
        if let Some(pos) = last {
            send_holds(&app_state, holder, vec![(node_id, pos)], false).await;
        }
        release_holds(&app_state, holder, vec![node_id], false);
    };
    ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _act, _ctx| {}));

    let ack = serde_json::json!({
        "type": "nodeDragEndAck",
        "data": { "nodeId": asked },
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    if let Ok(msg_str) = serde_json::to_string(&ack) {
        ctx.text(msg_str);
    }
}

/// Handle `nodePin`: anchor a node in place until an explicit `nodeUnpin`. This is the lasting
/// pin; a drag no longer leaves one behind. A pin made before or during a drag survives the
/// drag's release.
///
/// Expected message shape:
/// ```json
/// { "type": "nodePin", "data": { "nodeId": 42, "position": { "x": 1.0, "y": 2.0, "z": 3.0 } } }
/// ```
fn handle_node_pin(
    act: &mut SocketFlowServer,
    Target {
        asked,
        node: node_id,
    }: Target,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let Some(data) = msg.get("data") else {
        warn!("[Pin] nodePin missing 'data' field");
        return;
    };
    let Some(pos) = parse_position(data, "nodePin") else {
        return;
    };
    info!("[Pin] nodePin: node_id={}", node_id);

    let app_state = act.app_state.clone();
    let fut = async move {
        use crate::actors::messages::PinNodePositions;
        if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
            gpu_addr.do_send(PinNodePositions {
                pins: vec![(node_id, pos)],
                unpin: Vec::new(),
                reheat: false,
            });
        }
    };
    ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _act, _ctx| {}));

    let ack = serde_json::json!({
        "type": "nodePinAck",
        "data": { "nodeId": asked },
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    if let Ok(msg_str) = serde_json::to_string(&ack) {
        ctx.text(msg_str);
    }
}

/// Handle `nodeUnpin` from client: clear the explicit pin on a node. A node still held by a hand
/// stays held until the hand lets go; otherwise it rejoins the simulation and settles.
///
/// Expected message shape:
/// ```json
/// { "type": "nodeUnpin", "data": { "nodeId": 42 } }
/// ```
fn handle_node_unpin(
    act: &mut SocketFlowServer,
    Target {
        asked,
        node: node_id,
    }: Target,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("[Unpin] nodeUnpin: node_id={}", node_id);

    let app_state = act.app_state.clone();
    let fut = async move {
        use crate::actors::messages::PinNodePositions;
        if let Some(gpu_addr) = app_state.get_gpu_compute_addr().await {
            gpu_addr.do_send(PinNodePositions {
                pins: Vec::new(),
                unpin: vec![node_id],
                reheat: true,
            });
        }
    };
    ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(|_, _act, _ctx| {}));

    let ack = serde_json::json!({
        "type": "nodeUnpinAck",
        "data": { "nodeId": asked },
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    if let Ok(msg_str) = serde_json::to_string(&ack) {
        ctx.text(msg_str);
    }
}

/// Periodic timeout checker: if no drag update has been received for a node within
/// `drag_timeout_ms`, release it (safety net for a client that vanished without `nodeDragEnd`).
/// The node rejoins the simulation; an explicit pin on it, if any, is untouched.
fn check_drag_timeout(
    act: &mut SocketFlowServer,
    node_id: u32,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    if !act.dragged_nodes.contains(&node_id) {
        return;
    }

    let timeout = std::time::Duration::from_millis(act.drag_timeout_ms);
    let timed_out = act
        .drag_last_update
        .get(&node_id)
        .map(|last| last.elapsed() > timeout)
        .unwrap_or(true);

    if timed_out {
        info!(
            "[Drag] Timeout: releasing node {} (no update for >{}ms)",
            node_id, act.drag_timeout_ms
        );
        act.dragged_nodes.remove(&node_id);
        act.drag_last_update.remove(&node_id);
        act.drag_pending.remove(&node_id);
        release_holds(&act.app_state, act.hold_id, vec![node_id], false);
    } else {
        let timeout_ms = act.drag_timeout_ms;
        ctx.run_later(
            std::time::Duration::from_millis(timeout_ms + 100),
            move |act, ctx| {
                check_drag_timeout(act, node_id, ctx);
            },
        );
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_connection_may_hold_two_nodes_and_not_a_third() {
        let mut held = HashSet::new();
        assert!(may_hold(&held, 1));
        held.insert(1);
        assert!(may_hold(&held, 2), "the second hand");
        held.insert(2);
        assert!(!may_hold(&held, 3), "no third hand");
        assert!(
            may_hold(&held, 2),
            "moving a node already held is always allowed"
        );
    }

    #[test]
    fn positions_outside_the_world_or_non_finite_are_rejected() {
        let ok = serde_json::json!({"position": {"x": 1.0, "y": 2.0, "z": 3.0}});
        assert_eq!(parse_position(&ok, "t"), Some([1.0, 2.0, 3.0]));
        let far = serde_json::json!({"position": {"x": 1.0e9, "y": 0.0, "z": 0.0}});
        assert_eq!(parse_position(&far, "t"), None);
    }

    /// Pages "a" (public), "b" (another person's) and "c" (public), numbered 0 to 2.
    fn three_pages() -> GraphData {
        let node = |id: u32, page: &str, metadata: &[(&str, &str)]| {
            let mut node = Node::new_with_id(page.into(), Some(id));
            node.metadata = metadata
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            node
        };
        GraphData {
            nodes: vec![
                node(0, "a", &[("public", "true")]),
                node(1, "b", &[("public", "false"), ("owner_pubkey", "someone")]),
                node(2, "c", &[("public", "true")]),
            ],
            ..GraphData::default()
        }
    }

    #[test]
    fn a_page_is_found_whatever_number_the_client_has_for_it() {
        let graph = three_pages();
        for asked in [0, 1, 2, 7, u32::MAX] {
            assert_eq!(node_meant(&graph, asked, Some("c"), None, true), Some(2));
        }
    }

    #[test]
    fn a_hidden_page_is_as_unknown_as_one_that_is_not_there() {
        let graph = three_pages();
        for asked in [0, 1, 2, 7] {
            for page in ["b", "gone"] {
                assert_eq!(node_meant(&graph, asked, Some(page), None, true), None);
                assert_eq!(
                    node_meant(&graph, asked, Some(page), Some("me"), true),
                    None
                );
            }
            assert_eq!(
                node_meant(&graph, asked, Some("b"), Some("someone"), true),
                Some(1)
            );
            assert_eq!(node_meant(&graph, asked, Some("b"), None, false), Some(1));
        }
    }

    /// A hidden page's number is no way round its name, and a number nobody has is answered alike.
    #[test]
    fn a_hidden_number_is_as_unknown_as_one_that_is_not_there() {
        let graph = three_pages();
        for asked in [1, 7] {
            assert_eq!(node_meant(&graph, asked, None, None, true), None);
            assert_eq!(node_meant(&graph, asked, None, Some("me"), true), None);
        }
        assert_eq!(node_meant(&graph, 2, None, None, true), Some(2));
        assert_eq!(node_meant(&graph, 1, None, Some("someone"), true), Some(1));
        assert_eq!(node_meant(&graph, 1, None, None, false), Some(1));
    }

    #[test]
    fn the_page_beside_the_number_is_optional() {
        let with = |data| serde_json::json!({ "type": "nodePin", "data": data });
        assert_eq!(parse_page(&with(serde_json::json!({"nodeId": 1}))), None);
        let named = with(serde_json::json!({"nodeId": 1, "metadataId": "a"}));
        assert_eq!(parse_page(&named), Some("a"));
    }

    #[test]
    fn a_node_id_larger_than_u32_is_rejected() {
        let big = serde_json::json!({"nodeId": u64::from(u32::MAX) + 1});
        assert_eq!(parse_node_id(&big), None);
        assert_eq!(parse_node_id(&serde_json::json!({"nodeId": 42})), Some(42));
    }
}
