use actix::prelude::*;
use log::{debug, info, warn};
use std::collections::HashMap;
use std::time::Instant;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{filter_enabled, node_is_visible};

use super::ended_grabs::Remains;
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
// a separate, explicit act: `nodePin` / `nodeUnpin`. Two clients, or two hands, may hold at once,
// but not the same node: the first to hold it keeps it, and the other is told (`hold_for`).

/// True when this connection may start holding `node`: it already holds it, or has a free hand.
pub(crate) fn may_hold(dragged: &HashMap<u32, Dragged>, node: u32) -> bool {
    dragged.contains_key(&node) || dragged.len() < MAX_DRAGGED_NODES_PER_CLIENT
}

/// How long a message waits for the graph. The connection handles nothing else meanwhile.
const GRAPH_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// How often the page of a drag under way is looked up again, in case it was hidden or removed.
const DRAG_RECHECK: std::time::Duration = std::time::Duration::from_secs(1);

/// What a client drags, by the number the drag began with.
#[derive(Debug, Clone)]
pub(crate) struct Dragged {
    page: String,
    /// The number the client uses for it.
    asked: u32,
    /// When the client was last known to see the page.
    checked: Instant,
}

impl Dragged {
    fn new(page: String, asked: u32) -> Self {
        Self {
            page,
            asked,
            checked: Instant::now(),
        }
    }
}

/// The node a message is about. Every answer names it by the number the client used.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    asked: u32,
    node: u32,
    /// Its page.
    page: String,
    /// It is hidden from the caller, who may only end the pin they set themselves.
    hidden: bool,
}

/// The page a message names beside the number. A number can go to another page when the graph is
/// loaded again, and a client that has not read the new graph still uses the old one.
fn parse_page(msg: &serde_json::Value) -> Option<&str> {
    msg.get("data")?.get("metadataId")?.as_str()
}

/// The drag under way that a message goes on with, as the number and page it began with. The page
/// was looked up then, and the physics actor follows it through every renumbering since, so the
/// number of the beginning is the one to use.
fn drag_under_way(
    dragged: &HashMap<u32, Dragged>,
    asked: u32,
    page: Option<&str>,
) -> Option<Target> {
    dragged
        .iter()
        .find(|(_, held)| held.asked == asked && page.is_none_or(|page| held.page == page))
        .or_else(|| page.and_then(|page| dragged.iter().find(|(_, held)| held.page == page)))
        .map(|(&node, held)| Target {
            asked,
            node,
            page: held.page.clone(),
            hidden: false,
        })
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
) -> Option<Target> {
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
        .map(|node| Target {
            asked,
            node: node.id,
            page: node.metadata_id.clone(),
            hidden: false,
        })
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
/// that are newly held (`wake`). Gives the nodes that are in another's hand and stay there.
fn send_holds(
    app_state: &std::sync::Arc<crate::app_state::AppState>,
    holder: u64,
    holds: Vec<(u32, [f32; 3])>,
    wake: bool,
) -> impl std::future::Future<Output = Vec<u32>> {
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
        match app_state.get_gpu_compute_addr().await {
            // An engine that is just being replaced holds nothing, so it refuses nothing.
            Some(gpu_addr) => gpu_addr
                .send(HoldNodes { holder, holds })
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }
}

/// Hold `node` at `pos` for this connection. If somebody else has it in hand, the drag ends here
/// and the client is told, once.
fn hold_for(
    act: &mut SocketFlowServer,
    write: LayoutWrite,
    node: u32,
    pos: [f32; 3],
    wake: bool,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let fut = send_holds(&act.app_state, act.hold_id, vec![(node, pos)], wake);
    ctx.spawn(
        actix::fut::wrap_future::<_, SocketFlowServer>(fut).map(move |refused, act, ctx| {
            if !refused.contains(&node) {
                return;
            }
            let Some(asked) = act.dragged_nodes.get(&node).map(|held| held.asked) else {
                return;
            };
            let_go(act, node, true);
            let refusal = super::ws_auth::node_in_a_hand(&act.access);
            tell_refused(act, write, Some(asked), refusal, ctx);
        }),
    );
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
        if disconnected {
            // Not by the list: a drag that ended just before the socket closed is already off it,
            // and its own release may never have been sent.
            app_state
                .graph_service_addr
                .do_send(ReleaseHolder { holder });
        } else {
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
    let role = async move {
        match (granted, pubkey, nostr) {
            (Some(access), _, _) => access,
            (None, Some(pubkey), Some(nostr)) => {
                crate::utils::auth::effective_access_level(&pubkey, &nostr).await
            }
            _ => crate::utils::auth::AccessLevel::ReadOnly,
        }
    };
    let role = actix::fut::wrap_future::<_, SocketFlowServer>(role);
    ctx.wait(role.then(move |access, act, ctx| {
        act.access = access;
        if let Some(refusal) = super::ws_auth::layout_refusal(
            act.pubkey.as_deref(),
            &act.access,
            write.is_pin(),
            crate::middleware::public_demo::public_demo_read_only(),
        ) {
            refuse_layout_write(act, write, &msg, refusal, ctx);
            return actix::fut::ready(()).boxed_local();
        }
        let Some(asked) = msg.get("data").and_then(parse_node_id) else {
            return actix::fut::ready(()).boxed_local();
        };
        let mut page = parse_page(&msg).map(String::from);
        if write.continues_a_drag() {
            match act.ended_grabs.remains(asked, page.as_deref()) {
                Some(Remains::Refused) => {
                    if write == LayoutWrite::DragEnd {
                        act.ended_grabs.forget(asked, page.as_deref());
                    }
                    return actix::fut::ready(()).boxed_local();
                }
                // The number may be another page's by now.
                Some(Remains::Paused(meant)) => page = page.or(meant),
                None => {}
            }
        }
        let going_on = write
            .continues_a_drag()
            .then(|| drag_under_way(&act.dragged_nodes, asked, page.as_deref()))
            .flatten();
        if let Some(target) = &going_on {
            let held = act.dragged_nodes.get(&target.node);
            let recent = held.is_some_and(|held| held.checked.elapsed() < DRAG_RECHECK);
            if recent || write == LayoutWrite::DragEnd {
                apply_layout_write(act, write, target.clone(), &msg, ctx);
                return actix::fut::ready(()).boxed_local();
            }
        }
        // Asked for only now: while anyone has the graph, a write to it copies the whole.
        let graph = act.app_state.graph_service_addr.send(GetGraphData);
        let graph = actix::fut::wrap_future::<_, SocketFlowServer>(graph.timeout(GRAPH_WAIT));
        let done = graph.map(move |graph, act, ctx| {
            // The supervisor answers with an empty graph when it cannot reach the real one.
            let graph = graph.ok().and_then(Result::ok);
            let graph = graph.filter(|graph| !graph.nodes.is_empty());
            let page = page.as_deref();
            let find = |graph: &GraphData, asked, page: Option<&str>| {
                node_meant(graph, asked, page, act.pubkey.as_deref(), filter_enabled())
            };
            let found = match (graph, going_on) {
                (Some(graph), Some(target)) => {
                    let page = Some(target.page.as_str());
                    Some(find(&graph, target.node, page).map(|_| target))
                }
                (Some(graph), None) => match find(&graph, asked, page) {
                    None if write == LayoutWrite::Unpin => Some(own_pin(act, &graph, asked, page)),
                    found => Some(found),
                },
                (None, Some(target)) => Some(Some(target)),
                (None, None) => None,
            };
            let refusal = match found {
                Some(Some(target)) => {
                    if let Some(held) = act.dragged_nodes.get_mut(&target.node) {
                        held.checked = Instant::now();
                    }
                    return apply_layout_write(act, write, target, &msg, ctx);
                }
                Some(None) => {
                    let refusal = super::ws_auth::page_not_in_graph(&act.access);
                    let lost = drag_under_way(&act.dragged_nodes, asked, page);
                    refuse_layout_write(act, write, &msg, refusal, ctx);
                    if let Some(lost) = lost {
                        let_go(act, lost.node, true);
                    }
                    return;
                }
                None => super::ws_auth::graph_not_readable(&act.access),
            };
            refuse_layout_write(act, write, &msg, refusal, ctx);
        });
        done.boxed_local()
    }));
}

/// The page a caller pinned and that is not where they say. If they do not see it any more, its
/// number is one that nothing has when the page is gone: the pin ended with it then, and the
/// caller is not told the difference.
fn own_pin(
    act: &SocketFlowServer,
    graph: &GraphData,
    asked: u32,
    page: Option<&str>,
) -> Option<Target> {
    let page = act.app_state.own_pins.meant(&person(act), asked, page)?;
    let pubkey = act.pubkey.as_deref();
    if let Some(seen) = node_meant(graph, asked, Some(&page), pubkey, filter_enabled()) {
        return Some(seen);
    }
    let there = graph.nodes.iter().find(|node| node.metadata_id == page);
    Some(Target {
        asked,
        node: there.map_or(u32::MAX, |node| node.id),
        page,
        hidden: there.is_some(),
    })
}

/// Whose pins these are. Only the development sign-in has no key.
fn person(act: &SocketFlowServer) -> String {
    act.pubkey.clone().unwrap_or_default()
}

/// End a drag that the client has not ended. It is told if the drag is `refused`; otherwise the
/// next movement goes on with the same page.
fn let_go(act: &mut SocketFlowServer, node: u32, refused: bool) {
    if let Some(held) = act.dragged_nodes.remove(&node) {
        act.ended_grabs.add(held.asked, Some(held.page), refused);
    }
    act.drag_last_update.remove(&node);
    act.drag_pending.remove(&node);
    release_holds(&act.app_state, act.hold_id, vec![node], false);
}

/// Do what an allowed message asks.
fn apply_layout_write(
    act: &mut SocketFlowServer,
    write: LayoutWrite,
    target: Target,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    match write {
        LayoutWrite::DragStart => handle_node_drag_start(act, target, msg, ctx),
        LayoutWrite::DragUpdate => handle_node_drag_update(act, target, msg, ctx),
        LayoutWrite::DragEnd => handle_node_drag_end(act, target, ctx),
        LayoutWrite::Pin => handle_node_pin(act, target, msg, ctx),
        LayoutWrite::Unpin => handle_node_unpin(act, target, ctx),
    }
}

/// Let go of whatever the caller may no longer hold, and say why: once for each grab. The rest of
/// a refused grab is dropped.
fn refuse_layout_write(
    act: &mut SocketFlowServer,
    write: LayoutWrite,
    msg: &serde_json::Value,
    refusal: super::ws_auth::LayoutRefusal,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let asked = msg.get("data").and_then(parse_node_id);
    let page = parse_page(msg);
    let known = asked.and_then(|asked| act.ended_grabs.remains(asked, page));
    if !super::ws_auth::may_write_graph(act.pubkey.as_deref(), &act.access) {
        let held: Vec<u32> = act.dragged_nodes.keys().copied().collect();
        for node in held {
            let_go(act, node, true);
        }
    }
    if let (Some(asked), false) = (asked, write.is_pin()) {
        match write {
            LayoutWrite::DragEnd => act.ended_grabs.forget(asked, page),
            _ => act.ended_grabs.add(asked, page.map(String::from), true),
        }
    }
    if write.continues_a_drag() && known == Some(Remains::Refused) {
        return;
    }
    tell_refused(act, write, asked, refusal, ctx);
}

/// Tell the client that `write` was refused, and why.
fn tell_refused(
    act: &SocketFlowServer,
    write: LayoutWrite,
    asked: Option<u32>,
    refusal: super::ws_auth::LayoutRefusal,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    warn!(
        "[Layout] {} refused for {}: role {}, needs {}",
        write.name(),
        act.pubkey.as_deref().unwrap_or("anonymous"),
        refusal.role,
        refusal.requires
    );
    let frame = serde_json::json!({
        "type": "layoutWriteRefused",
        "data": {
            "action": write.name(),
            "nodeId": asked,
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
        page,
        ..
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

    act.ended_grabs.forget(asked, Some(&page));
    act.dragged_nodes.insert(node_id, Dragged::new(page, asked));
    act.drag_last_update.insert(node_id, Instant::now());
    act.drag_pending.remove(&node_id);

    hold_for(act, LayoutWrite::DragStart, node_id, pos, true, ctx);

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
    Target {
        asked,
        node: node_id,
        page,
        ..
    }: Target,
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
    let implicit_start = !act.dragged_nodes.contains_key(&node_id);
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
        act.dragged_nodes.insert(node_id, Dragged::new(page, asked));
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
    let write = LayoutWrite::DragUpdate;
    hold_for(act, write, node_id, pos, implicit_start, ctx);
}

/// Apply the newest rate-limited position for `node_id`, if one is still waiting.
fn flush_pending_drag(
    act: &mut SocketFlowServer,
    node_id: u32,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    if !act.dragged_nodes.contains_key(&node_id) {
        act.drag_pending.remove(&node_id);
        return;
    }
    if let Some(pos) = act.drag_pending.remove(&node_id) {
        act.drag_last_update.insert(node_id, Instant::now());
        hold_for(act, LayoutWrite::DragUpdate, node_id, pos, false, ctx);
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
        page,
        ..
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
    act.ended_grabs.forget(asked, Some(&page));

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
        page,
        ..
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
    act.app_state.own_pins.pinned(&person(act), &page, asked);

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
/// stays held until the hand lets go; otherwise it rejoins the simulation and settles. It also
/// stays while somebody else has pinned a page that the caller does not see; they are not told.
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
        page,
        hidden,
    }: Target,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("[Unpin] nodeUnpin: node_id={}", asked);
    let own_pins = &act.app_state.own_pins;
    let free = own_pins.unpinned(&person(act), &page, hidden);

    let app_state = act.app_state.clone();
    let fut = async move {
        if !free {
            return;
        }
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
    if !act.dragged_nodes.contains_key(&node_id) {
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
        let_go(act, node_id, false);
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
    use crate::actors::gpu::hold_registry::HoldRegistry;

    #[test]
    fn a_connection_may_hold_two_nodes_and_not_a_third() {
        let mut held = HashMap::new();
        assert!(may_hold(&held, 1));
        held.insert(1, Dragged::new("a".into(), 1));
        assert!(may_hold(&held, 2), "the second hand");
        held.insert(2, Dragged::new("b".into(), 2));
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
            let mut node = Node::new_with_id(page.into(), None);
            node.id = id;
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

    fn number(
        graph: &GraphData,
        asked: u32,
        page: Option<&str>,
        pubkey: Option<&str>,
        filter_on: bool,
    ) -> Option<u32> {
        node_meant(graph, asked, page, pubkey, filter_on).map(|target| target.node)
    }

    /// The hand holds page "a" as 40 and the other one page "b" as 7. Then the graph is loaded again.
    fn two_hands(new_number: &[(u32, u32)]) -> (HashMap<u32, Dragged>, HoldRegistry) {
        let mut engine = HoldRegistry::new();
        engine.hold(1, 40, [0.0; 3], Instant::now());
        engine.hold(1, 7, [0.0; 3], Instant::now());
        engine.renumber(&new_number.iter().copied().collect(), Instant::now());
        (
            HashMap::from([(40, "a"), (7, "b")].map(|(n, p)| (n, Dragged::new(p.into(), n)))),
            engine,
        )
    }

    /// Moves the drag that the message goes on with, and gives the node that moved.
    fn moved(
        (dragged, engine): &mut (HashMap<u32, Dragged>, HoldRegistry),
        asked: u32,
        page: Option<&str>,
    ) -> Option<u32> {
        let node = drag_under_way(dragged, asked, page)?.node;
        engine.hold(1, node, [5.0; 3], Instant::now());
        let at = |(_, at): &(&u32, &glam::Vec3)| at.x == 5.0;
        engine.positions().iter().find(at).map(|(&node, _)| node)
    }

    #[test]
    fn a_drag_goes_on_with_its_page_when_the_graph_shrinks_or_numbers_swap() {
        for new_number in [[(40, 3), (7, 2)], [(40, 7), (7, 40)]] {
            for (asked, page) in [(40, None), (40, Some("a")), (new_number[0].1, Some("a"))] {
                let node = moved(&mut two_hands(&new_number), asked, page);
                assert_eq!(node, Some(new_number[0].1), "{asked} {page:?}");
            }
        }
    }

    /// Whatever has the old number now, private or not, stays where it is.
    #[test]
    fn a_drag_whose_page_is_gone_or_private_now_moves_nothing() {
        for page in [None, Some("a")] {
            let mut hands = two_hands(&[(7, 40)]);
            assert_eq!(moved(&mut hands, 40, page), None);
            assert_eq!(hands.1.held_count(), 1, "the other hand keeps its page");
        }
    }

    /// The page in hand is removed, and "c" gets its number. The server has let go, and the client
    /// still sends the old number.
    #[test]
    fn a_number_that_was_let_go_never_moves_the_page_that_has_it_now() {
        let mut grabs = crate::handlers::socket_flow_handler::ended_grabs::EndedGrabs::default();
        let mut graph = three_pages();
        graph.nodes.remove(0);
        graph.nodes[1].id = 0;
        assert_eq!(number(&graph, 0, None, None, true), Some(0), "it is c's");
        grabs.add(0, Some("a".into()), true);
        assert_eq!(grabs.remains(0, None), Some(Remains::Refused));
        // One that only timed out goes on by its page, and there is none.
        grabs.add(0, Some("a".into()), false);
        let Some(Remains::Paused(page)) = grabs.remains(0, None) else {
            panic!("paused");
        };
        assert_eq!(number(&graph, 0, page.as_deref(), None, true), None);
        grabs.forget(0, None);
        assert_eq!(grabs.remains(0, None), None, "a new grab means c");
    }

    #[test]
    fn a_message_for_a_page_not_in_hand_goes_on_with_no_drag() {
        let (dragged, _) = two_hands(&[]);
        assert_eq!(drag_under_way(&dragged, 40, Some("c")), None);
        assert_eq!(drag_under_way(&dragged, 41, None), None);
    }

    #[test]
    fn a_page_is_found_whatever_number_the_client_has_for_it() {
        let graph = three_pages();
        for asked in [0, 1, 2, 7, u32::MAX] {
            assert_eq!(number(&graph, asked, Some("c"), None, true), Some(2));
        }
    }

    #[test]
    fn a_hidden_page_is_as_unknown_as_one_that_is_not_there() {
        let graph = three_pages();
        for asked in [0, 1, 2, 7] {
            for page in ["b", "gone"] {
                assert_eq!(number(&graph, asked, Some(page), None, true), None);
                assert_eq!(number(&graph, asked, Some(page), Some("me"), true), None);
            }
            assert_eq!(
                number(&graph, asked, Some("b"), Some("someone"), true),
                Some(1)
            );
            assert_eq!(number(&graph, asked, Some("b"), None, false), Some(1));
        }
    }

    /// A hidden page's number is no way round its name, and a number nobody has is answered alike.
    #[test]
    fn a_hidden_number_is_as_unknown_as_one_that_is_not_there() {
        let graph = three_pages();
        for asked in [1, 7] {
            assert_eq!(number(&graph, asked, None, None, true), None);
            assert_eq!(number(&graph, asked, None, Some("me"), true), None);
        }
        assert_eq!(number(&graph, 2, None, None, true), Some(2));
        assert_eq!(number(&graph, 1, None, Some("someone"), true), Some(1));
        assert_eq!(number(&graph, 1, None, None, false), Some(1));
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
