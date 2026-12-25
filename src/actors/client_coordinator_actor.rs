//! Client Coordinator Actor - WebSocket Communication Management
//!
//! Coordinates all client-related WebSocket communication:
//! - Client connection state and lifecycle
//! - **Per-client acknowledged position streaming** (ADR-2141): each client has its own stream
//!   state ([`ClientStream`]); a chunk of the nodes that changed since that client's last
//!   acknowledged positions is built and sent when the previous chunk is acknowledged (or times
//!   out). There is no global broadcast rate, bandwidth cap or token bucket: delivery follows
//!   each client's own round trip, and stops when every client holds the latest positions.
//! - Per-session entitlement (private nodes are never in a session's candidate set, and nothing
//!   is sent until the visibility policy has loaded)
//! - Telemetry

use actix::prelude::*;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use serde_json;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

// Import required types and messages
use crate::actors::client_filter::recompute_visible_nodes;
use crate::actors::messages::*;
use crate::actors::position_stream::{AnalyticsKey, ClientStream, StreamSettings};
use crate::telemetry::agent_telemetry::{get_telemetry_logger, CorrelationId};
use crate::utils::binary_protocol::{encode_position_frame, NodeClassFlags, NodeClassIds};
use crate::utils::socket_flow_messages::BinaryNodeDataClient;
use crate::utils::visible_ids::VisibleIds;
use visionclaw_domain::models::graph::GraphData;

#[derive(Debug, Clone)]
pub struct ClientState {
    pub client_id: usize,
    /// ADR-090 A6-S4: erased recipients replace `Addr<SocketFlowServer>` so
    /// this actor (inner ring) no longer depends on the handler (outer ring).
    pub addr: ClientRecipients,
    pub connected_at: Instant,
    pub last_update: Instant,
    pub pubkey: Option<String>,
    pub is_power_user: bool,
    /// What the session may be sent of a restricted broadcast; replaced on
    /// every authentication.
    pub read_access: SessionReadAccess,
    pub filter: ClientFilter,
    /// Counts changes to what decides this client's node set (filter, identity, stored scope), so
    /// a set computed off the actor from older inputs is recognised and dropped.
    pub scope_version: u64,

    /// The graph changed, or a filter change failed, and the counts of this client have not been sent
    /// since.
    counts_due: bool,
    /// How often in a row this client was left without a node set by a failure.
    scope_failures: u32,
    /// Per-user settings override. When set, the client has customised
    /// settings that differ from the global defaults. For the MVP this is
    /// stored and returned to the client on reconnect; actual per-user
    /// GPU computation is a follow-up.
    pub settings_override: Option<crate::config::AppFullSettings>,
    /// Whether this client authenticated with an ephemeral (dev-mode) identity
    pub ephemeral_session: bool,
    /// When the client's mailbox was first found full in the current run of
    /// congested broadcasts; `None` once a broadcast reaches it again. A
    /// client congested for longer than `addr.stall_timeout` is evicted.
    pub congested_since: Option<Instant>,
    /// The revision of the graph last sent to this client in answer to a `filter_update`.
    pub last_graph_sent: Option<String>,
    /// What this client has acknowledged and the chunk in flight (ADR-2141).
    pub stream: ClientStream,
}

impl ClientState {
    /// With no positions to send, a congested client is tried with an empty frame, which its
    /// session drops. If the mailbox takes it the client is reading again and its clock stops; if
    /// it is still full the clock runs on. Having nothing to send is no sign that a client reads:
    /// other frames (agent actions, text) still pile up in front of one that does not.
    fn check_recovered(&mut self) {
        if self.congested_since.is_some()
            && self
                .addr
                .binary
                .try_send(SendToClientBinary(Vec::new()))
                .is_ok()
        {
            self.congested_since = None;
        }
    }
}

/// Recompute the set of nodes one client is streamed, for an answer that carries the graph itself:
/// the visibility gate for that client's identity first (the same `visible_subgraph` the `/wss`
/// initial load and the REST graph reads use), then the client's own node filter over that view.
/// Returns the view. [`compute_node_sets`] gives the same set without one.
pub(crate) fn recompute_scope(
    filter: &mut ClientFilter,
    graph_data: &Arc<GraphData>,
    caller_pubkey: Option<&str>,
    visibility_filter_on: bool,
) -> Arc<GraphData> {
    let view = visionclaw_domain::utils::visibility_filter::visible_subgraph(
        graph_data,
        caller_pubkey,
        visibility_filter_on,
    );
    crate::actors::client_filter::recompute_filtered_nodes(filter, &view);
    view
}

/// The graph a `filter_update` reply carries for one client: the part of its `view` in its scope
/// ([`recompute_scope`] gives both), so private nodes not owned by the caller, their edges and
/// their names in visible metadata never leave.
fn graph_in_scope(
    filter: &ClientFilter,
    view: &GraphData,
) -> (
    Vec<crate::utils::socket_flow_messages::InitialNodeData>,
    Vec<crate::utils::socket_flow_messages::InitialEdgeData>,
) {
    use crate::utils::socket_flow_messages::{InitialEdgeData, InitialNodeData};
    let nodes = view
        .nodes
        .iter()
        .filter(|n| filter.admits(n.id))
        .map(|node| InitialNodeData {
            id: node.id,
            metadata_id: node.metadata_id.clone(),
            label: node.label.clone(),
            x: node.data.x,
            y: node.data.y,
            z: node.data.z,
            vx: node.data.vx,
            vy: node.data.vy,
            vz: node.data.vz,
            owl_class_iri: node.owl_class_iri.clone(),
            node_type: node.node_type.clone(),
            did_nostr: node.metadata.get("did_nostr").cloned(),
            metadata: node.metadata.clone(),
        })
        .collect();
    let edges = view
        .edges
        .iter()
        .filter(|e| filter.admits(e.source) && filter.admits(e.target))
        .map(|edge| InitialEdgeData {
            id: edge.id.clone(),
            source_id: edge.source,
            target_id: edge.target,
            weight: Some(edge.weight),
            edge_type: edge.edge_type.clone(),
            inferred: crate::services::inferred_edge_materialiser::edge_is_inferred(edge),
        })
        .collect();
    (nodes, edges)
}

/// The graph a client with this filter and identity is answered with (the parity tests' view of
/// the reply).
#[cfg(test)]
pub(crate) fn filter_update_reply(
    filter: &mut ClientFilter,
    graph_data: &Arc<GraphData>,
    caller_pubkey: Option<&str>,
    visibility_filter_on: bool,
) -> (
    Vec<crate::utils::socket_flow_messages::InitialNodeData>,
    Vec<crate::utils::socket_flow_messages::InitialEdgeData>,
) {
    let view = recompute_scope(filter, graph_data, caller_pubkey, visibility_filter_on);
    graph_in_scope(filter, &view)
}

/// Names the graph [`graph_in_scope`] gives, positions apart (the stream carries those).
///
/// `epoch` changes with every graph change and server start, so a graph that changes and changes
/// back gets a new name: the client may have fetched the one in between over REST. The digest
/// covers a change the coordinator has not been told of, and what this caller may see of it.
fn topology_revision(epoch: &str, filter: &ClientFilter, view: &GraphData) -> String {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    /// Feeds the digest in large blocks: the fields are a few bytes each.
    struct Fields(std::io::BufWriter<Sha256>);
    impl Fields {
        fn raw(&mut self, bytes: &[u8]) {
            self.0
                .write_all(bytes)
                .expect("a digest accepts every write");
        }
        /// Length first, so that adjacent fields cannot run into each other.
        fn text(&mut self, text: &str) {
            self.raw(&(text.len() as u64).to_le_bytes());
            self.raw(text.as_bytes());
        }
        fn optional(&mut self, text: Option<&str>) {
            self.raw(&[u8::from(text.is_some())]);
            self.text(text.unwrap_or_default());
        }
    }

    let mut h = Fields(std::io::BufWriter::with_capacity(1 << 16, Sha256::new()));
    for node in view.nodes.iter().filter(|n| filter.admits(n.id)) {
        h.raw(b"n");
        h.raw(&node.id.to_le_bytes());
        h.text(&node.metadata_id);
        h.text(&node.label);
        h.optional(node.owl_class_iri.as_deref());
        h.optional(node.node_type.as_deref());
        let mut metadata: Vec<_> = node.metadata.iter().collect();
        metadata.sort_unstable();
        h.raw(&(metadata.len() as u64).to_le_bytes());
        for (key, value) in metadata {
            h.text(key);
            h.text(value);
        }
    }
    for edge in &view.edges {
        if !(filter.admits(edge.source) && filter.admits(edge.target)) {
            continue;
        }
        h.raw(b"e");
        h.text(&edge.id);
        h.raw(&edge.source.to_le_bytes());
        h.raw(&edge.target.to_le_bytes());
        h.raw(&edge.weight.to_le_bytes());
        h.optional(edge.edge_type.as_deref());
        h.raw(&[u8::from(
            crate::services::inferred_edge_materialiser::edge_is_inferred(edge),
        )]);
    }
    let digest =
        h.0.into_inner()
            .expect("a digest accepts every write")
            .finalize();
    let digest: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{epoch}-{digest}")
}

/// Whether the client certainly still holds the graph `revision` names, so that its reply can be
/// counts alone. Any doubt is a no: a wrong yes leaves it with an old graph.
///
/// Every connection is first sent a load of at most `connect_load_limit` nodes, which a client
/// applies when it is no smaller than what it holds. That is harmless only if the load is smaller,
/// or is the whole view (clients drop linked-page stubs themselves). With removal in effect a
/// client takes a smaller load too, so then the graph is always sent.
fn holds_graph(
    client: &ClientState,
    held: &HeldTopology,
    revision: &str,
    view_nodes: usize,
) -> bool {
    let connect_load = view_nodes.min(held.connect_load_limit);
    held.revision == revision
        && client
            .last_graph_sent
            .as_deref()
            .is_none_or(|sent| sent == revision)
        && !(client.filter.enabled && client.filter.server_remove)
        && (connect_load < client.filter.visible_nodes() || connect_load == view_nodes)
}

/// The `filter_update_success` frame that carries a client's filter counts once its recompute
/// is done: `visible_nodes` streamed of `total_nodes` in its graph view (ADR-2192). `revision`
/// names the graph the client now holds; it is given only in the reply to a `filter_update`.
pub(crate) fn filter_counts_message(
    visible: usize,
    total: usize,
    revision: Option<&str>,
) -> String {
    let mut data = serde_json::json!({ "visible_nodes": visible, "total_nodes": total });
    if let Some(revision) = revision {
        data["topologyRevision"] = revision.into();
    }
    serde_json::json!({ "type": "filter_update_success", "data": data }).to_string()
}

/// The `filter_update_error` frame sent when a filter recompute could not read the graph, so
/// the client's "Showing N of M" says why instead of keeping a stale count (ADR-2192).
pub(crate) fn filter_counts_error_message(reason: &str) -> String {
    serde_json::json!({
        "type": "filter_update_error",
        "data": { "error": reason }
    })
    .to_string()
}

/// A client's node set to compute: what decides it, and the version of that.
struct NodeSetInputs {
    client_id: usize,
    version: u64,
    pubkey: Option<String>,
    filter: ClientFilter,
}

/// The node sets of these clients over `graph`, left in their filters. Which nodes an identity may
/// see is asked once. No view of the graph is built: the stream names nodes by number and carries no
/// text.
fn compute_node_sets(clients: &mut [NodeSetInputs], graph: &GraphData, visibility_filter_on: bool) {
    let mut by_identity: HashMap<Option<String>, VisibleIds> = HashMap::new();
    for client in clients {
        let visible = by_identity.entry(client.pubkey.clone()).or_insert_with(|| {
            VisibleIds::of(graph, client.pubkey.as_deref(), visibility_filter_on)
        });
        recompute_visible_nodes(&mut client.filter, graph, visible);
    }
}

/// Per-client filter settings for graph visibility
#[derive(Debug, Clone)]
pub struct ClientFilter {
    pub enabled: bool,
    pub quality_threshold: f64,
    pub authority_threshold: f64,
    pub filter_by_quality: bool,
    pub filter_by_authority: bool,
    pub filter_mode: FilterMode,
    pub max_nodes: Option<usize>,
    /// The nodes this client is streamed, whether or not `enabled` is set (the population scope
    /// always applies). `None` means not computed yet: nothing is streamed until it is.
    pub filtered_node_ids: Option<HashSet<u32>>,
    pub include_linked_pages: bool,
    /// The client said itself whether it wants linked pages, so the stored setting no longer
    /// decides.
    pub states_linked_pages: bool,
    /// Opt-in: remove nodes that fail the quality / authority predicates from
    /// this client's stream. Off, the predicates only grey on the client
    /// (ADR-2183 D2) and the server applies the population scope alone.
    pub server_remove: bool,
    /// Nodes the last recompute found in scope (after the visibility gate and
    /// the population scope, before predicate removal and the cap): what this
    /// client receives with no removal, the "of M" in "showing N of M" (ADR-2192).
    pub considered_nodes: usize,
}

impl ClientFilter {
    /// Whether the client may be sent this node. False for every node until the set is computed.
    pub fn admits(&self, id: u32) -> bool {
        self.filtered_node_ids
            .as_ref()
            .is_some_and(|ids| ids.contains(&id))
    }

    /// How many nodes the client is streamed.
    pub fn visible_nodes(&self) -> usize {
        self.filtered_node_ids.as_ref().map_or(0, HashSet::len)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FilterMode {
    And,
    Or,
}

impl Default for ClientFilter {
    fn default() -> Self {
        Self {
            // The shipped node-filter defaults (NodeFilterSettings::default()).
            // A fresh client is never thinned: removal needs `server_remove`.
            enabled: false,
            quality_threshold: 0.4,
            authority_threshold: 0.5,
            filter_by_quality: true,
            filter_by_authority: false,
            filter_mode: FilterMode::Or,
            max_nodes: None,
            filtered_node_ids: None,
            include_linked_pages: false,
            states_linked_pages: false,
            server_remove: false,
            considered_nodes: 0,
        }
    }
}

impl std::str::FromStr for FilterMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "and" => Ok(FilterMode::And),
            "or" => Ok(FilterMode::Or),
            _ => Err(format!("Invalid filter mode: {}", s)),
        }
    }
}

/// ADR-031 item 5: Result returned by broadcast methods.
///
/// `sent` is the number of clients that accepted the message.
///
/// `congested_clients` are clients whose socket-actor mailbox was full, so
/// this one frame was skipped for them. They stay registered: position frames
/// are full latest-wins snapshots, so the next frame that fits supersedes the
/// skipped one. A peer that has gone away stops answering pings and is closed
/// after `system.websocket.heartbeatTimeout`
/// (`socket_flow_handler/heartbeat.rs`); its `stopped()` sends
/// `UnregisterClient`. A peer that stays connected but never reads is
/// evicted once it has been congested for `stall_timeout` (its heartbeat
/// timeout): `ClientManager::evict_stalled` closes its transport, because the
/// session actor does not run while the dispatcher is blocked on its writes.
///
/// `closed_clients` are clients whose socket actor has stopped. Callers MUST
/// evict these under a write lock AFTER releasing any read lock held during
/// the broadcast (see `ClientCoordinatorActor::settle_broadcast_result`).
#[derive(Debug, Default)]
pub struct BroadcastResult {
    pub sent: usize,
    /// Bytes handed to clients' mailboxes.
    pub bytes: usize,
    /// Clients that accepted the message. A client in none of the lists was not tried.
    pub delivered_clients: Vec<usize>,
    pub congested_clients: Vec<usize>,
    pub closed_clients: Vec<usize>,
}

impl BroadcastResult {
    /// Try to hand `data` to one client and record the outcome.
    fn deliver_binary(&mut self, client_id: usize, client_state: &ClientState, data: Vec<u8>) {
        let len = data.len();
        match client_state.addr.binary.try_send(SendToClientBinary(data)) {
            Ok(()) => {
                self.sent += 1;
                self.bytes += len;
                self.delivered_clients.push(client_id);
            }
            // Full = the socket actor has not drained its mailbox yet (the peer
            // is momentarily not reading). Skip this frame for it; evicting it
            // here would silence an open socket for good.
            Err(actix::prelude::SendError::Full(_)) => {
                self.congested_clients.push(client_id);
            }
            Err(actix::prelude::SendError::Closed(_)) => {
                self.closed_clients.push(client_id);
            }
        }
    }
}

/// Everything a pump needs, borrowed from the coordinator for the duration of one call.
pub struct PumpContext<'a> {
    pub cache: &'a HashMap<u32, BinaryNodeDataClient>,
    pub nta: &'a crate::actors::messages::NodeTypeArrays,
    pub classes: &'a NodeClassFlags,
    pub settings: &'a StreamSettings,
    pub analytics:
        Option<&'a std::collections::HashMap<u32, crate::utils::binary_protocol::NodeAnalytics>>,
    pub now: Instant,
}

pub struct ClientManager {
    pub clients: HashMap<usize, ClientState>,
    pub next_id: usize,
    pub total_connections: usize,
    pub active_connections: usize,
}

/// Helper to convert RwLock poison errors to ActorError
fn handle_rwlock_error<T>(
    result: Result<T, std::sync::PoisonError<T>>,
) -> Result<T, crate::errors::ActorError> {
    result.map_err(|_| crate::errors::ActorError::RuntimeFailure {
        actor_name: "ClientCoordinatorActor".to_string(),
        reason: "RwLock poisoned - a thread panicked while holding the lock".to_string(),
    })
}

impl ClientManager {
    pub fn new() -> Self {
        Self {
            clients: HashMap::new(),
            next_id: 1,
            total_connections: 0,
            active_connections: 0,
        }
    }

    pub fn register_client(&mut self, addr: ClientRecipients) -> usize {
        let client_id = self.next_id;
        self.next_id += 1;

        let now = Instant::now();
        let client_state = ClientState {
            client_id,
            addr,
            connected_at: now,
            last_update: now,
            pubkey: None,
            is_power_user: false,
            read_access: SessionReadAccess::default(),
            filter: ClientFilter::default(),
            scope_version: 0,
            counts_due: false,
            scope_failures: 0,
            settings_override: None,
            ephemeral_session: false,
            congested_since: None,
            last_graph_sent: None,
            stream: ClientStream::new(),
        };

        self.clients.insert(client_id, client_state);
        self.total_connections += 1;
        self.active_connections = self.clients.len();

        debug!(
            "Client {} registered. Total active: {}",
            client_id, self.active_connections
        );
        client_id
    }

    pub fn get_client_mut(&mut self, client_id: usize) -> Option<&mut ClientState> {
        self.clients.get_mut(&client_id)
    }

    pub fn get_client(&self, client_id: usize) -> Option<&ClientState> {
        self.clients.get(&client_id)
    }

    /// Track congestion from one broadcast: start the clock for clients whose mailbox was full,
    /// stop it for clients it reached. A client that was not tried keeps its clock: another
    /// client's acknowledgement says nothing about this one. (The clock also stops on an
    /// acknowledgement, and when there is nothing to send but the mailbox has room again
    /// ([`ClientState::check_recovered`]), so a client that recovered and then went quiet is not
    /// evicted for a stall that is over.)
    pub fn record_congestion(&mut self, result: &BroadcastResult, now: Instant) {
        for id in &result.congested_clients {
            if let Some(client) = self.clients.get_mut(id) {
                client.congested_since.get_or_insert(now);
            }
        }
        for id in &result.delivered_clients {
            if let Some(client) = self.clients.get_mut(id) {
                client.congested_since = None;
            }
        }
    }

    /// No client can be sent positions at present: see which congested ones have recovered.
    fn nothing_to_stream(&mut self) {
        for client in self.clients.values_mut() {
            client.check_recovered();
        }
    }

    /// Evict every client that has stayed congested for its stall timeout:
    /// unregister it, close its transport (the session actor cannot run while
    /// its peer is not reading) and queue a close for the session. Returns the
    /// evicted ids.
    pub fn evict_stalled(&mut self, now: Instant) -> Vec<usize> {
        let stalled: Vec<usize> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.congested_since.is_some_and(|since| {
                    now.saturating_duration_since(since) >= c.addr.stall_timeout
                })
            })
            .map(|(id, _)| *id)
            .collect();
        for id in &stalled {
            if let Some(client) = self.clients.remove(id) {
                warn!(
                    "[ClientCoordinator] Client {} congested for {:?} (stall timeout) — evicting and closing",
                    id, client.addr.stall_timeout
                );
                client.addr.close.do_send(CloseClientSession {
                    reason: "not reading (stall timeout)".to_string(),
                });
                if let Some(transport) = &client.addr.transport {
                    transport.close();
                }
            }
        }
        self.active_connections = self.clients.len();
        stalled
    }

    pub fn unregister_client(&mut self, client_id: usize) -> bool {
        if self.clients.remove(&client_id).is_some() {
            self.active_connections = self.clients.len();
            debug!(
                "Client {} unregistered. Total active: {}",
                client_id, self.active_connections
            );
            true
        } else {
            warn!("Attempted to unregister non-existent client {}", client_id);
            false
        }
    }

    pub fn update_client_timestamp(&mut self, client_id: usize) {
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.last_update = Instant::now();
        }
    }

    /// Hand raw bytes to every client: how the tests fill a mailbox.
    #[cfg(test)]
    fn broadcast_to_all(&self, data: Vec<u8>) -> BroadcastResult {
        let mut result = BroadcastResult::default();
        for (&client_id, client_state) in &self.clients {
            result.deliver_binary(client_id, client_state, data.clone());
        }
        result
    }

    /// Fan agent actions (`0x23`) out to every client, each frame holding only the actions whose
    /// KG target that client may see (ADR-060): the private-node drop-set is computed once per
    /// identity, exactly as the position stream does. With the filter on and no classification
    /// yet, nothing is sent (fail closed). A client whose filtered batch is empty gets no frame.
    pub fn broadcast_agent_actions(
        &self,
        events: &[crate::utils::binary_protocol::AgentActionEvent],
        nta: &crate::actors::messages::NodeTypeArrays,
    ) -> BroadcastResult {
        let mut result = BroadcastResult::default();
        let policy_on = visionclaw_domain::utils::visibility_filter::filter_enabled();
        if events.is_empty() || (policy_on && !nta.loaded) {
            return result;
        }
        let entitlement_on = policy_on && !nta.private_nodes.is_empty();
        let mut frames: HashMap<Option<String>, Option<Vec<u8>>> = HashMap::new();
        for (&client_id, client) in &self.clients {
            let frame = frames.entry(client.pubkey.clone()).or_insert_with(|| {
                let hidden = entitlement_on.then(|| {
                    visionclaw_domain::utils::visibility_filter::compute_private_opaque_ids(
                        &nta.private_nodes,
                        client.pubkey.as_deref(),
                    )
                });
                let kept: Vec<crate::utils::binary_protocol::AgentActionEvent> = events
                    .iter()
                    .filter(|e| {
                        hidden
                            .as_ref()
                            .is_none_or(|h| !h.contains(&e.target_node_id))
                    })
                    .cloned()
                    .collect();
                (!kept.is_empty())
                    .then(|| crate::utils::binary_protocol::encode_agent_actions(&kept))
            });
            if let Some(frame) = frame {
                result.deliver_binary(client_id, client, frame.clone());
            }
        }
        result
    }

    /// Send the next chunk to every client that is due one (ADR-2141). Called when new positions
    /// arrive and from the safety timer.
    pub fn pump_all(&mut self, cx: &PumpContext<'_>, seq: &mut u64) -> BroadcastResult {
        let mut result = BroadcastResult::default();
        if cx.cache.is_empty() {
            self.nothing_to_stream();
            return result;
        }
        // Fail closed: with the visibility filter on, "no classification has arrived yet" must not
        // read as "no node is private". Until a real snapshot is in hand nothing is sent.
        let policy_on = visionclaw_domain::utils::visibility_filter::filter_enabled();
        if policy_on && !cx.nta.loaded {
            log::warn!(
                "positions withheld: node classification (visibility policy) has not arrived yet"
            );
            self.nothing_to_stream();
            return result;
        }
        let mut drop_sets: HashMap<Option<String>, std::collections::HashSet<u32>> = HashMap::new();
        let ids: Vec<usize> = self.clients.keys().copied().collect();
        for id in ids {
            self.pump_one(id, cx, seq, policy_on, &mut drop_sets, &mut result);
        }
        result
    }

    /// Send the next chunk to one client if it is due one (after its acknowledgement).
    pub fn pump_client(
        &mut self,
        client_id: usize,
        cx: &PumpContext<'_>,
        seq: &mut u64,
    ) -> BroadcastResult {
        let mut result = BroadcastResult::default();
        if cx.cache.is_empty() {
            return result;
        }
        let policy_on = visionclaw_domain::utils::visibility_filter::filter_enabled();
        if policy_on && !cx.nta.loaded {
            return result;
        }
        let mut drop_sets = HashMap::new();
        self.pump_one(client_id, cx, seq, policy_on, &mut drop_sets, &mut result);
        result
    }

    fn pump_one(
        &mut self,
        client_id: usize,
        cx: &PumpContext<'_>,
        seq: &mut u64,
        policy_on: bool,
        drop_sets: &mut HashMap<Option<String>, std::collections::HashSet<u32>>,
        result: &mut BroadcastResult,
    ) {
        let Some(client) = self.clients.get_mut(&client_id) else {
            return;
        };
        // Nothing is sent, and nothing the client holds is forgotten, until its set is computed.
        let Some(allowed) = client.filter.filtered_node_ids.as_ref() else {
            client.check_recovered();
            return;
        };
        if client.stream.is_waiting(cx.now, cx.settings.ack_timeout) {
            return;
        }
        // Entitlement (ADR-060): the private-node drop-set for this session's identity, computed
        // once per distinct identity per pump. A candidate set that never contains a private node
        // means a frame can never carry one.
        let entitlement_on = policy_on && !cx.nta.private_nodes.is_empty();
        let hidden = if entitlement_on {
            let key = client.pubkey.clone();
            Some(&*drop_sets.entry(key).or_insert_with(|| {
                visionclaw_domain::utils::visibility_filter::compute_private_opaque_ids(
                    &cx.nta.private_nodes,
                    client.pubkey.as_deref(),
                )
            }))
        } else {
            None
        };
        let visible = |id: u32| allowed.contains(&id) && hidden.is_none_or(|h| !h.contains(&id));

        // The analytics a record carries are part of what a client holds: a re-clustered node is
        // news even if it did not move.
        let analytics_key = |id: u32| -> AnalyticsKey {
            cx.analytics.and_then(|m| m.get(&id)).map_or([0; 4], |a| {
                [
                    a.cluster_id,
                    a.community_id,
                    a.anomaly.to_bits(),
                    a.centrality.to_bits(),
                ]
            })
        };

        // What this client is no longer entitled to (a node turned private, the session changed
        // identity) or that left the graph is forgotten, so the acknowledged state cannot grow
        // without bound or keep believing it holds a node it should no longer be sent.
        client
            .stream
            .retain_nodes(&|id| cx.cache.contains_key(&id) && visible(id));

        let ids = client
            .stream
            .plan(cx.cache, &visible, &analytics_key, cx.settings);
        if ids.is_empty() {
            client.check_recovered();
            return;
        }
        let chunk: Vec<BinaryNodeDataClient> = ids
            .iter()
            .filter_map(|i| cx.cache.get(i).copied())
            .collect();
        *seq += 1;
        // The sequence names the chunk: clients echo it in their acknowledgement, and the XR
        // client's freshness gate requires it to increase on a connection. Slot 28 (path distance)
        // is not fed by the live stream.
        let frame = encode_position_frame(*seq, &chunk, cx.classes, None, cx.analytics);
        let before = result.sent;
        result.deliver_binary(client_id, client, frame);
        if result.sent > before {
            client
                .stream
                .record_sent(*seq, cx.now, &chunk, &analytics_key);
        } else {
            // Not delivered (mailbox full or closed): the sequence number is simply skipped.
            // Nothing is in flight, so the same nodes are planned again next time.
        }
    }

    /// The client acknowledged chunk `seq`. Returns the number of nodes acknowledged.
    pub fn acknowledge(&mut self, client_id: usize, seq: u64) -> Option<usize> {
        let client = self.clients.get_mut(&client_id)?;
        // Even a late acknowledgement shows that the client is reading.
        client.congested_since = None;
        client.stream.acknowledge(seq)
    }

    /// Hand `message` to the sessions `audience` admits. Returns how many.
    pub fn broadcast_message(&self, message: String, audience: BroadcastAudience) -> usize {
        let mut broadcast_count = 0;
        for client_state in self.clients.values() {
            if !audience.admits(client_state.read_access) {
                continue;
            }
            client_state
                .addr
                .text
                .do_send(SendToClientText(message.clone()));
            broadcast_count += 1;
        }
        broadcast_count
    }

    pub fn get_client_count(&self) -> usize {
        self.clients.len()
    }

    /// ADR-2134 same-user relay: hand `message` to every session authenticated
    /// as exactly `pubkey`, except `exclude`. Sessions with no pubkey or a
    /// different one never receive it. Returns the delivery count.
    pub fn relay_text_to_pubkey(
        &self,
        pubkey: &str,
        exclude: Option<usize>,
        message: &str,
    ) -> usize {
        if pubkey.is_empty() {
            return 0;
        }
        let mut n = 0;
        for (&id, client) in &self.clients {
            if Some(id) == exclude || client.pubkey.as_deref() != Some(pubkey) {
                continue;
            }
            if client
                .addr
                .text
                .try_send(SendToClientText(message.to_owned()))
                .is_ok()
            {
                n += 1;
            }
        }
        n
    }
}

impl Default for ClientManager {
    fn default() -> Self {
        Self::new()
    }
}

/// `includeLinkedPages` of the stored `nodeFilter` setting, or its shipped default.
async fn stored_linked_page_scope(repo: &crate::adapters::SqliteSettingsRepository) -> bool {
    use crate::ports::settings_repository::{SettingValue, SettingsRepository};
    use crate::settings::models::NodeFilterSettings;
    let stored = match repo.get_setting("node_filter").await {
        Ok(Some(SettingValue::Json(json))) => serde_json::from_value(json)
            .map_err(|e| {
                warn!(
                    "Stored node filter not understood, using the default: {}",
                    e
                )
            })
            .ok(),
        Ok(_) => None,
        Err(e) => {
            warn!("Stored node filter not read, using the default: {}", e);
            None
        }
    };
    stored
        .unwrap_or_else(NodeFilterSettings::default)
        .include_linked_pages
}

/// How long after a failed graph read or computation the clients still without a node set are tried
/// again.
const SCOPE_RETRY: Duration = Duration::from_secs(1);

/// How long a graph read may take before it counts as failed.
const GRAPH_READ_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 30 });

/// [`SCOPE_RETRY`], doubled for each failure in a row before this one, up to 16 times as long.
fn scope_retry_pause(failed_before: u32) -> Duration {
    SCOPE_RETRY * (1 << failed_before.min(4))
}

pub struct ClientCoordinatorActor {
    client_manager: Arc<RwLock<ClientManager>>,

    /// Where the current graph is read from (the graph supervisor).
    graph_source: Option<Recipient<GetGraphData>>,

    /// Counts graph changes. A graph read that spans one is stale and is repeated.
    graph_generation: u64,

    /// Distinguishes this run of the server in a topology revision.
    run_id: String,

    /// A refresh of every client's node set is on its way.
    refresh_pending: bool,

    /// The scheduled retry for the clients without a node set, and when it comes.
    retry: Option<(SpawnHandle, Instant)>,

    /// Lets a test hold a computation of node sets.
    #[cfg(test)]
    held: Option<Arc<tests::Held>>,

    /// Chunk sequence counter: each chunk sent to any client takes the next number, so a client
    /// sees strictly increasing sequences and echoes the one it received in its acknowledgement.
    broadcast_sequence: u64,

    /// Stored stream settings (`physics.streamChunkNodes` / `streamMoveThreshold` /
    /// `streamAckTimeoutMs`), applied live by `ConfigureStream`.
    stream_settings: StreamSettings,

    // Settings repository for loading/saving user filters (Oxigraph migration: ADR-11)
    settings_repository: Option<Arc<crate::adapters::SqliteSettingsRepository>>,

    /// `includeLinkedPages` of the stored `nodeFilter` setting: the scope of a session that has not
    /// stated its own. A headset only sends a filter when its quality toggle is used.
    stored_linked_pages: bool,

    /// The latest display position of every node in the graph.
    position_cache: HashMap<u32, BinaryNodeDataClient>,

    /// The class of every node in the current graph, from the last classification snapshot: the
    /// flag bits of a streamed id. A node the physics leaves out keeps its last position only
    /// while it is listed here.
    node_classes: NodeClassFlags,

    /// Chunks delivered to clients' mailboxes, and their bytes.
    broadcast_count: u64,
    bytes_sent: u64,

    connection_stats: ConnectionStats,

    /// Cached node type arrays from GraphStateActor for binary protocol flags
    node_type_arrays: crate::actors::messages::NodeTypeArrays,

    /// Shared node analytics data (NodeAnalytics) per node
    node_analytics: crate::services::node_analytics::SharedNodeAnalytics,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionStats {
    pub total_registrations: usize,
    pub total_unregistrations: usize,
    pub current_clients: usize,
    pub peak_clients: usize,
    pub average_session_duration: Duration,
}

impl ClientCoordinatorActor {
    /// ADR-031 item 5: act on a broadcast's outcome. Closed clients are
    /// evicted; congested clients only had this frame skipped and stay
    /// registered (see `BroadcastResult`). `site` names the broadcast path
    /// in the log line.
    fn settle_broadcast_result(&self, result: &BroadcastResult, site: &str) {
        for id in &result.congested_clients {
            debug!(
                "[ClientCoordinator] Client {} mailbox full — skipped one frame ({})",
                id, site
            );
        }
        if let Ok(mut manager) = self.client_manager.write() {
            let now = Instant::now();
            manager.record_congestion(result, now);
            manager.evict_stalled(now);
            for id in &result.closed_clients {
                warn!(
                    "[ClientCoordinator] Evicting closed client {} ({})",
                    id, site
                );
                manager.unregister_client(*id);
            }
        }
    }

    pub fn new() -> Self {
        use visionclaw_domain::types::physics_config::{
            DEFAULT_STREAM_ACK_TIMEOUT_MS, DEFAULT_STREAM_CHUNK_NODES,
            DEFAULT_STREAM_MOVE_THRESHOLD,
        };
        Self {
            client_manager: Arc::new(RwLock::new(ClientManager::new())),
            graph_source: None,
            graph_generation: 0,
            run_id: uuid::Uuid::new_v4().simple().to_string(),
            refresh_pending: false,
            retry: None,
            #[cfg(test)]
            held: None,
            broadcast_sequence: 0,
            stream_settings: StreamSettings {
                chunk_nodes: DEFAULT_STREAM_CHUNK_NODES as usize,
                move_threshold: DEFAULT_STREAM_MOVE_THRESHOLD,
                ack_timeout: Duration::from_millis(u64::from(DEFAULT_STREAM_ACK_TIMEOUT_MS)),
            },
            settings_repository: None,
            stored_linked_pages: false,
            position_cache: HashMap::new(),
            node_classes: NodeClassFlags::default(),
            broadcast_count: 0,
            bytes_sent: 0,
            connection_stats: ConnectionStats::default(),
            node_type_arrays: crate::actors::messages::NodeTypeArrays::default(),
            node_analytics: Default::default(),
        }
    }

    /// Set the shared node analytics map (NodeAnalytics)
    pub fn set_node_analytics(
        &mut self,
        analytics: crate::services::node_analytics::SharedNodeAnalytics,
    ) {
        self.node_analytics = analytics;
        info!("Node analytics configured for ClientCoordinatorActor");
    }

    /// Set the GPU compute actor address for backpressure acknowledgements
    pub fn set_settings_repository(
        &mut self,
        repo: Arc<crate::adapters::SqliteSettingsRepository>,
    ) {
        self.settings_repository = Some(repo);
        info!("SQLite settings repository configured for ClientCoordinatorActor");
    }

    /// Set where the current graph is read from.
    pub fn set_graph_source(&mut self, source: Recipient<GetGraphData>) {
        self.graph_source = Some(source);
        debug!("Graph source set in client coordinator");
    }

    /// Read the current graph and hand it, or why it could not be read, to `then`. A read that
    /// spans a graph change is repeated, so `then` never sees a graph older than the last change.
    ///
    /// The supervisor answers with an empty graph, not an error, while its graph actor is missing
    /// or does not reply. An empty graph is therefore taken as real only if the classification
    /// lists no nodes either; otherwise it is a failed read, to be retried.
    fn with_graph<F>(&mut self, ctx: &mut Context<Self>, then: F)
    where
        F: FnOnce(&mut Self, Result<Arc<GraphData>, String>, &mut Context<Self>) + 'static,
    {
        let Some(source) = self.graph_source.clone() else {
            then(self, Err("graph service not available".to_string()), ctx);
            return;
        };
        let generation = self.graph_generation;
        ctx.spawn(
            async move {
                match source.send(GetGraphData).timeout(GRAPH_READ_LIMIT).await {
                    Ok(Ok(graph)) => Ok(graph),
                    Ok(Err(e)) => Err(format!("graph could not be read: {}", e)),
                    Err(e) => Err(format!("graph service did not answer: {}", e)),
                }
            }
            .into_actor(self)
            .map(move |graph: Result<Arc<GraphData>, String>, act, ctx| {
                if act.graph_generation != generation {
                    act.with_graph(ctx, then);
                    return;
                }
                let graph = graph.and_then(|g| {
                    if g.nodes.is_empty() && !act.node_classes.is_empty() {
                        Err("graph service gave no graph".to_string())
                    } else {
                        Ok(g)
                    }
                });
                then(act, graph, ctx);
            }),
        );
    }

    /// Compute one client's node set and start its stream.
    fn refresh_client_scope(&mut self, client_id: usize, ctx: &mut Context<Self>) {
        self.with_graph(ctx, move |act, graph, ctx| match graph {
            Ok(graph) => act.compute_scopes(Some(client_id), graph, ctx),
            Err(e) => act.client_scope_failed(client_id, &e, ctx),
        });
    }

    fn client_scope_failed(&mut self, client_id: usize, reason: &str, ctx: &mut Context<Self>) {
        // Any set it has was computed for its previous identity. `None` is what the retry looks for.
        if let Ok(mut manager) = self.client_manager.write() {
            if let Some(client) = manager.get_client_mut(client_id) {
                client.filter.filtered_node_ids = None;
            }
        }
        self.scope_failed(Some(client_id), reason, ctx);
    }

    /// Compute the node set of one client, or of all, from `graph` and start the streams.
    ///
    /// It runs on a blocking thread and holds no lock: every client's chunks and acknowledgements go
    /// through this actor. If the graph changes meanwhile it is done again; the sets of the old graph
    /// are void from that moment ([`UpdateNodeTypeArrays`]). A client whose filter or identity changed
    /// meanwhile is left to the computation that this change started, and one that has gone is
    /// forgotten.
    fn compute_scopes(
        &mut self,
        only: Option<usize>,
        graph: Arc<GraphData>,
        ctx: &mut Context<Self>,
    ) {
        let mut clients: Vec<NodeSetInputs> = match self.client_manager.read() {
            Ok(manager) => manager
                .clients
                .iter()
                .filter(|(&id, _)| only.is_none_or(|only| only == id))
                .map(|(&client_id, client)| NodeSetInputs {
                    client_id,
                    version: client.scope_version,
                    pubkey: client.pubkey.clone(),
                    filter: client.filter.clone(),
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        let generation = self.graph_generation;
        #[cfg(test)]
        let held = self.held.clone();
        let computed = tokio::task::spawn_blocking(move || {
            #[cfg(test)]
            if let Some(held) = held {
                held.wait();
            }
            let visibility = visionclaw_domain::utils::visibility_filter::filter_enabled();
            compute_node_sets(&mut clients, &graph, visibility);
            clients
        });
        ctx.spawn(computed.into_actor(self).map(move |computed, act, ctx| {
            if only.is_none() {
                act.refresh_pending = false;
            }
            match (computed, only) {
                (Ok(_), Some(id)) if act.graph_generation != generation => {
                    act.refresh_client_scope(id, ctx)
                }
                (Ok(_), None) if act.graph_generation != generation => act.refresh_scopes(ctx),
                (Ok(clients), _) => {
                    act.take_node_sets(clients);
                    act.pump(only);
                }
                (Err(e), Some(id)) => act.client_scope_failed(id, &e.to_string(), ctx),
                (Err(e), None) => act.scope_failed(None, &e.to_string(), ctx),
            }
        }));
    }

    /// Give the clients their computed node sets. A client that has not heard since the graph changed
    /// is told how many nodes it is streamed: "Showing N of M" follows a new graph (ADR-2192). The
    /// clients fetch the graph itself on the `graphUpdated` frame.
    fn take_node_sets(&mut self, computed: Vec<NodeSetInputs>) {
        let Ok(mut manager) = self.client_manager.write() else {
            return;
        };
        for set in computed {
            let client = manager.get_client_mut(set.client_id);
            let Some(client) = client.filter(|c| c.scope_version == set.version) else {
                continue;
            };
            client.filter = set.filter;
            client.scope_failures = 0;
            debug!(
                "Node set for client {}: {} nodes (include_linked_pages={})",
                set.client_id,
                client.filter.visible_nodes(),
                client.filter.include_linked_pages
            );
            if std::mem::take(&mut client.counts_due) {
                client
                    .addr
                    .text
                    .do_send(SendToClientText(filter_counts_message(
                        client.filter.visible_nodes(),
                        client.filter.considered_nodes,
                        // No graph comes with these counts, so they must not name one.
                        None,
                    )));
            }
        }
    }

    /// Recompute one client's node set after its filter changed and answer it: with the graph and
    /// the counts, or with the counts alone if it already holds that graph.
    ///
    /// Computing the set and hashing the view takes tens of milliseconds on a large graph, so it
    /// runs on a blocking thread: every other client's chunks and acknowledgements go through this
    /// actor. If the graph, the filter or the identity changed meanwhile, it is done again.
    fn answer_filter_update(
        &mut self,
        client_id: usize,
        held: Option<HeldTopology>,
        ctx: &mut Context<Self>,
    ) {
        self.with_graph(ctx, move |act, graph, ctx| {
            let graph = match graph {
                Ok(graph) => graph,
                Err(reason) => return act.answer_filter_failure(client_id, &reason, ctx),
            };
            let inputs = act.client_manager.read().ok().and_then(|m| {
                m.get_client(client_id)
                    .map(|c| (c.filter.clone(), c.pubkey.clone(), c.scope_version))
            });
            let Some((mut filter, pubkey, version)) = inputs else {
                return; // disconnected
            };
            let generation = act.graph_generation;
            let epoch = format!("{}-{}", act.run_id, generation);
            let computed = tokio::task::spawn_blocking(move || {
                let view = recompute_scope(
                    &mut filter,
                    &graph,
                    pubkey.as_deref(),
                    visionclaw_domain::utils::visibility_filter::filter_enabled(),
                );
                let revision = topology_revision(&epoch, &filter, &view);
                (filter, view, revision)
            });
            ctx.spawn(
                computed
                    .into_actor(act)
                    .map(move |computed, act, ctx| match computed {
                        Ok(_) if !act.scope_is_current(client_id, version, generation) => {
                            act.answer_filter_update(client_id, held, ctx)
                        }
                        Ok((filter, view, revision)) => {
                            act.send_filter_answer(client_id, held, filter, &view, revision)
                        }
                        Err(e) => {
                            let reason = format!("node set could not be computed: {}", e);
                            act.answer_filter_failure(client_id, &reason, ctx)
                        }
                    }),
            );
        });
    }

    /// Whether a node set computed from these versions of the client and the graph still holds. A
    /// client that has gone counts as current: there is nobody left to answer.
    fn scope_is_current(&self, client_id: usize, version: u64, generation: u64) -> bool {
        self.graph_generation == generation
            && self.client_manager.read().is_ok_and(|m| {
                m.get_client(client_id)
                    .is_none_or(|c| c.scope_version == version)
            })
    }

    /// Take a client's freshly computed node set, answer its `filter_update` and stream to it.
    fn send_filter_answer(
        &mut self,
        client_id: usize,
        held: Option<HeldTopology>,
        filter: ClientFilter,
        view: &GraphData,
        revision: String,
    ) {
        if let Ok(mut manager) = self.client_manager.write() {
            let Some(client) = manager.get_client_mut(client_id) else {
                return;
            };
            client.filter = filter;
            client.scope_failures = 0;
            client.counts_due = false;
            if held.is_some_and(|h| holds_graph(client, &h, &revision, view.nodes.len())) {
                info!("Client {} already holds this graph: counts only", client_id);
            } else {
                let (nodes, edges) = graph_in_scope(&client.filter, view);
                info!(
                    "Sending filtered graph to client {}: {} nodes, {} edges",
                    client_id,
                    nodes.len(),
                    edges.len()
                );
                client
                    .addr
                    .initial_load
                    .do_send(SendInitialGraphLoad { nodes, edges });
                client.last_graph_sent = Some(revision.clone());
            }
            // "Showing N of M" (ADR-2192): the counts the client's node-filter panel shows. They
            // come after the graph, so a client that has the revision was sent the graph it names,
            // even if the connection drops in between. Whether it applied that graph only the
            // client knows: it keeps the revision only if it did (docs/PROTOCOL-registry.md).
            client
                .addr
                .text
                .do_send(SendToClientText(filter_counts_message(
                    client.filter.visible_nodes(),
                    client.filter.considered_nodes,
                    Some(&revision),
                )));
        }
        self.pump(Some(client_id));
    }

    /// Always answer a `filter_update` (ADR-2192): the panel shows why, not a stale count.
    fn answer_filter_failure(&mut self, client_id: usize, reason: &str, ctx: &mut Context<Self>) {
        if let Ok(mut manager) = self.client_manager.write() {
            if let Some(client) = manager.get_client_mut(client_id) {
                // The set belongs to the previous filter.
                client.filter.filtered_node_ids = None;
                client.counts_due = true;
                client
                    .addr
                    .text
                    .do_send(SendToClientText(filter_counts_error_message(reason)));
            }
        }
        self.scope_failed(Some(client_id), reason, ctx);
    }

    /// Compute every client's node set, send each its counts and resume the streams.
    fn refresh_scopes(&mut self, ctx: &mut Context<Self>) {
        if self.refresh_pending {
            return; // the one under way will see this change too (`with_graph`, `compute_scopes`)
        }
        self.refresh_pending = true;
        self.with_graph(ctx, |act, graph, ctx| match graph {
            Ok(graph) => act.compute_scopes(None, graph, ctx),
            Err(e) => {
                act.refresh_pending = false;
                act.scope_failed(None, &e, ctx);
            }
        });
    }

    /// The node set of `client`, or of all, could not be computed. Who has none receives nothing, so
    /// it is tried again, after a pause that grows with the client's failures in a row. Only its first
    /// is a warning. With no graph source there is nothing to retry: `SetGraphServiceAddress` starts
    /// the refresh.
    fn scope_failed(&mut self, client: Option<usize>, reason: &str, ctx: &mut Context<Self>) {
        let mut fewest: Option<u32> = None;
        if let Ok(mut manager) = self.client_manager.write() {
            for (id, waiting) in &mut manager.clients {
                if client.is_none_or(|c| c == *id) && waiting.filter.filtered_node_ids.is_none() {
                    let before = waiting.scope_failures;
                    waiting.scope_failures = before.saturating_add(1);
                    fewest = Some(fewest.map_or(before, |f| f.min(before)));
                }
            }
        }
        let whose = client.map_or("all clients".to_string(), |id| format!("client {id}"));
        let Some(failed_before) = fewest else {
            debug!("Node set of {whose} not computed ({reason}); nobody waits for it");
            return;
        };
        if failed_before == 0 {
            warn!("Node set of {whose} not computed ({reason}); no positions are sent without one");
        } else {
            debug!("Node set of {whose} not computed ({reason})");
        }
        if self.graph_source.is_some() {
            self.retry_scopes_after(scope_retry_pause(failed_before), ctx);
        }
    }

    /// After `pause`, or when a retry that is scheduled already comes earlier, refresh the node sets
    /// if a client has none.
    fn retry_scopes_after(&mut self, pause: Duration, ctx: &mut Context<Self>) {
        let due = Instant::now() + pause;
        if let Some((later, at)) = self.retry {
            if at <= due {
                return;
            }
            ctx.cancel_future(later);
        }
        let retry = ctx.run_later(pause, |act, ctx| {
            act.retry = None;
            let waiting = act.client_manager.read().is_ok_and(|m| {
                m.clients
                    .values()
                    .any(|c| c.filter.filtered_node_ids.is_none())
            });
            if !waiting {
                return;
            }
            if act.refresh_pending {
                // The one under way may have begun before the filter or identity of the waiting
                // client changed, and passes it over then.
                act.retry_scopes_after(SCOPE_RETRY, ctx);
            } else {
                act.refresh_scopes(ctx);
            }
        });
        self.retry = Some((retry, due));
    }

    pub fn update_node_type_arrays(&mut self, arrays: crate::actors::messages::NodeTypeArrays) {
        info!(
            "Node type arrays updated: knowledge={}, agent={}, owl_class={}, owl_individual={}, owl_property={}",
            arrays.knowledge_ids.len(), arrays.agent_ids.len(), arrays.ontology_class_ids.len(),
            arrays.ontology_individual_ids.len(), arrays.ontology_property_ids.len()
        );
        // The graph state actor classifies every node, so the map also lists the whole graph.
        self.node_classes = NodeClassFlags::new(NodeClassIds {
            agent: &arrays.agent_ids,
            knowledge: &arrays.knowledge_ids,
            ontology_class: &arrays.ontology_class_ids,
            ontology_individual: &arrays.ontology_individual_ids,
            ontology_property: &arrays.ontology_property_ids,
        });
        if arrays.loaded {
            self.forget_removed_nodes();
        }
        self.node_type_arrays = arrays;
    }

    /// Drop cached positions of nodes that have left the graph.
    fn forget_removed_nodes(&mut self) {
        let classes = &self.node_classes;
        self.position_cache.retain(|id, _| classes.contains(*id));
    }

    /// Replace the cache with one step's positions. The physics omits a node whose position is not
    /// finite; it keeps its last value here, but only while it is still in the graph, so a removed
    /// node is never streamed to anyone again.
    pub fn replace_position_cache(&mut self, positions: Vec<BinaryNodeDataClient>) {
        self.forget_removed_nodes();
        self.position_cache
            .extend(positions.into_iter().map(|p| (p.node_id, p)));
        debug!(
            "Position cache replaced: {} nodes",
            self.position_cache.len()
        );
    }

    /// Send each client its next chunk where one is due (ADR-2141): called when new positions
    /// arrive, after an acknowledgement (for that client) and from the safety timer.
    fn pump(&mut self, only: Option<usize>) {
        let analytics_guard = self.node_analytics.read().ok();
        let analytics_ref = analytics_guard.as_deref().map(|table| &**table);
        let cx = PumpContext {
            cache: &self.position_cache,
            nta: &self.node_type_arrays,
            classes: &self.node_classes,
            settings: &self.stream_settings,
            analytics: analytics_ref,
            now: Instant::now(),
        };
        let mut seq = self.broadcast_sequence;
        let result = {
            let mut manager = match handle_rwlock_error(self.client_manager.write()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error while pumping positions: {}", e);
                    return;
                }
            };
            match only {
                Some(id) => manager.pump_client(id, &cx, &mut seq),
                None => manager.pump_all(&cx, &mut seq),
            }
        };
        drop(analytics_guard);
        self.broadcast_sequence = seq;
        self.broadcast_count += result.sent as u64;
        self.bytes_sent += result.bytes as u64;
        self.settle_broadcast_result(&result, "position stream");
    }

    fn update_connection_stats(&mut self) {
        let manager = match handle_rwlock_error(self.client_manager.read()) {
            Ok(manager) => manager,
            Err(e) => {
                error!("RwLock error: {}", e);
                return;
            }
        };
        self.connection_stats.current_clients = manager.get_client_count();

        if self.connection_stats.current_clients > self.connection_stats.peak_clients {
            self.connection_stats.peak_clients = self.connection_stats.current_clients;
        }
    }

    pub fn get_stats(&self) -> ClientCoordinatorStats {
        let (active_clients, clients_in_flight) =
            match handle_rwlock_error(self.client_manager.read()) {
                Ok(m) => (
                    m.get_client_count(),
                    m.clients
                        .values()
                        .filter(|c| c.stream.has_in_flight())
                        .count(),
                ),
                Err(e) => {
                    error!("RwLock error: {}", e);
                    (0, 0)
                }
            };
        ClientCoordinatorStats {
            active_clients,
            chunks_sent: self.broadcast_count,
            bytes_sent: self.bytes_sent,
            position_cache_size: self.position_cache.len(),
            clients_in_flight,
            stream_chunk_nodes: self.stream_settings.chunk_nodes,
            stream_ack_timeout_ms: self.stream_settings.ack_timeout.as_millis() as u64,
            connection_stats: self.connection_stats.clone(),
        }
    }
}

impl Default for ClientCoordinatorActor {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientCoordinatorStats {
    pub active_clients: usize,
    /// Position chunks delivered to client mailboxes.
    pub chunks_sent: u64,
    pub bytes_sent: u64,
    pub position_cache_size: usize,
    /// Clients with a chunk sent and not yet acknowledged.
    pub clients_in_flight: usize,
    pub stream_chunk_nodes: usize,
    pub stream_ack_timeout_ms: u64,
    pub connection_stats: ConnectionStats,
}

impl Actor for ClientCoordinatorActor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("ClientCoordinatorActor started - WebSocket communication manager ready");

        // Stall sweep: a client congested past its stall timeout is evicted and
        // closed even when no broadcast runs to notice it.
        ctx.run_interval(Duration::from_secs(1), |act, _ctx| {
            if let Ok(mut manager) = act.client_manager.write() {
                manager.evict_stalled(Instant::now());
            }
        });

        // The stored stream settings (the saved physics row) apply from the first client on; the
        // physics PUT keeps them current afterwards.
        if let Some(repo) = self.settings_repository.clone() {
            // `wait`: no session registers before the stored scope is known.
            let stored = repo.clone();
            ctx.wait(
                async move { stored_linked_page_scope(stored.as_ref()).await }
                    .into_actor(self)
                    .map(|include, act, _| act.stored_linked_pages = include),
            );
            let me = ctx.address();
            actix::spawn(async move {
                if let Some(p) =
                    crate::actors::gpu::physics_restore::load_saved_physics(repo.as_ref()).await
                {
                    me.do_send(ConfigureStream {
                        chunk_nodes: p.stream_chunk_nodes,
                        move_threshold: p.stream_move_threshold,
                        ack_timeout_ms: p.stream_ack_timeout_ms,
                    });
                }
            });
        }

        // Position stream safety net (ADR-2141). New positions and acknowledgements drive the
        // stream; this tick covers what neither does: a chunk that timed out unacknowledged, and
        // a client whose visible set just changed (filter recomputed, authenticated).
        ctx.run_interval(Duration::from_millis(50), |act, _ctx| {
            act.pump(None);
        });

        if let Some(logger) = get_telemetry_logger() {
            let correlation_id = CorrelationId::new();
            logger.log_event(
                crate::telemetry::agent_telemetry::TelemetryEvent::new(
                    correlation_id,
                    crate::telemetry::agent_telemetry::LogLevel::INFO,
                    "actor_lifecycle",
                    "client_coordinator_start",
                    "Client Coordinator Actor started successfully",
                    "client_coordinator_actor",
                )
                .with_metadata(
                    "stream_chunk_nodes",
                    serde_json::json!(self.stream_settings.chunk_nodes),
                )
                .with_metadata(
                    "stream_ack_timeout_ms",
                    serde_json::json!(self.stream_settings.ack_timeout.as_millis()),
                ),
            );
        }
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        let stats = self.get_stats();
        info!(
            "ClientCoordinatorActor stopped - {} clients, {} chunks, {} bytes sent",
            stats.active_clients, stats.chunks_sent, stats.bytes_sent
        );

        if let Some(logger) = get_telemetry_logger() {
            let correlation_id = CorrelationId::new();
            logger.log_event(
                crate::telemetry::agent_telemetry::TelemetryEvent::new(
                    correlation_id,
                    crate::telemetry::agent_telemetry::LogLevel::INFO,
                    "actor_lifecycle",
                    "client_coordinator_stop",
                    &format!(
                        "Client Coordinator Actor stopped - processed {} clients",
                        stats.active_clients
                    ),
                    "client_coordinator_actor",
                )
                .with_metadata(
                    "final_stats",
                    serde_json::to_value(&stats).unwrap_or_default(),
                ),
            );
        }
    }
}

// ===== MESSAGE HANDLERS =====

impl Handler<RegisterClient> for ClientCoordinatorActor {
    type Result = Result<usize, String>;

    fn handle(&mut self, msg: RegisterClient, ctx: &mut Self::Context) -> Self::Result {
        let client_id = {
            let mut manager = match handle_rwlock_error(self.client_manager.write()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error: {}", e);
                    return Err(format!("Failed to acquire client manager lock: {}", e));
                }
            };
            let client_id = manager.register_client(msg.recipients);
            if let Some(client) = manager.get_client_mut(client_id) {
                client.filter.include_linked_pages = self.stored_linked_pages;
            }
            client_id
        };

        self.connection_stats.total_registrations += 1;
        self.update_connection_stats();

        if let Some(logger) = get_telemetry_logger() {
            let agent_id = format!("client_{}", client_id);
            logger.log_event(
                crate::telemetry::agent_telemetry::TelemetryEvent::new(
                    CorrelationId::from_agent_id(&agent_id),
                    crate::telemetry::agent_telemetry::LogLevel::INFO,
                    "client_management",
                    "client_connect",
                    &format!("Client {} connected", client_id),
                    "client_coordinator_actor",
                )
                .with_agent_id(&agent_id)
                .with_metadata(
                    "total_clients",
                    serde_json::json!(self.connection_stats.current_clients),
                ),
            );
        }

        // A new client has acknowledged nothing, so every node it may see is a candidate: once its
        // node set is computed the stream delivers its initial sync, in chunks, through the same
        // path as everything else.
        self.refresh_client_scope(client_id, ctx);

        info!(
            "Client {} registered successfully. Total clients: {}",
            client_id, self.connection_stats.current_clients
        );
        Ok(client_id)
    }
}

impl Handler<UnregisterClient> for ClientCoordinatorActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UnregisterClient, _ctx: &mut Self::Context) -> Self::Result {
        let success = {
            let mut manager = match handle_rwlock_error(self.client_manager.write()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error: {}", e);
                    return Err(format!("Failed to acquire client manager lock: {}", e));
                }
            };
            manager.unregister_client(msg.client_id)
        };

        if success {
            self.connection_stats.total_unregistrations += 1;
            self.update_connection_stats();

            if let Some(logger) = get_telemetry_logger() {
                let correlation_id =
                    CorrelationId::from_agent_id(&format!("client_{}", msg.client_id));
                logger.log_event(
                    crate::telemetry::agent_telemetry::TelemetryEvent::new(
                        correlation_id,
                        crate::telemetry::agent_telemetry::LogLevel::INFO,
                        "client_management",
                        "client_disconnect",
                        &format!("Client {} disconnected", msg.client_id),
                        "client_coordinator_actor",
                    )
                    .with_agent_id(&format!("client_{}", msg.client_id))
                    .with_metadata(
                        "remaining_clients",
                        serde_json::json!(self.connection_stats.current_clients),
                    ),
                );
            }

            info!(
                "Client {} unregistered successfully. Total clients: {}",
                msg.client_id, self.connection_stats.current_clients
            );
            Ok(())
        } else {
            let error_msg = format!("Failed to unregister client {}: not found", msg.client_id);
            error!("{}", error_msg);
            Err(error_msg)
        }
    }
}

/// Handler for `BroadcastAgentActionFrame` (ADR-059 §4, Phase 2b).
///
/// Encodes one `0x23 AGENT_ACTION` frame per client from the actions whose KG target that
/// client may see ([`ClientManager::broadcast_agent_actions`]), and sends it on the established
/// binary path.
impl Handler<BroadcastAgentActionFrame> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: BroadcastAgentActionFrame, _ctx: &mut Self::Context) -> Self::Result {
        let events = msg.0;

        let broadcast_result = {
            let manager = match handle_rwlock_error(self.client_manager.read()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error in BroadcastAgentActionFrame: {}", e);
                    return;
                }
            };
            manager.broadcast_agent_actions(&events, &self.node_type_arrays)
        };

        self.settle_broadcast_result(&broadcast_result, "agent-action frame");

        let client_count = broadcast_result.sent;
        if client_count > 0 {
            self.broadcast_count += 1;
            self.bytes_sent += broadcast_result.bytes as u64;
            debug!(
                "Broadcasted agent-action frame ({} action(s)) to {} clients",
                events.len(),
                client_count
            );
        }
    }
}

impl Handler<BroadcastMessage> for ClientCoordinatorActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: BroadcastMessage, _ctx: &mut Self::Context) -> Self::Result {
        let client_count = {
            let manager = match handle_rwlock_error(self.client_manager.read()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error: {}", e);
                    return Err(format!("Failed to acquire client manager lock: {}", e));
                }
            };
            manager.broadcast_message(msg.message.clone(), msg.audience)
        };

        if client_count > 0 {
            // Never the text: a restricted message carries memory keys.
            debug!(
                "Broadcast {} bytes to {} clients ({:?})",
                msg.message.len(),
                client_count,
                msg.audience
            );
        }

        Ok(())
    }
}

impl Handler<GetClientCount> for ClientCoordinatorActor {
    type Result = Result<usize, String>;

    fn handle(&mut self, _msg: GetClientCount, _ctx: &mut Self::Context) -> Self::Result {
        let count = {
            let manager = match handle_rwlock_error(self.client_manager.read()) {
                Ok(manager) => manager,
                Err(e) => {
                    error!("RwLock error: {}", e);
                    return Err(format!("Failed to acquire client manager lock: {}", e));
                }
            };
            manager.get_client_count()
        };
        Ok(count)
    }
}

/// New display positions from the physics (one full set per step). They replace the cache; each client then gets its own next chunk where one is due (ADR-2141).
impl Handler<PublishPositions> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: PublishPositions, _ctx: &mut Self::Context) -> Self::Result {
        self.replace_position_cache(msg.positions);
        self.pump(None);
    }
}

/// Stored stream settings changed (`physics.streamChunkNodes` / `streamMoveThreshold` /
/// `streamAckTimeoutMs`): applied to every client's next chunk.
impl Handler<ConfigureStream> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: ConfigureStream, _ctx: &mut Self::Context) -> Self::Result {
        self.stream_settings = StreamSettings {
            chunk_nodes: msg.chunk_nodes.max(1) as usize,
            move_threshold: msg.move_threshold,
            ack_timeout: Duration::from_millis(u64::from(msg.ack_timeout_ms)),
        };
        info!(
            "ClientCoordinator: stream settings chunk={} nodes, threshold={}, ack timeout={} ms",
            self.stream_settings.chunk_nodes,
            self.stream_settings.move_threshold,
            msg.ack_timeout_ms
        );
        self.pump(None);
    }
}

impl Handler<SetGraphServiceAddress> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: SetGraphServiceAddress, ctx: &mut Self::Context) -> Self::Result {
        self.set_graph_source(msg.addr.recipient());
        // Clients that registered before this have no node set yet.
        if let Ok(mut manager) = self.client_manager.write() {
            for client in manager.clients.values_mut() {
                client.counts_due = true;
            }
        }
        self.refresh_scopes(ctx);
    }
}

impl Handler<StoredLinkedPageScope> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: StoredLinkedPageScope, ctx: &mut Self::Context) -> Self::Result {
        self.stored_linked_pages = msg.include_linked_pages;
        let mut rescoped = Vec::new();
        if let Ok(mut manager) = self.client_manager.write() {
            for (&id, client) in &mut manager.clients {
                let filter = &mut client.filter;
                if !filter.states_linked_pages
                    && filter.include_linked_pages != msg.include_linked_pages
                {
                    filter.include_linked_pages = msg.include_linked_pages;
                    client.scope_version += 1;
                    rescoped.push(id);
                }
            }
        }
        for id in rescoped {
            self.refresh_client_scope(id, ctx);
        }
    }
}

/// Handler for UpdateNodeTypeArrays - caches node type classification for binary protocol flags
impl Handler<UpdateNodeTypeArrays> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: UpdateNodeTypeArrays, ctx: &mut Self::Context) -> Self::Result {
        self.update_node_type_arrays(msg.arrays);
        // Sent on every graph change (load, sync). Ids are renumbered by a reload, so each
        // client's set is void until it is recomputed from the new graph.
        self.graph_generation += 1;
        if let Ok(mut manager) = self.client_manager.write() {
            for client in manager.clients.values_mut() {
                client.filter.filtered_node_ids = None;
                client.counts_due = true;
            }
        }
        self.refresh_scopes(ctx);
    }
}

/// A client acknowledged position chunk `sequence_id`: what that chunk carried is now what the
/// client holds, and its next chunk (if anything moved) is built and sent at once.
impl Handler<ClientBroadcastAck> for ClientCoordinatorActor {
    type Result = ();

    fn handle(&mut self, msg: ClientBroadcastAck, _ctx: &mut Self::Context) -> Self::Result {
        let Some(client_id) = msg.client_id else {
            debug!(
                "ClientBroadcastAck without a client id (seq {}): ignored",
                msg.sequence_id
            );
            return;
        };
        let acknowledged = match handle_rwlock_error(self.client_manager.write()) {
            Ok(mut m) => m.acknowledge(client_id, msg.sequence_id),
            Err(e) => {
                error!("RwLock error: {}", e);
                return;
            }
        };
        match acknowledged {
            Some(n) => {
                if msg.sequence_id.is_multiple_of(200) {
                    debug!(
                        "ack seq={} client={} nodes={} (client says {})",
                        msg.sequence_id, client_id, n, msg.nodes_received
                    );
                }
                self.pump(Some(client_id));
            }
            None => trace_stale_ack(client_id, msg.sequence_id),
        }
    }
}

fn trace_stale_ack(client_id: usize, seq: u64) {
    log::trace!(
        "ack seq={} from client {} matches no chunk in flight (late or duplicate)",
        seq,
        client_id
    );
}

#[derive(Message)]
#[rtype(result = "Result<ClientCoordinatorStats, String>")]
pub struct GetClientCoordinatorStats;

impl Handler<GetClientCoordinatorStats> for ClientCoordinatorActor {
    type Result = Result<ClientCoordinatorStats, String>;

    fn handle(
        &mut self,
        _msg: GetClientCoordinatorStats,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        Ok(self.get_stats())
    }
}

impl Handler<RelayToUserSessions> for ClientCoordinatorActor {
    type Result = usize;

    fn handle(&mut self, msg: RelayToUserSessions, _ctx: &mut Self::Context) -> Self::Result {
        match handle_rwlock_error(self.client_manager.read()) {
            Ok(manager) => {
                manager.relay_text_to_pubkey(&msg.pubkey, msg.exclude_client_id, &msg.message)
            }
            Err(e) => {
                error!("RwLock error: {}", e);
                0
            }
        }
    }
}

/// Handle client authentication
impl Handler<AuthenticateClient> for ClientCoordinatorActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: AuthenticateClient, ctx: &mut Self::Context) -> Self::Result {
        let mut manager = match handle_rwlock_error(self.client_manager.write()) {
            Ok(manager) => manager,
            Err(e) => {
                error!("RwLock error: {}", e);
                return Err(format!("Failed to acquire client manager lock: {}", e));
            }
        };

        if let Some(client) = manager.get_client_mut(msg.client_id) {
            if client.pubkey.as_deref() != Some(msg.pubkey.as_str()) {
                // The set is that of the previous identity. Nothing is sent until the new one is there.
                client.filter.filtered_node_ids = None;
            }
            client.pubkey = Some(msg.pubkey.clone());
            client.scope_version += 1;
            client.is_power_user = msg.is_power_user;
            client.read_access = msg.read_access;
            client.ephemeral_session = msg.ephemeral;
            info!(
                "Client {} authenticated as pubkey {} (power_user: {}, ephemeral: {})",
                msg.client_id, msg.pubkey, msg.is_power_user, msg.ephemeral
            );

            // Load saved filter and settings from SQLite repository if available.
            // Phase 2: get_user_filter / get_user_settings are not yet on SqliteSettingsRepository.
            // todo!("Phase 2: migrate user filter/settings load from Cypher to SPARQL/SQLite path")
            if let Some(_settings_repo) = self.settings_repository.clone() {
                // Per-user filter persistence is queued for Phase 2 (ADR-11 §D5).
                // For now, all clients use the global default filter on auth.
                info!(
                    "User filter persistence pending Phase 2 SQLite migration — using defaults for pubkey {}",
                    msg.pubkey
                );
            } else {
                warn!(
                    "Settings repository not configured, using default filter for client {}",
                    msg.client_id
                );
            }

            // The set was computed for the previous identity: without this an owner's own private
            // nodes would never be streamed to them.
            drop(manager);
            self.refresh_client_scope(msg.client_id, ctx);

            Ok(())
        } else {
            Err(format!("Client {} not found", msg.client_id))
        }
    }
}

/// Handle filter updates from client
impl Handler<UpdateClientFilter> for ClientCoordinatorActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateClientFilter, ctx: &mut Self::Context) -> Self::Result {
        let mut manager = match handle_rwlock_error(self.client_manager.write()) {
            Ok(manager) => manager,
            Err(e) => {
                error!("RwLock error: {}", e);
                return Err(format!("Failed to acquire client manager lock: {}", e));
            }
        };

        if let Some(client) = manager.get_client_mut(msg.client_id) {
            crate::actors::client_filter::apply_filter_update(&mut client.filter, &msg)?;
            client.scope_version += 1;

            info!(
                "Updated filter for client {}: enabled={}, quality_threshold={}",
                msg.client_id, msg.enabled, msg.quality_threshold
            );

            drop(manager);
            self.answer_filter_update(msg.client_id, msg.held_topology, ctx);
            Ok(())
        } else {
            Err(format!("Client {} not found", msg.client_id))
        }
    }
}

#[cfg(test)]
mod tests {
    /// ADR-2192: the count frames the node-filter panel reads, success and failure.
    #[test]
    fn filter_count_frames_carry_counts_or_the_reason() {
        let ok: serde_json::Value =
            serde_json::from_str(&super::filter_counts_message(2500, 9688, None)).unwrap();
        assert_eq!(ok["type"], "filter_update_success");
        assert_eq!(ok["data"]["visible_nodes"], 2500);
        assert_eq!(ok["data"]["total_nodes"], 9688);
        assert!(ok["data"].get("topologyRevision").is_none());
        let named: serde_json::Value =
            serde_json::from_str(&super::filter_counts_message(1, 2, Some("r"))).unwrap();
        assert_eq!(named["data"]["topologyRevision"], "r");
        let err: serde_json::Value = serde_json::from_str(&super::filter_counts_error_message(
            "graph could not be read",
        ))
        .unwrap();
        assert_eq!(err["type"], "filter_update_error");
        assert_eq!(err["data"]["error"], "graph could not be read");
    }

    /// Re-review finding (2026-11-06): a `filter_update` reply was built from the unfiltered
    /// graph, so any desktop session (anonymous included) received private nodes. The reply must
    /// match the `/wss` initial load for the same identity.
    mod filter_update_visibility {
        use super::super::{filter_update_reply, ClientFilter};
        use std::collections::BTreeSet;
        use std::sync::Arc;
        use visionclaw_domain::models::edge::Edge;
        use visionclaw_domain::models::graph::GraphData;
        use visionclaw_domain::models::metadata::Metadata;
        use visionclaw_domain::models::node::Node;

        const OWNER_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        const OTHER_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        /// Node 1 public, node 2 private owned by A, node 3 private with no known owner.
        fn fixture() -> Arc<GraphData> {
            let mut public = Node::new_with_id("public.md".into(), Some(1));
            public.metadata.insert("public".into(), "true".into());
            let mut private_a = Node::new_with_id("private-a.md".into(), Some(2));
            private_a
                .metadata
                .insert("owner_pubkey".into(), OWNER_A.into());
            let unowned = Node::new_with_id("unowned.md".into(), Some(3));
            let mut g = GraphData::new();
            for n in [public, private_a, unowned] {
                g.metadata.insert(
                    n.metadata_id.clone(),
                    Metadata {
                        file_name: n.metadata_id.clone(),
                        ..Metadata::default()
                    },
                );
                g.nodes.push(n);
            }
            g.edges = vec![
                Edge::new(1, 2, 1.0),
                Edge::new(1, 3, 1.0),
                Edge::new(2, 3, 1.0),
            ];
            Arc::new(g)
        }

        fn reply_ids(pubkey: Option<&str>) -> (BTreeSet<u32>, BTreeSet<(u32, u32)>) {
            let mut filter = ClientFilter::default();
            let (nodes, edges) = filter_update_reply(&mut filter, &fixture(), pubkey, true);
            (
                nodes.iter().map(|n| n.id).collect(),
                edges.iter().map(|e| (e.source_id, e.target_id)).collect(),
            )
        }

        #[test]
        fn anonymous_caller_gets_only_public_nodes() {
            let (nodes, edges) = reply_ids(None);
            assert_eq!(nodes, BTreeSet::from([1]));
            assert!(
                edges.is_empty(),
                "no edge may touch a hidden node: {edges:?}"
            );
        }

        #[test]
        fn non_owner_gets_only_public_nodes() {
            assert_eq!(reply_ids(Some(OTHER_B)).0, BTreeSet::from([1]));
        }

        #[test]
        fn owner_also_gets_their_own_private_node() {
            let (nodes, edges) = reply_ids(Some(OWNER_A));
            assert_eq!(nodes, BTreeSet::from([1, 2]));
            assert_eq!(edges, BTreeSet::from([(1, 2)]));
        }
    }

    use super::*;

    /// Records every text frame it is handed (stands in for a SocketFlowServer).
    struct Probe(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
    impl Actor for Probe {
        type Context = Context<Self>;
    }
    impl Handler<SendToClientText> for Probe {
        type Result = ();
        fn handle(&mut self, m: SendToClientText, _: &mut Self::Context) {
            self.0.lock().unwrap().push(m.0);
        }
    }
    impl Handler<CloseClientSession> for Probe {
        type Result = ();
        fn handle(&mut self, _: CloseClientSession, _: &mut Self::Context) {}
    }
    impl Handler<SendToClientBinary> for Probe {
        type Result = ();
        fn handle(&mut self, _: SendToClientBinary, _: &mut Self::Context) {}
    }
    impl Handler<crate::actors::messages::SendInitialGraphLoad> for Probe {
        type Result = ();
        fn handle(
            &mut self,
            _: crate::actors::messages::SendInitialGraphLoad,
            _: &mut Self::Context,
        ) {
        }
    }

    fn probe() -> (
        ClientRecipients,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let addr = Probe(seen.clone()).start();
        let r = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
        );
        (r, seen)
    }

    #[actix::test]
    async fn relay_reaches_only_the_same_pubkeys_other_sessions() {
        let mut m = ClientManager::new();
        let (r_desk, desk) = probe();
        let (r_xr, xr) = probe();
        let (r_other, other) = probe();
        let (r_anon, anon) = probe();
        let desk_id = m.register_client(r_desk);
        let xr_id = m.register_client(r_xr);
        let other_id = m.register_client(r_other);
        let _anon_id = m.register_client(r_anon);
        m.get_client_mut(desk_id).unwrap().pubkey = Some("alice".into());
        m.get_client_mut(xr_id).unwrap().pubkey = Some("alice".into());
        m.get_client_mut(other_id).unwrap().pubkey = Some("bob".into());

        let n = m.relay_text_to_pubkey("alice", Some(desk_id), "{\"type\":\"beatClock\"}");
        assert_eq!(n, 1, "only alice's other session");
        assert_eq!(
            m.relay_text_to_pubkey("", None, "x"),
            0,
            "empty pubkey reaches nobody"
        );
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(xr.lock().unwrap().as_slice(), ["{\"type\":\"beatClock\"}"]);
        assert!(
            desk.lock().unwrap().is_empty(),
            "never echoed to the sender"
        );
        assert!(other.lock().unwrap().is_empty(), "never cross-user");
        assert!(
            anon.lock().unwrap().is_empty(),
            "never to an unauthenticated session"
        );
    }

    /// A coordinator with one signed-in session per `(pubkey, access)` entry, and what each
    /// session was sent.
    async fn coordinator_with_sessions(
        sessions: &[(&str, SessionReadAccess)],
    ) -> (
        Addr<ClientCoordinatorActor>,
        Vec<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    ) {
        let coordinator = ClientCoordinatorActor::new().start();
        let mut seen = Vec::new();
        for (pubkey, access) in sessions {
            let (recipients, frames) = probe();
            let client_id = coordinator
                .send(RegisterClient { recipients })
                .await
                .unwrap()
                .unwrap();
            if !pubkey.is_empty() {
                coordinator
                    .send(AuthenticateClient {
                        client_id,
                        pubkey: (*pubkey).to_string(),
                        is_power_user: *access != SessionReadAccess::General,
                        read_access: *access,
                        ephemeral: false,
                    })
                    .await
                    .unwrap()
                    .unwrap();
            }
            seen.push(frames);
        }
        (coordinator, seen)
    }

    const FOUR_SESSIONS: [(&str, SessionReadAccess); 4] = [
        ("power", SessionReadAccess::PowerUser),
        ("editor", SessionReadAccess::General),
        ("", SessionReadAccess::General),
        ("dev", SessionReadAccess::DevAsserted),
    ];

    /// The frames of one type a session was sent.
    fn frames_of(seen: &std::sync::Arc<std::sync::Mutex<Vec<String>>>, kind: &str) -> usize {
        let needle = format!("\"type\":\"{kind}\"");
        seen.lock()
            .unwrap()
            .iter()
            .filter(|frame| frame.contains(&needle))
            .count()
    }

    #[actix::test]
    async fn memory_keys_reach_only_sessions_that_may_read_the_memory_cloud() {
        use crate::handlers::memory_flash_handler as flash;
        use actix_web::web;
        let (coordinator, seen) = coordinator_with_sessions(&FOUR_SESSIONS).await;
        let coordinator = web::Data::new(coordinator);
        let event = || -> flash::MemoryFlashRequest {
            serde_json::from_str(r#"{"key":"private-key","namespace":"personal-context"}"#).unwrap()
        };
        flash::handle_memory_flash(web::Json(event()), coordinator.clone()).await;
        flash::handle_memory_flash_batch(
            web::Json(flash::MemoryFlashBatchRequest {
                events: vec![event(), event()],
            }),
            coordinator.clone(),
        )
        .await;
        actix::clock::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(frames_of(&seen[0], "memory_flash"), 3, "a power user");
        assert_eq!(frames_of(&seen[1], "memory_flash"), 0, "a signed-in editor");
        assert_eq!(frames_of(&seen[2], "memory_flash"), 0, "not signed in");
        assert_eq!(frames_of(&seen[3], "memory_flash"), 0, "a dev token");
    }

    /// Losing the role takes effect at the next authentication, and a message
    /// for everyone still reaches every session.
    #[actix::test]
    async fn a_session_that_signs_in_again_without_the_role_stops_receiving_memory_keys() {
        let (coordinator, seen) = coordinator_with_sessions(&FOUR_SESSIONS).await;
        coordinator
            .send(AuthenticateClient {
                client_id: 1,
                pubkey: "power".into(),
                // The old flag alone grants nothing.
                is_power_user: true,
                read_access: SessionReadAccess::General,
                ephemeral: false,
            })
            .await
            .unwrap()
            .unwrap();
        for (kind, audience) in [
            ("memory_flash", BroadcastAudience::MemoryReaders),
            ("graphUpdated", BroadcastAudience::Everyone),
        ] {
            coordinator
                .send(BroadcastMessage {
                    message: format!("{{\"type\":\"{kind}\"}}"),
                    audience,
                })
                .await
                .unwrap()
                .unwrap();
        }
        actix::clock::sleep(std::time::Duration::from_millis(50)).await;
        for session in &seen {
            assert_eq!(frames_of(session, "memory_flash"), 0);
            assert_eq!(frames_of(session, "graphUpdated"), 1);
        }
    }

    /// A client that comes back is a new client: it is sent every node again, whatever its earlier
    /// connection acknowledged, and nothing that was broadcast while it was away.
    #[actix::test]
    async fn a_client_that_reconnects_is_brought_fully_up_to_date() {
        let (coordinator, _) = coordinator_over(pages(1..=5, &[]), Duration::ZERO);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(1..=5, &[]),
        });
        coordinator.do_send(PublishPositions {
            positions: (1..=5).map(node).collect(),
        });
        let (first, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(50)).await;
        let sequence_id = frame_seq(&frames.lock().unwrap()[0]);
        coordinator.do_send(ClientBroadcastAck {
            sequence_id,
            nodes_received: 5,
            timestamp: 0,
            client_id: Some(first),
        });
        coordinator
            .send(UnregisterClient { client_id: first })
            .await
            .unwrap()
            .unwrap();
        coordinator
            .send(BroadcastMessage {
                message: "while away".into(),
                audience: BroadcastAudience::Everyone,
            })
            .await
            .unwrap()
            .unwrap();
        let (second, frames) = register(&coordinator).await;
        assert_ne!(first, second);
        actix::clock::sleep(Duration::from_millis(50)).await;
        assert_eq!(frames.lock().unwrap().len(), 1);
        assert_eq!(ids_of(&frames, 0), vec![1, 2, 3, 4, 5]);
    }

    #[actix::test]
    async fn broker_events_reach_only_sessions_that_may_read_the_broker_inbox() {
        use crate::services::broker_events;
        let (coordinator, seen) = coordinator_with_sessions(&FOUR_SESSIONS).await;
        broker_events::broadcast_new_case(&coordinator, "case-1", "Title", "enrichment");
        broker_events::broadcast_case_decided(&coordinator, "case-1", "d-1", "approve", None);
        actix::clock::sleep(std::time::Duration::from_millis(50)).await;
        for kind in ["broker:new_case", "broker:case_decided"] {
            assert_eq!(frames_of(&seen[0], kind), 1, "{kind} to a power user");
            assert_eq!(frames_of(&seen[1], kind), 0, "{kind} to an editor");
            assert_eq!(frames_of(&seen[2], kind), 0, "{kind} to nobody signed in");
            // `/api/broker/*` accepts the dev token, so the socket does too.
            assert_eq!(frames_of(&seen[3], kind), 1, "{kind} to a dev token");
        }
    }

    /// Captures every binary frame it is handed, so a test can decode what a session received.
    struct BinaryCapture(std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>);
    impl Actor for BinaryCapture {
        type Context = Context<Self>;
    }
    impl Handler<CloseClientSession> for BinaryCapture {
        type Result = ();
        fn handle(&mut self, _: CloseClientSession, _: &mut Self::Context) {}
    }
    impl Handler<SendToClientBinary> for BinaryCapture {
        type Result = ();
        fn handle(&mut self, m: SendToClientBinary, _: &mut Self::Context) {
            self.0.lock().unwrap().push(m.0);
        }
    }
    impl Handler<SendToClientText> for BinaryCapture {
        type Result = ();
        fn handle(&mut self, _: SendToClientText, _: &mut Self::Context) {}
    }
    impl Handler<crate::actors::messages::SendInitialGraphLoad> for BinaryCapture {
        type Result = ();
        fn handle(
            &mut self,
            _: crate::actors::messages::SendInitialGraphLoad,
            _: &mut Self::Context,
        ) {
        }
    }

    fn capture_client() -> (
        ClientRecipients,
        std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
    ) {
        let frames = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let addr = BinaryCapture(frames.clone()).start();
        let r = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
        );
        (r, frames)
    }

    /// Node ids carried by a V5 frame: `[0x05][seq:8]` then 52-byte records, id in the low 26 bits.
    fn frame_ids(frame: &[u8]) -> Vec<u32> {
        assert_eq!(frame[0], 5, "live broadcasts are V5");
        frame[9..]
            .chunks_exact(52)
            .map(|r| u32::from_le_bytes([r[0], r[1], r[2], r[3]]) & 0x03FF_FFFF)
            .collect()
    }

    fn node(id: u32) -> BinaryNodeDataClient {
        BinaryNodeDataClient {
            node_id: id,
            x: id as f32,
            y: 0.0,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
        }
    }

    /// Give a client a computed node set holding every node these tests use.
    fn admit(m: &mut ClientManager, id: usize) {
        let filter = &mut m.get_client_mut(id).unwrap().filter;
        filter.filtered_node_ids = Some((0..=100).collect());
    }

    /// Stands in for the graph supervisor: answers with the current graph after `delay`.
    struct GraphStub {
        graph: Arc<std::sync::Mutex<Result<Arc<GraphData>, String>>>,
        delay: Duration,
    }
    impl Actor for GraphStub {
        type Context = Context<Self>;
    }
    impl Handler<GetGraphData> for GraphStub {
        type Result = ResponseFuture<Result<Arc<GraphData>, String>>;
        fn handle(&mut self, _: GetGraphData, _: &mut Self::Context) -> Self::Result {
            let (graph, delay) = (self.graph.clone(), self.delay);
            Box::pin(async move {
                actix::clock::sleep(delay).await;
                let graph = graph.lock().unwrap();
                graph.clone()
            })
        }
    }

    /// Holds chosen computations of node sets, by their number from 1.
    #[derive(Default)]
    pub(super) struct Held {
        begun: std::sync::atomic::AtomicUsize,
        held: std::sync::Mutex<std::collections::HashSet<usize>>,
    }

    impl Held {
        /// Begin the next computation, and wait while it is held, but not for ever: a test that has
        /// failed releases nothing, and its runtime waits for this thread.
        pub(super) fn wait(&self) {
            let number = 1 + self.begun.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let begun = Instant::now();
            while self.held.lock().unwrap().contains(&number)
                && begun.elapsed() < Duration::from_secs(15)
            {
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn begun(&self) -> usize {
            self.begun.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Hold the next `count` computations; returns the number of the first.
        fn hold_next(&self, count: usize) -> usize {
            let first = self.begun() + 1;
            self.held.lock().unwrap().extend(first..first + count);
            first
        }

        fn release(&self, number: usize) {
            self.held.lock().unwrap().remove(&number);
        }

        async fn until_begun(&self, number: usize) {
            let begun = async {
                while self.begun() < number {
                    actix::clock::sleep(Duration::from_millis(1)).await;
                }
            };
            let waited = tokio::time::timeout(Duration::from_secs(10), begun).await;
            waited.unwrap_or_else(|_| panic!("computation {number} does not begin"));
        }
    }

    /// [`coordinator_over`] four public pages, with positions, whose computations can be held.
    fn coordinator_held_over() -> (Addr<ClientCoordinatorActor>, SharedGraph, Arc<Held>) {
        let graph: SharedGraph = Arc::new(std::sync::Mutex::new(Ok(pages(0..=3, &[]))));
        let held = Arc::new(Held::default());
        let source = GraphStub {
            graph: graph.clone(),
            delay: Duration::ZERO,
        };
        let mut actor = ClientCoordinatorActor::new();
        actor.set_graph_source(source.start().recipient());
        actor.held = Some(held.clone());
        let coordinator = actor.start();
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=3).map(node).collect(),
        });
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        });
        (coordinator, graph, held)
    }

    /// The four pages with page 2 private.
    fn with_a_private_page() -> Arc<GraphData> {
        let mut graph = (*pages(0..=3, &[])).clone();
        graph.nodes[2].metadata.remove("public");
        Arc::new(graph)
    }

    /// Everything moves a few times, which a stream with a node set sends.
    async fn move_all(coordinator: &Addr<ClientCoordinatorActor>) {
        for step in 1..=5 {
            coordinator.do_send(PublishPositions {
                positions: (0..=3)
                    .map(|id| BinaryNodeDataClient {
                        y: step as f32 * 10.0,
                        ..node(id)
                    })
                    .collect(),
            });
            actix::clock::sleep(Duration::from_millis(20)).await;
        }
    }

    fn sign_in(client_id: usize, key: &str) -> AuthenticateClient {
        AuthenticateClient {
            client_id,
            pubkey: key.into(),
            is_power_user: false,
            read_access: SessionReadAccess::General,
            ephemeral: false,
        }
    }

    type SharedGraph = Arc<std::sync::Mutex<Result<Arc<GraphData>, String>>>;

    /// A graph of public pages; `linked` ones are linked-page stubs.
    fn pages(ids: impl IntoIterator<Item = u32>, linked: &[u32]) -> Arc<GraphData> {
        use visionclaw_domain::models::node::Node;
        let mut graph = GraphData::new();
        for id in ids {
            let mut n = Node::new_with_id(format!("n{id}.md"), Some(id));
            n.id = id; // `new_with_id` takes 0 to mean "assign one"
            n.metadata.insert("public".into(), "true".into());
            let kind = if linked.contains(&id) {
                "linked_page"
            } else {
                "page"
            };
            n.metadata.insert("type".into(), kind.into());
            graph.nodes.push(n);
        }
        Arc::new(graph)
    }

    /// A coordinator that reads its graph from a [`GraphStub`].
    fn coordinator_over(
        graph: Arc<GraphData>,
        delay: Duration,
    ) -> (Addr<ClientCoordinatorActor>, SharedGraph) {
        let shared = Arc::new(std::sync::Mutex::new(Ok(graph)));
        let stub = GraphStub {
            graph: shared.clone(),
            delay,
        }
        .start();
        let mut actor = ClientCoordinatorActor::new();
        actor.set_graph_source(stub.recipient());
        (actor.start(), shared)
    }

    async fn register(
        coordinator: &Addr<ClientCoordinatorActor>,
    ) -> (usize, Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
        let (recipients, frames) = capture_client();
        let id = coordinator
            .send(RegisterClient { recipients })
            .await
            .unwrap()
            .unwrap();
        (id, frames)
    }

    /// Every id in every frame a session was sent.
    fn all_ids(frames: &Arc<std::sync::Mutex<Vec<Vec<u8>>>>) -> std::collections::BTreeSet<u32> {
        let frames = frames.lock().unwrap();
        frames.iter().flat_map(|f| frame_ids(f)).collect()
    }

    fn filter_update(client_id: usize) -> UpdateClientFilter {
        crate::handlers::socket_flow_handler::filter_auth::filter_update_from_wire(
            client_id,
            &serde_json::json!({ "include_linked_pages": false }),
        )
    }

    /// A cache of `n` nodes (ids 1..=n) and a pump context over it.
    fn cache_of(n: u32) -> HashMap<u32, BinaryNodeDataClient> {
        (1..=n).map(|i| (i, node(i))).collect()
    }

    fn stream(chunk: usize, thr: f32, timeout_ms: u64) -> StreamSettings {
        StreamSettings {
            chunk_nodes: chunk,
            move_threshold: thr,
            ack_timeout: Duration::from_millis(timeout_ms),
        }
    }

    fn loaded() -> crate::actors::messages::NodeTypeArrays {
        crate::actors::messages::NodeTypeArrays {
            loaded: true,
            ..Default::default()
        }
    }

    fn pump_all_now(
        m: &mut ClientManager,
        cache: &HashMap<u32, BinaryNodeDataClient>,
        nta: &crate::actors::messages::NodeTypeArrays,
        set: &StreamSettings,
        seq: &mut u64,
    ) -> BroadcastResult {
        m.pump_all(
            &PumpContext {
                cache,
                nta,
                classes: &NodeClassFlags::default(),
                settings: set,
                analytics: None,
                now: Instant::now(),
            },
            seq,
        )
    }

    fn ids_of(f: &std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>, frame: usize) -> Vec<u32> {
        frame_ids(&f.lock().unwrap()[frame])
    }

    /// The sequence number a V5 frame carries.
    fn frame_seq(frame: &[u8]) -> u64 {
        u64::from_le_bytes(frame[1..9].try_into().unwrap())
    }

    /// Review U2: 0x23 frames went to every session unfiltered, so an action on a private node
    /// named that node's id to sessions that may not see it. Each session must get exactly the
    /// actions on nodes it may see; a session that may see none gets no frame.
    #[actix::test]
    async fn agent_actions_on_a_private_node_reach_only_sessions_that_may_see_it() {
        use crate::utils::binary_protocol::{decode_agent_actions, AgentActionEvent};
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        let mut m = ClientManager::new();
        let (anon_r, anon_frames) = capture_client();
        let (owner_r, owner_frames) = capture_client();
        let (anon, owner) = (m.register_client(anon_r), m.register_client(owner_r));
        let _ = anon;
        m.get_client_mut(owner).unwrap().pubkey = Some("owner-key".into());
        let nta = crate::actors::messages::NodeTypeArrays {
            loaded: true,
            private_nodes: vec![NodeVisibility::private_owned_by(5, "owner-key")],
            ..Default::default()
        };
        let act = |target: u32| {
            AgentActionEvent::new(
                900,
                target,
                crate::utils::binary_protocol::AgentActionType::Query,
                100,
            )
        };
        let targets = |f: &std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>| -> Vec<Vec<u32>> {
            f.lock()
                .unwrap()
                .iter()
                .map(|fr| {
                    decode_agent_actions(&fr[1..])
                        .unwrap()
                        .iter()
                        .map(|e| e.target_node_id)
                        .collect()
                })
                .collect()
        };

        m.broadcast_agent_actions(&[act(1), act(5)], &nta);
        m.broadcast_agent_actions(&[act(5)], &nta);
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(
            targets(&anon_frames),
            vec![vec![1]],
            "the private target never reaches anon"
        );
        assert_eq!(targets(&owner_frames), vec![vec![1, 5], vec![5]]);

        // Fail closed: with the filter on and no classification yet, nothing is sent.
        let unloaded = crate::actors::messages::NodeTypeArrays::default();
        if visionclaw_domain::utils::visibility_filter::filter_enabled() {
            m.broadcast_agent_actions(&[act(1)], &unloaded);
            actix::clock::sleep(std::time::Duration::from_millis(20)).await;
            assert_eq!(targets(&anon_frames).len(), 1);
        }
    }

    /// The connect-time sync withholds private nodes from sessions that may not see them, but
    /// the live stream used to send every node to every session (measured: an anonymous
    /// connection received all 9478 nodes in V5 frames after being sent 9470 on connect).
    /// Each session must receive exactly the nodes it is entitled to, in every frame.
    #[actix::test]
    async fn the_stream_withholds_private_nodes_from_sessions_that_may_not_see_them() {
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        let mut m = ClientManager::new();
        let (anon_r, anon_frames) = capture_client();
        let (owner_r, owner_frames) = capture_client();
        let (other_r, other_frames) = capture_client();
        let (anon, owner, other) = (
            m.register_client(anon_r),
            m.register_client(owner_r),
            m.register_client(other_r),
        );
        for id in [anon, owner, other] {
            admit(&mut m, id);
        }
        m.get_client_mut(owner).unwrap().pubkey = Some("owner-key".into());
        m.get_client_mut(other).unwrap().pubkey = Some("someone-else".into());

        let nta = crate::actors::messages::NodeTypeArrays {
            loaded: true,
            private_nodes: vec![
                NodeVisibility::private_owned_by(5, "owner-key"),
                NodeVisibility::private_unowned(6),
            ],
            ..Default::default()
        };
        let cache = cache_of(8);
        let mut seq = 0;
        pump_all_now(&mut m, &cache, &nta, &stream(100, 0.25, 500), &mut seq);
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;

        let ids = |f: &std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>| {
            let frames = f.lock().unwrap();
            assert_eq!(frames.len(), 1, "exactly one chunk per session");
            frame_ids(&frames[0])
        };
        assert_eq!(
            ids(&anon_frames),
            vec![1, 2, 3, 4, 7, 8],
            "anonymous: public only (fail closed)"
        );
        assert_eq!(
            ids(&owner_frames),
            vec![1, 2, 3, 4, 5, 7, 8],
            "the owner also sees their own private node 5, never the unowned 6"
        );
        assert_eq!(
            ids(&other_frames),
            vec![1, 2, 3, 4, 7, 8],
            "a different authenticated user sees public only"
        );
    }

    /// Fail closed: before any classification snapshot has arrived, the stream must not read
    /// "nothing is private" and send everything to everyone.
    #[actix::test]
    async fn nothing_is_streamed_until_the_visibility_policy_has_arrived() {
        let mut m = ClientManager::new();
        let (r, frames) = capture_client();
        let id = m.register_client(r);
        admit(&mut m, id);
        let cache = cache_of(4);
        let set = stream(100, 0.25, 500);
        let mut seq = 0;

        let before = pump_all_now(
            &mut m,
            &cache,
            &crate::actors::messages::NodeTypeArrays::default(),
            &set,
            &mut seq,
        );
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(before.sent, 0);
        assert!(
            frames.lock().unwrap().is_empty(),
            "no chunk before the policy is known"
        );

        pump_all_now(&mut m, &cache, &loaded(), &set, &mut seq);
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(
            frame_ids(&frames.lock().unwrap()[0]),
            vec![1, 2, 3, 4],
            "a loaded, empty policy means nothing is private"
        );
    }

    /// Nothing private in the graph: every session gets every node (when the chunk is large enough).
    #[actix::test]
    async fn with_no_private_nodes_every_session_gets_every_node() {
        let mut m = ClientManager::new();
        let (r1, f1) = capture_client();
        let (r2, f2) = capture_client();
        let (a, b) = (m.register_client(r1), m.register_client(r2));
        for id in [a, b] {
            admit(&mut m, id);
        }
        let cache = cache_of(5);
        let mut seq = 0;
        pump_all_now(&mut m, &cache, &loaded(), &stream(100, 0.25, 500), &mut seq);
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        for f in [&f1, &f2] {
            assert_eq!(frame_ids(&f.lock().unwrap()[0]), vec![1, 2, 3, 4, 5]);
        }
    }

    /// Counts binary frames it is handed (stands in for a SocketFlowServer
    /// whose socket write side is momentarily not being polled).
    struct BinaryCounter(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl Actor for BinaryCounter {
        type Context = Context<Self>;
    }
    impl Handler<CloseClientSession> for BinaryCounter {
        type Result = ();
        fn handle(&mut self, _: CloseClientSession, _: &mut Self::Context) {}
    }
    impl Handler<SendToClientBinary> for BinaryCounter {
        type Result = ();
        fn handle(&mut self, _: SendToClientBinary, _: &mut Self::Context) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    impl Handler<SendToClientText> for BinaryCounter {
        type Result = ();
        fn handle(&mut self, _: SendToClientText, _: &mut Self::Context) {}
    }
    impl Handler<crate::actors::messages::SendInitialGraphLoad> for BinaryCounter {
        type Result = ();
        fn handle(
            &mut self,
            _: crate::actors::messages::SendInitialGraphLoad,
            _: &mut Self::Context,
        ) {
        }
    }

    fn counter() -> (
        ClientRecipients,
        Addr<BinaryCounter>,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let addr = BinaryCounter(n.clone()).start();
        let r = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
        );
        (r, addr, n)
    }

    /// Regression: a client whose mailbox is momentarily full (the browser's
    /// main thread was busy, so its socket was not drained for a few seconds)
    /// used to be unregistered from the broadcast registry while its socket
    /// stayed open. It then received no position frame ever again. A full
    /// snapshot is latest-wins, so the right response to `Full` is to skip
    /// that one frame for that client and keep it registered.
    #[actix::test]
    async fn full_mailbox_skips_the_chunk_and_keeps_the_client() {
        let mut m = ClientManager::new();
        let (r, _addr, frames) = counter();
        let id = m.register_client(r);
        admit(&mut m, id);
        let cache = cache_of(1);
        let nta = loaded();
        let set = stream(100, 0.25, 500);

        // The receiver is not polled until we yield, so this fills its mailbox.
        let mut congested_seen = false;
        let mut seq = 0;
        for _ in 0..64u64 {
            let to_all = m.broadcast_to_all(vec![0u8; 8]);
            // A chunk that could not be delivered is not "in flight": it is planned again.
            let streamed = pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
            for res in [&to_all, &streamed] {
                assert!(
                    res.closed_clients.is_empty(),
                    "a congested client must not be marked for eviction"
                );
                if res.congested_clients.contains(&id) {
                    congested_seen = true;
                }
            }
        }
        assert!(
            congested_seen,
            "the mailbox should have filled at least once"
        );
        assert!(m.get_client_mut(id).is_some(), "client stays registered");

        // Once the receiver drains, the stream reaches it again. (One chunk was delivered before
        // the mailbox filled and was never acknowledged, so the client is still waiting on it: it
        // is rebuilt after the ack timeout, here reached by advancing the clock.)
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        let before = frames.load(std::sync::atomic::Ordering::SeqCst);
        let later = Instant::now() + Duration::from_secs(1);
        let res = m.pump_all(
            &PumpContext {
                cache: &cache,
                nta: &nta,
                classes: &NodeClassFlags::default(),
                settings: &set,
                analytics: None,
                now: later,
            },
            &mut seq,
        );
        assert_eq!(res.sent, 1, "the recovered client receives its chunk");
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(frames.load(std::sync::atomic::Ordering::SeqCst), before + 1);
    }

    /// Records close requests (stands in for a SocketFlowServer).
    struct CloseProbe(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl Actor for CloseProbe {
        type Context = Context<Self>;
    }
    impl Handler<SendToClientBinary> for CloseProbe {
        type Result = ();
        fn handle(&mut self, _: SendToClientBinary, _: &mut Self::Context) {}
    }
    impl Handler<SendToClientText> for CloseProbe {
        type Result = ();
        fn handle(&mut self, _: SendToClientText, _: &mut Self::Context) {}
    }
    impl Handler<crate::actors::messages::SendInitialGraphLoad> for CloseProbe {
        type Result = ();
        fn handle(
            &mut self,
            _: crate::actors::messages::SendInitialGraphLoad,
            _: &mut Self::Context,
        ) {
        }
    }
    impl Handler<CloseClientSession> for CloseProbe {
        type Result = ();
        fn handle(&mut self, _: CloseClientSession, ctx: &mut Self::Context) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ctx.stop();
        }
    }

    struct Stalled {
        recipients: ClientRecipients,
        transport_closes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        session_closes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    fn stalled_client(stall_timeout: Duration) -> Stalled {
        let session_closes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let transport_closes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let addr = CloseProbe(session_closes.clone()).start();
        let t = transport_closes.clone();
        let recipients = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.recipient(),
        )
        .with_transport(TransportCloser::new(move || {
            t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }))
        .with_stall_timeout(stall_timeout);
        Stalled {
            recipients,
            transport_closes,
            session_closes,
        }
    }

    /// A client that stays connected but never reads used to keep its
    /// registration forever, skipping every frame. Once it has stayed
    /// congested for its stall timeout (the heartbeat timeout) it is evicted,
    /// its transport is closed from outside the session actor (whose mailbox
    /// it cannot drain) and the session is told to close.
    #[actix::test]
    async fn a_client_congested_past_its_stall_timeout_is_evicted_and_closed() {
        let mut m = ClientManager::new();
        let c = stalled_client(Duration::from_millis(100));
        let id = m.register_client(c.recipients);

        // Fill the mailbox without yielding, so the probe never drains it.
        let t0 = Instant::now();
        for _ in 0..40 {
            let r = m.broadcast_to_all(vec![0u8; 8]);
            m.record_congestion(&r, t0);
        }
        assert!(
            m.evict_stalled(t0 + Duration::from_millis(99)).is_empty(),
            "not yet"
        );
        assert_eq!(m.evict_stalled(t0 + Duration::from_millis(100)), vec![id]);
        assert!(m.get_client_mut(id).is_none(), "unregistered");
        assert_eq!(
            c.transport_closes.load(std::sync::atomic::Ordering::SeqCst),
            1
        );

        // The session close was queued past the full mailbox (do_send) and is
        // handled once the session runs again.
        actix::clock::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            c.session_closes.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    /// While the layout moves, other clients acknowledge many times a second, and each
    /// acknowledgement pumps only its own client. That used to clear every other client's clock,
    /// so a stalled client was never evicted while anyone else was being served.
    #[actix::test]
    async fn a_stalled_client_is_evicted_while_another_keeps_acknowledging() {
        let mut m = ClientManager::new();
        let c = stalled_client(Duration::from_millis(100));
        let stalled = m.register_client(c.recipients);
        let t0 = Instant::now();
        for _ in 0..40 {
            let r = m.broadcast_to_all(vec![0u8; 8]);
            m.record_congestion(&r, t0);
        }
        let (r, _frames) = capture_client();
        let reading = m.register_client(r);
        admit(&mut m, reading);
        let (nta, set, mut seq) = (loaded(), stream(100, 0.0, 500), 0u64);
        for (ms, evicted) in [
            (0, vec![]),
            (50, vec![]),
            (99, vec![]),
            (100, vec![stalled]),
        ] {
            let now = t0 + Duration::from_millis(ms);
            let mut moved = node(1);
            moved.x = 10.0 + ms as f32;
            let cache = HashMap::from([(1, moved)]);
            let cx = PumpContext {
                cache: &cache,
                nta: &nta,
                classes: &NodeClassFlags::default(),
                settings: &set,
                analytics: None,
                now,
            };
            let result = m.pump_client(reading, &cx, &mut seq);
            assert_eq!(result.delivered_clients, vec![reading]);
            m.record_congestion(&result, now);
            assert_eq!(m.evict_stalled(now), evicted, "at {ms} ms");
            assert_eq!(m.acknowledge(reading, seq), Some(1));
        }
        assert!(m.get_client(reading).is_some());
    }

    /// The other side of leaving untried clients alone: one that was congested, drained its mailbox
    /// and holds the latest positions gets no further delivery to clear its clock.
    #[actix::test]
    async fn a_client_that_recovers_and_goes_quiet_is_kept() {
        for acknowledges_late in [false, true] {
            let mut m = ClientManager::new();
            let c = stalled_client(Duration::from_millis(100));
            let id = m.register_client(c.recipients);
            admit(&mut m, id);
            let cache = cache_of(3);
            let (nta, set, mut seq) = (loaded(), stream(100, 0.25, 60_000), 0u64);
            pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
            if !acknowledges_late {
                m.acknowledge(id, seq);
            }
            let t0 = Instant::now();
            for _ in 0..40 {
                let r = m.broadcast_to_all(vec![0u8; 8]);
                m.record_congestion(&r, t0);
            }
            assert!(m.get_client(id).unwrap().congested_since.is_some());
            actix::clock::sleep(Duration::from_millis(20)).await; // the probe drains
            if acknowledges_late {
                m.acknowledge(id, seq);
            } else {
                let quiet = pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
                assert_eq!(quiet.sent, 0, "it holds everything");
            }
            assert!(m.evict_stalled(t0 + Duration::from_secs(10)).is_empty());
        }
    }

    /// Nothing to send is not proof that a client reads. Its clock used to stop on every tick once
    /// the layout had settled, or while its node set was being recomputed, so a client that stopped
    /// reading then was never evicted and its queue kept growing.
    #[actix::test]
    async fn a_client_that_stops_reading_is_evicted_even_with_no_positions_to_send() {
        for (case, set_computed, policy) in [
            ("settled", true, loaded()),
            ("no node set", false, loaded()),
            ("no classification", true, Default::default()),
        ] {
            let mut m = ClientManager::new();
            let c = stalled_client(Duration::from_millis(100));
            let id = m.register_client(c.recipients);
            admit(&mut m, id);
            let cache = cache_of(3);
            let (set, mut seq) = (stream(100, 0.25, 60_000), 0u64);
            pump_all_now(&mut m, &cache, &loaded(), &set, &mut seq);
            m.acknowledge(id, seq);
            if !set_computed {
                m.get_client_mut(id).unwrap().filter.filtered_node_ids = None;
            }
            // Other frames fill the mailbox; the session never runs (no await here).
            let t0 = Instant::now();
            for _ in 0..40 {
                let r = m.broadcast_to_all(vec![0u8; 8]);
                m.record_congestion(&r, t0);
                let quiet = pump_all_now(&mut m, &cache, &policy, &set, &mut seq);
                assert_eq!(quiet.sent, 0, "{case}");
            }
            assert!(m.evict_stalled(t0 + Duration::from_millis(99)).is_empty());
            assert_eq!(
                m.evict_stalled(t0 + Duration::from_millis(100)),
                vec![id],
                "{case}"
            );
        }
    }

    /// A client that drains again before its stall timeout is not evicted.
    #[actix::test]
    async fn a_client_that_recovers_before_the_stall_timeout_is_kept() {
        let mut m = ClientManager::new();
        let c = stalled_client(Duration::from_millis(100));
        let id = m.register_client(c.recipients);
        let t0 = Instant::now();
        for _ in 0..40 {
            let r = m.broadcast_to_all(vec![0u8; 8]);
            m.record_congestion(&r, t0);
        }
        actix::clock::sleep(Duration::from_millis(20)).await; // the probe drains
        let r = m.broadcast_to_all(vec![0u8; 8]);
        assert_eq!(r.sent, 1);
        m.record_congestion(&r, t0 + Duration::from_millis(50));
        assert!(m.evict_stalled(t0 + Duration::from_millis(500)).is_empty());
        assert!(m.get_client_mut(id).is_some());
        assert_eq!(
            c.transport_closes.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    /// A client whose socket actor has stopped is still reported for eviction.
    #[actix::test]
    async fn closed_mailbox_is_reported_for_eviction() {
        struct StopsAtOnce;
        impl Actor for StopsAtOnce {
            type Context = Context<Self>;
            fn started(&mut self, ctx: &mut Self::Context) {
                ctx.stop();
            }
        }
        impl Handler<CloseClientSession> for StopsAtOnce {
            type Result = ();
            fn handle(&mut self, _: CloseClientSession, _: &mut Self::Context) {}
        }
        impl Handler<SendToClientBinary> for StopsAtOnce {
            type Result = ();
            fn handle(&mut self, _: SendToClientBinary, _: &mut Self::Context) {}
        }
        impl Handler<SendToClientText> for StopsAtOnce {
            type Result = ();
            fn handle(&mut self, _: SendToClientText, _: &mut Self::Context) {}
        }
        impl Handler<crate::actors::messages::SendInitialGraphLoad> for StopsAtOnce {
            type Result = ();
            fn handle(
                &mut self,
                _: crate::actors::messages::SendInitialGraphLoad,
                _: &mut Self::Context,
            ) {
            }
        }
        let addr = StopsAtOnce.start();
        let r = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
        );
        let mut m = ClientManager::new();
        let id = m.register_client(r);
        actix::clock::sleep(std::time::Duration::from_millis(20)).await;
        let res = m.broadcast_to_all(vec![0u8; 8]);
        assert_eq!(res.closed_clients, vec![id]);
        assert!(res.congested_clients.is_empty());
    }

    #[test]
    fn test_client_manager_registration() {
        let manager = ClientManager::new();
        assert_eq!(manager.get_client_count(), 0);
    }

    /// The classification of a graph whose nodes are all knowledge nodes, `private` ones unowned.
    fn graph_of(
        ids: std::ops::RangeInclusive<u32>,
        private: &[u32],
    ) -> crate::actors::messages::NodeTypeArrays {
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        crate::actors::messages::NodeTypeArrays {
            knowledge_ids: ids.collect(),
            private_nodes: private
                .iter()
                .map(|&id| NodeVisibility::private_unowned(id))
                .collect(),
            loaded: true,
            ..Default::default()
        }
    }

    fn cached_ids(actor: &ClientCoordinatorActor) -> Vec<u32> {
        let mut ids: Vec<u32> = actor.position_cache.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// The cache only ever grew, so when a sync shrank the graph the old tail ids went on being
    /// streamed to every new client, a formerly private one included.
    #[actix::test]
    async fn a_new_client_is_not_sent_nodes_that_have_left_the_graph() {
        for private in [&[][..], &[9][..]] {
            let (coordinator, graph) = coordinator_over(pages(0..=9, &[]), Duration::ZERO);
            for (ids, private) in [(0..=9, private), (0..=4, &[][..])] {
                *graph.lock().unwrap() = Ok(pages(ids.clone(), &[]));
                coordinator.do_send(UpdateNodeTypeArrays {
                    arrays: graph_of(ids.clone(), private),
                });
                coordinator.do_send(PublishPositions {
                    positions: ids.map(node).collect(),
                });
            }
            // Admit the old ids too: the cache itself must have dropped them.
            *graph.lock().unwrap() = Ok(pages(0..=9, &[]));
            let (_, frames) = register(&coordinator).await;
            actix::clock::sleep(Duration::from_millis(50)).await;
            assert_eq!(
                ids_of(&frames, 0),
                vec![0, 1, 2, 3, 4],
                "private before: {private:?}"
            );
        }
    }

    /// The physics leaves out a node whose position is not finite. That node keeps its last value
    /// while it is in the graph, and loses it when the graph drops it, whichever message is first.
    #[test]
    fn an_omitted_node_keeps_its_last_position_only_while_it_is_in_the_graph() {
        let mut actor = ClientCoordinatorActor::new();
        actor.update_node_type_arrays(graph_of(0..=4, &[]));
        actor.replace_position_cache((0..=4).map(node).collect());
        actor.replace_position_cache((0..=3).map(node).collect());
        assert_eq!(cached_ids(&actor), vec![0, 1, 2, 3, 4], "node 4 is held");
        actor.update_node_type_arrays(graph_of(0..=3, &[]));
        assert_eq!(cached_ids(&actor), vec![0, 1, 2, 3], "node 4 was removed");

        // The physics ran a last step of the old graph before it was handed the new one.
        actor.replace_position_cache((0..=4).map(node).collect());
        actor.replace_position_cache((0..=3).map(node).collect());
        assert_eq!(cached_ids(&actor), vec![0, 1, 2, 3]);
    }

    /// Linked-page stubs are outside the default scope, and the filter being off (the shipped
    /// default) does not widen it: they used to be streamed to clients that throw them away.
    #[actix::test]
    async fn a_linked_page_is_streamed_only_once_linked_pages_are_included() {
        let (coordinator, _) = coordinator_over(pages(0..=4, &[3]), Duration::ZERO);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=4, &[]),
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=4).map(node).collect(),
        });
        let (id, frames) = register(&coordinator).await;
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        actix::clock::sleep(Duration::from_millis(150)).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 4].into());

        let update = UpdateClientFilter {
            include_linked_pages: Some(true),
            ..filter_update(id)
        };
        assert!(!update.enabled, "the filter itself stays off");
        coordinator.send(update).await.unwrap().unwrap();
        actix::clock::sleep(Duration::from_millis(400)).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3, 4].into());
    }

    /// A headset states no scope of its own, so the stored setting decides: at registration, and
    /// when it is changed. Its quality toggle, which leaves the scope out, does not change that; a
    /// client that did state one keeps it.
    #[actix::test]
    async fn the_stored_setting_scopes_a_session_that_states_none() {
        use crate::ports::settings_repository::{SettingValue, SettingsRepository};
        use crate::settings::models::NodeFilterSettings;
        let repo =
            crate::adapters::SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
                .await
                .unwrap();
        let stored = NodeFilterSettings {
            include_linked_pages: true,
            ..Default::default()
        };
        repo.set_setting(
            "node_filter",
            SettingValue::Json(serde_json::to_value(&stored).unwrap()),
            None,
        )
        .await
        .unwrap();
        let stub = GraphStub {
            graph: Arc::new(std::sync::Mutex::new(Ok(pages(0..=4, &[3])))),
            delay: Duration::ZERO,
        }
        .start();
        let mut actor = ClientCoordinatorActor::new();
        actor.set_graph_source(stub.recipient());
        actor.set_settings_repository(Arc::new(repo));
        let coordinator = actor.start();
        // Registered at once: the stored scope must already apply.
        let (headset, headset_frames) = register(&coordinator).await;
        let (desktop, desktop_frames) = register(&coordinator).await;
        coordinator
            .send(filter_update(desktop)) // states "no linked pages"
            .await
            .unwrap()
            .unwrap();
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.0,
            ack_timeout_ms: 20,
        });
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=4, &[]),
        });
        let mut step = 0.0;
        let mut streamed = async |expected_headset: &[u32], what: &str| {
            actix::clock::sleep(Duration::from_millis(400)).await;
            headset_frames.lock().unwrap().clear();
            desktop_frames.lock().unwrap().clear();
            step += 10.0;
            coordinator.do_send(PublishPositions {
                positions: (0..=4)
                    .map(|id| BinaryNodeDataClient {
                        y: step,
                        ..node(id)
                    })
                    .collect(),
            });
            actix::clock::sleep(Duration::from_millis(400)).await;
            let expected = expected_headset.iter().copied().collect();
            assert_eq!(all_ids(&headset_frames), expected, "{what}");
            assert_eq!(all_ids(&desktop_frames), [0, 1, 2, 4].into(), "{what}");
        };
        streamed(&[0, 1, 2, 3, 4], "stored: linked pages on").await;
        for enabled in [true, false] {
            let toggle = crate::handlers::socket_flow_handler::filter_auth::filter_update_from_wire(
                headset,
                &serde_json::json!({ "enabled": enabled, "filter_by_quality": enabled }),
            );
            coordinator.send(toggle).await.unwrap().unwrap();
            streamed(&[0, 1, 2, 3, 4], "quality toggled").await;
        }
        coordinator.do_send(StoredLinkedPageScope {
            include_linked_pages: false,
        });
        streamed(&[0, 1, 2, 4], "switched off").await;
        coordinator.do_send(StoredLinkedPageScope {
            include_linked_pages: true,
        });
        streamed(&[0, 1, 2, 3, 4], "and on again").await;
    }

    /// Nothing is streamed before the client's node set is computed, and the stream starts as soon
    /// as it is (not at a later tick or publish).
    #[actix::test]
    async fn the_stream_waits_for_the_node_set_and_starts_when_it_is_computed() {
        let delay = Duration::from_millis(200);
        let (coordinator, _) = coordinator_over(pages(0..=4, &[]), delay);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=4, &[]),
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=4).map(node).collect(),
        });
        let (_, frames) = register(&coordinator).await;
        let registered = Instant::now();
        actix::clock::sleep(delay / 2).await;
        assert!(frames.lock().unwrap().is_empty(), "no set yet: nothing");
        while frames.lock().unwrap().is_empty() {
            assert!(registered.elapsed() < delay * 4, "the stream never started");
            actix::clock::sleep(Duration::from_millis(2)).await;
        }
        eprintln!(
            "first chunk {:?} after registration, graph read takes {delay:?}",
            registered.elapsed()
        );
        assert_eq!(ids_of(&frames, 0), vec![0, 1, 2, 3, 4]);
    }

    /// A failed graph read does not leave a client without positions for good.
    #[actix::test]
    async fn a_client_whose_node_set_could_not_be_computed_is_tried_again() {
        let (coordinator, graph) = coordinator_over(pages(0..=4, &[]), Duration::ZERO);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=4, &[]),
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=4).map(node).collect(),
        });
        actix::clock::sleep(Duration::from_millis(20)).await;
        // The supervisor hides an absent graph actor behind an empty graph.
        for failure in [Err("store busy".into()), Ok(Arc::new(GraphData::default()))] {
            *graph.lock().unwrap() = failure;
            let (_, frames) = register(&coordinator).await;
            actix::clock::sleep(Duration::from_millis(100)).await;
            assert!(frames.lock().unwrap().is_empty());
            *graph.lock().unwrap() = Ok(pages(0..=4, &[]));
            // On a busy machine the retry comes later than its timer says.
            for _ in 0..100 {
                actix::clock::sleep(SCOPE_RETRY / 5).await;
                if !frames.lock().unwrap().is_empty() {
                    break;
                }
            }
            assert_eq!(all_ids(&frames), [0, 1, 2, 3, 4].into());
        }
    }

    /// The set follows the identity: an owner who signs in on an open socket is streamed their own
    /// private node, which the anonymous set left out.
    #[actix::test]
    async fn signing_in_adds_the_owners_private_node_to_the_stream() {
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        let mut graph = (*pages(0..=4, &[])).clone();
        graph.nodes[2].metadata.remove("public");
        graph.nodes[2]
            .metadata
            .insert("owner_pubkey".into(), "owner-key".into());
        let graph = Arc::new(graph);
        let (coordinator, shared) = coordinator_over(graph.clone(), Duration::ZERO);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: crate::actors::messages::NodeTypeArrays {
                private_nodes: vec![NodeVisibility::private_owned_by(2, "owner-key")],
                ..graph_of(0..=4, &[])
            },
        });
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=4).map(node).collect(),
        });
        let (client_id, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        assert_eq!(all_ids(&frames), [0, 1, 3, 4].into());
        // The graph cannot be read at that moment: the retry must cover this too.
        *shared.lock().unwrap() = Err("store busy".into());
        coordinator
            .send(AuthenticateClient {
                client_id,
                pubkey: "owner-key".into(),
                is_power_user: false,
                read_access: SessionReadAccess::General,
                ephemeral: false,
            })
            .await
            .unwrap()
            .unwrap();
        actix::clock::sleep(Duration::from_millis(50)).await;
        *shared.lock().unwrap() = Ok(graph);
        actix::clock::sleep(SCOPE_RETRY + Duration::from_millis(600)).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3, 4].into());
    }

    /// Through the real supervisor: when it replaces the graph, the classification and the node
    /// sets are read from the new graph. It used to notify before forwarding the change.
    #[actix::test]
    async fn a_replaced_graph_is_the_one_the_coordinator_is_told_about() {
        use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
        use crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository;
        let store = Arc::new(oxigraph::store::Store::new().unwrap());
        let coordinator = ClientCoordinatorActor::new().start();
        let supervisor = GraphServiceSupervisor::new(
            Arc::new(OxigraphGraphRepository::from_store(store)),
            coordinator.clone(),
        )
        .start();
        coordinator.do_send(SetGraphServiceAddress {
            addr: supervisor.clone(),
        });
        let (_, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        supervisor
            .send(UpdateGraphData {
                graph_data: pages(1..=3, &[]),
            })
            .await
            .unwrap()
            .unwrap();
        actix::clock::sleep(Duration::from_millis(100)).await;
        coordinator.do_send(PublishPositions {
            positions: (1..=3).map(node).collect(),
        });
        actix::clock::sleep(Duration::from_millis(100)).await;
        assert_eq!(all_ids(&frames), [1, 2, 3].into());
        let first = frames.lock().unwrap()[0].clone();
        let id = u32::from_le_bytes(first[9..13].try_into().unwrap());
        assert!(
            crate::utils::binary_protocol::is_knowledge_node(id),
            "classified from the new graph"
        );
    }

    /// What a session was sent, in order: "graph" for a graph load, else the text frame.
    struct ReplyCapture(Arc<std::sync::Mutex<Vec<String>>>);

    /// Wait for the counts, however busy the machine is, and then for anything sent after them.
    async fn counts_arrived(seen: &std::sync::Mutex<Vec<String>>) {
        for _ in 0..1000 {
            let here = |f: &String| f.contains("filter_update_success");
            if seen.lock().unwrap().iter().any(here) {
                break;
            }
            actix::clock::sleep(Duration::from_millis(10)).await;
        }
        actix::clock::sleep(Duration::from_millis(30)).await;
    }

    impl Actor for ReplyCapture {
        type Context = Context<Self>;
    }
    impl Handler<SendToClientText> for ReplyCapture {
        type Result = ();
        fn handle(&mut self, m: SendToClientText, _: &mut Self::Context) {
            self.0.lock().unwrap().push(m.0);
        }
    }
    impl Handler<SendInitialGraphLoad> for ReplyCapture {
        type Result = ();
        fn handle(&mut self, _: SendInitialGraphLoad, _: &mut Self::Context) {
            self.0.lock().unwrap().push("graph".into());
        }
    }
    impl Handler<SendToClientBinary> for ReplyCapture {
        type Result = ();
        fn handle(&mut self, _: SendToClientBinary, _: &mut Self::Context) {}
    }
    impl Handler<CloseClientSession> for ReplyCapture {
        type Result = ();
        fn handle(&mut self, _: CloseClientSession, _: &mut Self::Context) {}
    }

    /// One connection that sends filter updates.
    struct FilterSession {
        coordinator: Addr<ClientCoordinatorActor>,
        id: usize,
        seen: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl FilterSession {
        async fn connect(coordinator: &Addr<ClientCoordinatorActor>) -> Self {
            let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
            let addr = ReplyCapture(seen.clone()).start();
            let recipients = ClientRecipients::new(
                addr.clone().recipient(),
                addr.clone().recipient(),
                addr.clone().recipient(),
                addr.recipient(),
            );
            let id = coordinator
                .send(RegisterClient { recipients })
                .await
                .unwrap()
                .unwrap();
            Self {
                coordinator: coordinator.clone(),
                id,
                seen,
            }
        }

        /// Send a filter update claiming `held`; returns whether a graph came back, and the
        /// revision the counts named.
        async fn update(
            &self,
            held: Option<&str>,
            change: impl FnOnce(&mut UpdateClientFilter),
        ) -> (bool, String) {
            self.seen.lock().unwrap().clear();
            let mut update = filter_update(self.id);
            update.held_topology = held.map(|revision| HeldTopology {
                revision: revision.into(),
                connect_load_limit: 3000,
            });
            change(&mut update);
            self.coordinator.send(update).await.unwrap().unwrap();
            counts_arrived(&self.seen).await;
            let seen = self.seen.lock().unwrap();
            let counts: serde_json::Value = serde_json::from_str(seen.last().unwrap()).unwrap();
            assert_eq!(counts["type"], "filter_update_success", "counts come last");
            let revision = counts["data"]["topologyRevision"].as_str().unwrap();
            (seen.iter().any(|f| f == "graph"), revision.to_string())
        }
    }

    fn unchanged(_: &mut UpdateClientFilter) {}

    #[actix::test]
    async fn a_reconnecting_client_is_sent_the_graph_only_if_its_own_is_out_of_date() {
        let (coordinator, graph) = coordinator_over(pages(1..=5, &[4]), Duration::ZERO);
        let first = FilterSession::connect(&coordinator).await;
        let (sent, r1) = first.update(None, unchanged).await;
        assert!(sent, "no revision: the graph, as before");
        let (sent, again) = first.update(Some(&r1), unchanged).await;
        assert!(!sent, "the revision it was just given");
        assert_eq!(again, r1);

        let second = FilterSession::connect(&coordinator).await;
        assert_eq!(
            second.update(Some(&r1), unchanged).await,
            (false, r1.clone())
        );
        let grey_only = |u: &mut UpdateClientFilter| {
            u.enabled = true;
            u.quality_threshold = 0.9;
        };
        assert!(
            !second.update(Some(&r1), grey_only).await.0,
            "a filter that only greys nodes leaves the graph as it is"
        );
        assert!(second.update(Some("something-else"), unchanged).await.0);

        // Wider scope: another graph.
        let third = FilterSession::connect(&coordinator).await;
        let (sent, wide) = third
            .update(Some(&r1), |u| u.include_linked_pages = Some(true))
            .await;
        assert!(sent);
        assert_ne!(wide, r1);
        // Back again, still naming r1 because the wide reply had not arrived when it was sent.
        assert!(
            third.update(Some(&r1), unchanged).await.0,
            "it was sent another graph since"
        );

        // A changed label, before the coordinator has been told of any change.
        let mut renamed = (*pages(1..=5, &[4])).clone();
        renamed.nodes[0].label = "renamed".into();
        *graph.lock().unwrap() = Ok(Arc::new(renamed));
        let fourth = FilterSession::connect(&coordinator).await;
        assert!(fourth.update(Some(&r1), unchanged).await.0);

        // Changed back, and announced: the client may have fetched the graph in between.
        *graph.lock().unwrap() = Ok(pages(1..=5, &[4]));
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(1..=5, &[]),
        });
        let fifth = FilterSession::connect(&coordinator).await;
        let (sent, r2) = fifth.update(Some(&r1), unchanged).await;
        assert!(sent);
        assert_ne!(r2, r1);
    }

    /// The node set is computed off the actor. A sign-in that lands during that must not be undone
    /// by the set computed for the identity before it.
    #[actix::test]
    async fn a_sign_in_while_a_filter_is_being_answered_is_not_undone() {
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        let mut graph = (*pages(1..=3000, &[])).clone();
        graph.nodes[2].metadata.remove("public");
        graph.nodes[2]
            .metadata
            .insert("owner_pubkey".into(), "owner-key".into());
        let (coordinator, _) = coordinator_over(Arc::new(graph), Duration::ZERO);
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: crate::actors::messages::NodeTypeArrays {
                private_nodes: vec![NodeVisibility::private_owned_by(3, "owner-key")],
                ..graph_of(1..=3000, &[])
            },
        });
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 5000,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        coordinator.do_send(PublishPositions {
            positions: (1..=3000).map(node).collect(),
        });
        for ms in 0..12 {
            let (client_id, frames) = register(&coordinator).await;
            actix::clock::sleep(Duration::from_millis(20)).await;
            coordinator.do_send(filter_update(client_id));
            actix::clock::sleep(Duration::from_millis(ms)).await;
            coordinator.do_send(AuthenticateClient {
                client_id,
                pubkey: "owner-key".into(),
                is_power_user: false,
                read_access: SessionReadAccess::General,
                ephemeral: false,
            });
            // Long enough for the answer to be computed, twice if need be.
            actix::clock::sleep(Duration::from_millis(400)).await;
            frames.lock().unwrap().clear();
            actix::clock::sleep(Duration::from_millis(400)).await;
            assert!(
                all_ids(&frames).contains(&3),
                "signed in {ms} ms after the filter update"
            );
            coordinator
                .send(UnregisterClient { client_id })
                .await
                .unwrap()
                .unwrap();
        }
    }

    /// Counts sent because the graph changed come without a graph, so they name none: a client
    /// that stored it would claim a graph it never received.
    #[actix::test]
    async fn counts_sent_on_a_graph_change_carry_no_revision() {
        let (coordinator, _) = coordinator_over(pages(1..=5, &[]), Duration::ZERO);
        let session = FilterSession::connect(&coordinator).await;
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(1..=5, &[]),
        });
        counts_arrived(&session.seen).await;
        let seen = session.seen.lock().unwrap();
        assert!(seen.iter().any(|f| f.contains("filter_update_success")));
        assert!(seen.iter().all(|f| !f.contains("topologyRevision")));
    }

    /// The capped load every connection starts with can replace the graph a client held.
    #[actix::test]
    async fn a_graph_the_connect_load_may_have_replaced_is_sent_again() {
        // 6 nodes in view, 4 in scope (two linked-page stubs).
        let (coordinator, _) = coordinator_over(pages(1..=6, &[5, 6]), Duration::ZERO);
        let first = FilterSession::connect(&coordinator).await;
        let (_, r) = first.update(None, unchanged).await;
        for (limit, sent) in [(3, false), (4, true), (5, true), (6, false)] {
            let session = FilterSession::connect(&coordinator).await;
            let capped = |u: &mut UpdateClientFilter| {
                u.held_topology.as_mut().unwrap().connect_load_limit = limit;
            };
            assert_eq!(
                session.update(Some(&r), capped).await.0,
                sent,
                "cap {limit}"
            );
        }
        let removing = |u: &mut UpdateClientFilter| {
            u.enabled = true;
            u.server_remove = true;
        };
        let session = FilterSession::connect(&coordinator).await;
        let (_, r) = session.update(None, removing).await;
        let session = FilterSession::connect(&coordinator).await;
        assert!(session.update(Some(&r), removing).await.0, "removal is on");
    }

    /// The revision follows what the caller may see and nothing else that differs per read.
    #[test]
    fn the_revision_names_the_callers_view_of_the_graph() {
        let revision = |graph: &Arc<GraphData>, caller: Option<&str>| {
            let mut filter = ClientFilter::default();
            let view = recompute_scope(&mut filter, graph, caller, true);
            topology_revision("e", &filter, &view)
        };
        let public = pages(1..=3, &[]);
        assert_eq!(revision(&public, None), revision(&public, Some("owner")));

        let mut moved = (*public).clone();
        moved.nodes[1].data.x += 5.0;
        assert_eq!(
            revision(&Arc::new(moved), None),
            revision(&public, None),
            "positions are streamed, not named"
        );

        let mut hidden = (*public).clone();
        hidden.nodes[2].metadata.remove("public");
        hidden.nodes[2]
            .metadata
            .insert("owner_pubkey".into(), "owner".into());
        let hidden = Arc::new(hidden);
        assert_ne!(revision(&hidden, None), revision(&public, None));
        assert_ne!(revision(&hidden, None), revision(&hidden, Some("owner")));

        let mut linked = (*public).clone();
        linked
            .edges
            .push(visionclaw_domain::models::edge::Edge::new(1, 2, 1.0));
        assert_ne!(revision(&Arc::new(linked), None), revision(&public, None));
    }

    /// The stream's sets are those of the callers' views, though no view is built for them: also with
    /// removal and a cap, where a hidden page's links must not lift the page they lead to.
    #[test]
    fn the_node_sets_are_those_of_the_callers_views() {
        use visionclaw_domain::models::edge::Edge;
        let mut graph = (*pages(0..=9, &[7])).clone();
        for id in [4, 5, 6] {
            let metadata = &mut graph.nodes[id].metadata;
            metadata.remove("public");
            metadata.insert("owner_pubkey".into(), "owner".into());
        }
        graph.nodes[1]
            .metadata
            .insert("quality_score".into(), "0.1".into());
        // Node 9 has most links, but only to hidden pages; node 8 has two that everybody sees.
        graph.edges = [(9, 4), (9, 5), (9, 6), (8, 2), (8, 3)]
            .map(|(a, b)| Edge::new(a, b, 1.0))
            .into();
        let graph = Arc::new(graph);
        let removing = ClientFilter {
            enabled: true,
            server_remove: true,
            ..ClientFilter::default()
        };
        let filters = [
            ClientFilter::default(),
            ClientFilter {
                include_linked_pages: true,
                ..ClientFilter::default()
            },
            removing.clone(),
            ClientFilter {
                max_nodes: Some(1),
                ..removing
            },
        ];
        for on in [true, false] {
            let mut clients = Vec::new();
            for who in [None, Some("owner"), Some("stranger")] {
                for filter in &filters {
                    clients.push(NodeSetInputs {
                        client_id: clients.len(),
                        version: 0,
                        pubkey: who.map(str::to_owned),
                        filter: filter.clone(),
                    });
                }
            }
            compute_node_sets(&mut clients, &graph, on);
            for client in &clients {
                let mut expected = filters[client.client_id % filters.len()].clone();
                recompute_scope(&mut expected, &graph, client.pubkey.as_deref(), on);
                assert_eq!(client.filter.filtered_node_ids, expected.filtered_node_ids);
                assert_eq!(client.filter.considered_nodes, expected.considered_nodes);
            }
            let best = clients[3].filter.filtered_node_ids.clone().unwrap();
            assert_eq!(best, HashSet::from([if on { 8 } else { 9 }]));
        }
    }

    /// From the moment the graph has changed until the new sets are there, nobody is sent anything:
    /// by the old set, a page that has just become private would still go out.
    #[actix::test]
    async fn a_page_that_becomes_private_is_not_sent_while_the_new_set_is_computed() {
        let (coordinator, shared) = coordinator_over(pages(0..=3, &[]), Duration::from_millis(150));
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        // The policy names no private node, so that the node set alone decides.
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        });
        coordinator.do_send(PublishPositions {
            positions: (0..=3).map(node).collect(),
        });
        let (_, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(500)).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3].into());

        let mut graph = (*pages(0..=3, &[])).clone();
        graph.nodes[2].metadata.remove("public");
        *shared.lock().unwrap() = Ok(Arc::new(graph));
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        });
        frames.lock().unwrap().clear();
        for step in 1..=5 {
            coordinator.do_send(PublishPositions {
                positions: (0..=3)
                    .map(|id| BinaryNodeDataClient {
                        y: step as f32 * 10.0,
                        ..node(id)
                    })
                    .collect(),
            });
            actix::clock::sleep(Duration::from_millis(20)).await;
        }
        assert!(all_ids(&frames).is_empty(), "the new set is not there yet");
        actix::clock::sleep(Duration::from_millis(500)).await;
        assert_eq!(all_ids(&frames), [0, 1, 3].into());
    }

    /// Whoever signs in as somebody else is sent nothing by the set of the first.
    #[actix::test]
    async fn another_identity_does_not_inherit_the_node_set() {
        let mut graph = (*pages(0..=2, &[])).clone();
        graph.nodes[2].metadata.remove("public");
        graph.nodes[2]
            .metadata
            .insert("owner_pubkey".into(), "owner-key".into());
        let (coordinator, _) = coordinator_over(Arc::new(graph), Duration::from_millis(150));
        coordinator.do_send(ConfigureStream {
            chunk_nodes: 100,
            move_threshold: 0.25,
            ack_timeout_ms: 20,
        });
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=2, &[]),
        });
        let (client_id, frames) = register(&coordinator).await;
        let sign_in = |key: &str| AuthenticateClient {
            client_id,
            pubkey: key.into(),
            is_power_user: false,
            read_access: SessionReadAccess::General,
            ephemeral: false,
        };
        coordinator
            .send(sign_in("owner-key"))
            .await
            .unwrap()
            .unwrap();
        actix::clock::sleep(Duration::from_millis(500)).await;
        coordinator
            .send(sign_in("stranger"))
            .await
            .unwrap()
            .unwrap();
        frames.lock().unwrap().clear();
        coordinator.do_send(PublishPositions {
            positions: (0..=2).map(node).collect(),
        });
        actix::clock::sleep(Duration::from_millis(50)).await;
        assert!(all_ids(&frames).is_empty(), "the new set is not there yet");
        actix::clock::sleep(Duration::from_millis(500)).await;
        assert_eq!(all_ids(&frames), [0, 1].into());
    }

    /// A set computed for a client as it was before is not the client's of now.
    #[actix::test]
    async fn a_set_of_an_earlier_identity_is_not_taken() {
        let mut actor = ClientCoordinatorActor::new();
        let (recipients, _) = capture_client();
        let client_id = actor
            .client_manager
            .write()
            .unwrap()
            .register_client(recipients);
        let change = |version: u64| {
            let mut manager = actor.client_manager.write().unwrap();
            manager.get_client_mut(client_id).unwrap().scope_version = version;
        };
        change(2);
        let set = |version: u64| NodeSetInputs {
            client_id,
            version,
            pubkey: None,
            filter: ClientFilter {
                filtered_node_ids: Some([7].into()),
                ..ClientFilter::default()
            },
        };
        let has_set = |actor: &ClientCoordinatorActor| {
            let manager = actor.client_manager.read().unwrap();
            let client = manager.get_client(client_id).unwrap();
            client.filter.filtered_node_ids.is_some()
        };
        for other in [1, 3] {
            actor.take_node_sets(vec![set(other)]);
            assert!(!has_set(&actor), "version {other} is not that of now");
        }
        actor.take_node_sets(vec![set(2)]);
        assert!(has_set(&actor));
    }

    /// The graph changes while the sets of all clients are computed: those are not taken.
    #[actix::test]
    async fn sets_of_the_graph_before_are_computed_again() {
        let (coordinator, graph, held) = coordinator_held_over();
        let (_, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(200)).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3].into());

        let change = || UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        };
        let first = held.hold_next(2);
        coordinator.do_send(change());
        held.until_begun(first).await;
        *graph.lock().unwrap() = Ok(with_a_private_page());
        coordinator.send(change()).await.unwrap();
        frames.lock().unwrap().clear();
        held.release(first);
        held.until_begun(first + 1).await;
        move_all(&coordinator).await;
        assert!(all_ids(&frames).is_empty(), "the first set is void");
        held.release(first + 1);
        move_all(&coordinator).await;
        assert_eq!(all_ids(&frames), [0, 1, 3].into());
    }

    /// The same for the set of one client that signs in.
    #[actix::test]
    async fn a_clients_set_of_the_graph_before_is_computed_again() {
        let (coordinator, graph, held) = coordinator_held_over();
        let (client_id, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(200)).await;

        let own = held.hold_next(3);
        let signed_in = coordinator.send(sign_in(client_id, "somebody")).await;
        signed_in.unwrap().unwrap();
        held.until_begun(own).await;
        *graph.lock().unwrap() = Ok(with_a_private_page());
        let change = UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        };
        coordinator.send(change).await.unwrap();
        held.until_begun(own + 1).await;
        frames.lock().unwrap().clear();
        held.release(own);
        held.until_begun(own + 2).await;
        move_all(&coordinator).await;
        assert!(all_ids(&frames).is_empty(), "the first set is void");
        held.release(own + 1);
        held.release(own + 2);
        move_all(&coordinator).await;
        assert_eq!(all_ids(&frames), [0, 1, 3].into());
    }

    /// The sets of all clients are being computed when one signs in and its own computation fails:
    /// the common one passes it over, so it has to be tried again after that.
    #[actix::test]
    async fn a_client_that_fails_during_a_refresh_is_tried_again() {
        let (coordinator, graph, held) = coordinator_held_over();
        let (client_id, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(200)).await;

        let all = held.hold_next(1);
        let change = UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        };
        coordinator.do_send(change);
        held.until_begun(all).await;
        *graph.lock().unwrap() = Err("not now".into());
        let signed_in = coordinator.send(sign_in(client_id, "somebody")).await;
        signed_in.unwrap().unwrap();
        // The retry comes while the sets of all are still being computed.
        actix::clock::sleep(SCOPE_RETRY + Duration::from_millis(300)).await;
        *graph.lock().unwrap() = Ok(pages(0..=3, &[]));
        frames.lock().unwrap().clear();
        held.release(all);
        held.until_begun(all + 1).await;
        move_all(&coordinator).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3].into());
    }

    /// Whoever signs in while the sets for a new graph are computed is told their counts in it.
    #[actix::test]
    async fn who_signs_in_during_a_refresh_is_told_the_counts() {
        let (coordinator, _, held) = coordinator_held_over();
        let session = FilterSession::connect(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(200)).await;

        let all = held.hold_next(1);
        let change = UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        };
        coordinator.do_send(change);
        held.until_begun(all).await;
        session.seen.lock().unwrap().clear();
        let signed_in = coordinator.send(sign_in(session.id, "somebody")).await;
        signed_in.unwrap().unwrap();
        actix::clock::sleep(Duration::from_millis(200)).await;
        held.release(all);
        actix::clock::sleep(Duration::from_millis(200)).await;
        let seen = session.seen.lock().unwrap();
        let counts = seen.iter().filter(|f| f.contains("filter_update_success"));
        assert_eq!(counts.count(), 1, "{seen:?}");
    }

    /// The sets are computed again for one client that had none; the other knows its counts.
    #[actix::test]
    async fn a_retry_for_one_client_does_not_tell_another_its_counts_again() {
        let (coordinator, graph) = coordinator_over(pages(0..=3, &[]), Duration::ZERO);
        let session = FilterSession::connect(&coordinator).await;
        coordinator.do_send(UpdateNodeTypeArrays {
            arrays: graph_of(0..=3, &[]),
        });
        counts_arrived(&session.seen).await;
        session.seen.lock().unwrap().clear();

        *graph.lock().unwrap() = Err("not now".into());
        let (_, frames) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        *graph.lock().unwrap() = Ok(pages(0..=3, &[]));
        actix::clock::sleep(SCOPE_RETRY + Duration::from_millis(400)).await;
        move_all(&coordinator).await;
        assert_eq!(all_ids(&frames), [0, 1, 2, 3].into());
        let seen = session.seen.lock().unwrap();
        assert!(
            !seen.iter().any(|f| f.contains("filter_update")),
            "{seen:?}"
        );
    }

    /// Who was told that a filter change failed is told the counts once there are any.
    #[actix::test]
    async fn after_a_failed_filter_change_the_counts_follow() {
        let (coordinator, graph) = coordinator_over(pages(0..=3, &[]), Duration::ZERO);
        let session = FilterSession::connect(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        *graph.lock().unwrap() = Err("not now".into());
        let answer = coordinator.send(filter_update(session.id)).await;
        answer.unwrap().unwrap();
        actix::clock::sleep(Duration::from_millis(100)).await;
        *graph.lock().unwrap() = Ok(pages(0..=3, &[]));
        session.seen.lock().unwrap().clear();
        counts_arrived(&session.seen).await;
        let seen = session.seen.lock().unwrap();
        let counts = seen.iter().filter(|f| f.contains("filter_update_success"));
        assert_eq!(counts.count(), 1, "{seen:?}");
    }

    /// A client that has failed often waits long for its next retry, whatever succeeds for others,
    /// and one that fails for the first time does not wait for that retry.
    #[actix::test]
    async fn each_client_has_its_own_pause() {
        let graph = Arc::new(std::sync::Mutex::new(Err("not now".to_string())));
        let stub = GraphStub {
            graph: graph.clone(),
            delay: Duration::ZERO,
        };
        let mut actor = ClientCoordinatorActor::new();
        actor.set_graph_source(stub.start().recipient());
        let manager = actor.client_manager.clone();
        let failures = |id: usize| {
            let manager = manager.read().unwrap();
            manager.get_client(id).unwrap().scope_failures
        };
        let (recipients, _) = capture_client();
        let old = manager.write().unwrap().register_client(recipients);
        let often = |n: u32| {
            let mut manager = manager.write().unwrap();
            manager.get_client_mut(old).unwrap().scope_failures = n;
        };
        often(9);
        let coordinator = actor.start();
        let signed_in = coordinator.send(sign_in(old, "somebody")).await;
        signed_in.unwrap().unwrap();
        actix::clock::sleep(SCOPE_RETRY + Duration::from_millis(400)).await;
        assert_eq!(failures(old), 10, "it was not tried again yet");

        *graph.lock().unwrap() = Ok(pages(0..=3, &[]));
        register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        assert_eq!(failures(old), 10, "somebody else has a set, not this one");

        *graph.lock().unwrap() = Err("not now".into());
        let (new, _) = register(&coordinator).await;
        actix::clock::sleep(Duration::from_millis(100)).await;
        assert_eq!(failures(new), 1);
        *graph.lock().unwrap() = Ok(pages(0..=3, &[]));
        actix::clock::sleep(SCOPE_RETRY + Duration::from_millis(400)).await;
        // Both have their set.
        assert_eq!((failures(old), failures(new)), (0, 0));
    }

    /// Answers every request but the first.
    struct SilentAtFirst(bool);
    impl Actor for SilentAtFirst {
        type Context = Context<Self>;
    }
    impl Handler<GetGraphData> for SilentAtFirst {
        type Result = ResponseFuture<Result<Arc<GraphData>, String>>;
        fn handle(&mut self, _: GetGraphData, _: &mut Self::Context) -> Self::Result {
            if !std::mem::replace(&mut self.0, true) {
                return Box::pin(std::future::pending());
            }
            Box::pin(std::future::ready(Ok(pages(0..=3, &[]))))
        }
    }

    #[actix::test]
    async fn a_graph_read_that_is_never_answered_is_given_up() {
        let mut actor = ClientCoordinatorActor::new();
        actor.set_graph_source(SilentAtFirst(false).start().recipient());
        let manager = actor.client_manager.clone();
        let coordinator = actor.start();
        let (id, _) = register(&coordinator).await;
        let set = || {
            let manager = manager.read().unwrap();
            manager
                .get_client(id)
                .unwrap()
                .filter
                .filtered_node_ids
                .clone()
        };
        actix::clock::sleep(Duration::from_millis(200)).await;
        assert_eq!(set(), None);
        actix::clock::sleep(GRAPH_READ_LIMIT + SCOPE_RETRY + Duration::from_millis(500)).await;
        assert_eq!(set(), Some([0, 1, 2, 3].into()));
    }

    #[test]
    fn the_pause_before_a_retry_grows_to_a_limit() {
        let pauses = [0, 1, 2, 3, 4, 5, u32::MAX].map(|n| scope_retry_pause(n).as_secs());
        assert_eq!(pauses, [1, 2, 4, 8, 16, 16, 16]);
    }

    /// Not a check, a measurement: `cargo test coordinator_held -- --ignored --nocapture`. How long
    /// the coordinator answers nobody at a graph change and at a connect, with 10 clients.
    #[actix::test]
    #[ignore = "measurement"]
    async fn coordinator_held_with_10000_nodes_and_1000_private_names() {
        use visionclaw_domain::utils::withheld_names::{
            forget_withheld_names, set_withheld_names, WithheldNames, WithheldPage,
        };
        let notes: Vec<WithheldPage> = (0..1_000)
            .map(|i| WithheldPage {
                path: format!("working/Private note {i}.md"),
                aliases: vec![format!("Alias of note {i}")],
                ..WithheldPage::default()
            })
            .collect();
        let names = Arc::new(WithheldNames::complete(&notes));
        set_withheld_names(names.clone(), names);
        let mut graph = (*pages(0..10_000, &[])).clone();
        for (i, node) in graph.nodes.iter_mut().enumerate() {
            let text = format!(
                "A page about its subject, see [[n{}]] and [[Private note {}]]. {}",
                i * 7 % 10_000,
                i % 5_000,
                "It says some more in plain words. ".repeat(8)
            );
            node.metadata.insert("definition".into(), text);
        }
        for i in 0..180_000u32 {
            graph.edges.push(visionclaw_domain::models::edge::Edge::new(
                i % 10_000,
                i * 7 % 10_000,
                1.0,
            ));
        }
        let mut actor = ClientCoordinatorActor::new();
        let clients = actor.client_manager.clone();
        let source = GraphStub {
            graph: Arc::new(std::sync::Mutex::new(Ok(Arc::new(graph)))),
            delay: Duration::ZERO,
        };
        actor.set_graph_source(source.start().recipient());
        let coordinator = actor.start();
        // How long until every client has a node set again; until then it is sent nothing.
        let all_have_sets = async || {
            let start = Instant::now();
            let missing = || {
                let clients = clients.read().unwrap();
                let mut all = clients.clients.values();
                all.any(|c| c.filter.filtered_node_ids.is_none())
            };
            while missing() {
                actix::clock::sleep(Duration::from_millis(1)).await;
            }
            start.elapsed()
        };
        // The longest round of asking for something that takes no work, with a pause of 1 ms: all
        // actors here share this thread, so work of the coordinator can also fall into the pause.
        let longest = async |coordinator: &Addr<ClientCoordinatorActor>| {
            let (start, mut longest) = (Instant::now(), Duration::ZERO);
            while start.elapsed() < Duration::from_secs(3) {
                let asked = Instant::now();
                let _ = coordinator.send(GetClientCoordinatorStats).await.unwrap();
                actix::clock::sleep(Duration::from_millis(1)).await;
                longest = longest.max(asked.elapsed());
            }
            longest
        };
        let mut sessions = Vec::new();
        for i in 0..10 {
            let session = FilterSession::connect(&coordinator).await;
            coordinator
                .send(AuthenticateClient {
                    client_id: session.id,
                    pubkey: format!("key {i}"),
                    is_power_user: false,
                    read_access: SessionReadAccess::General,
                    ephemeral: false,
                })
                .await
                .unwrap()
                .unwrap();
            sessions.push(session);
        }
        println!("idle: {:?}", {
            longest(&coordinator).await;
            longest(&coordinator).await
        });
        for _ in 0..3 {
            coordinator.do_send(UpdateNodeTypeArrays {
                arrays: graph_of(0..=9_999, &[]),
            });
            println!("graph change: {:?}", longest(&coordinator).await);
            let change = UpdateNodeTypeArrays {
                arrays: graph_of(0..=9_999, &[]),
            };
            coordinator.send(change).await.unwrap();
            println!("until all have their set: {:?}", all_have_sets().await);
            sessions.push(FilterSession::connect(&coordinator).await);
            println!("connect: {:?}", longest(&coordinator).await);
        }
        forget_withheld_names();
    }

    /// Not a check, a measurement: `cargo test revision_time -- --ignored --nocapture`.
    #[test]
    #[ignore = "measurement"]
    fn revision_time_for_9500_nodes_and_145000_edges() {
        let mut graph = (*pages(1..=9_500, &[])).clone();
        for i in 0..145_000u32 {
            graph.edges.push(visionclaw_domain::models::edge::Edge::new(
                1 + i % 9_500,
                1 + i * 7 % 9_500,
                1.0,
            ));
        }
        let graph = Arc::new(graph);
        let mut filter = ClientFilter::default();
        let view = recompute_scope(&mut filter, &graph, None, true);
        for _ in 0..3 {
            let t = Instant::now();
            let revision = topology_revision("e", &filter, &view);
            let hashed = t.elapsed();
            let reply = graph_in_scope(&filter, &view);
            println!(
                "revision {hashed:?} ({} bytes), building the reply {:?}, {} edges",
                revision.len(),
                t.elapsed() - hashed,
                reply.1.len()
            );
        }
    }

    /// Revocation: a node that turns private stops being sent to a session that may not see it AND
    /// is forgotten, so the server no longer believes that session holds it; if it later becomes
    /// public again it is delivered afresh.
    #[actix::test]
    async fn a_node_that_turns_private_is_forgotten_for_that_session_and_resent_when_public_again()
    {
        use visionclaw_domain::utils::visibility_filter::NodeVisibility;
        let mut m = ClientManager::new();
        let (r, frames) = capture_client();
        let id = m.register_client(r);
        admit(&mut m, id);
        let cache = cache_of(6);
        let (set, mut seq) = (stream(100, 0.25, 5000), 0u64);

        pump_all_now(&mut m, &cache, &loaded(), &set, &mut seq);
        actix::clock::sleep(Duration::from_millis(10)).await;
        let f = frames.lock().unwrap().last().unwrap().clone();
        assert_eq!(frame_ids(&f), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(m.acknowledge(id, frame_seq(&f)), Some(6));
        assert_eq!(m.get_client(id).unwrap().stream.acknowledged_nodes(), 6);

        // node 4 turns private
        let private = crate::actors::messages::NodeTypeArrays {
            loaded: true,
            private_nodes: vec![NodeVisibility::private_unowned(4)],
            ..Default::default()
        };
        let sent = pump_all_now(&mut m, &cache, &private, &set, &mut seq);
        assert_eq!(sent.sent, 0, "nothing new for this session");
        assert_eq!(
            m.get_client(id).unwrap().stream.acknowledged_nodes(),
            5,
            "node 4 is forgotten: the server no longer believes this session holds it"
        );

        // and public again: delivered afresh
        assert_eq!(
            pump_all_now(&mut m, &cache, &loaded(), &set, &mut seq).sent,
            1
        );
        actix::clock::sleep(Duration::from_millis(10)).await;
        let n = frames.lock().unwrap().len();
        assert_eq!(ids_of(&frames, n - 1), vec![4]);
    }

    /// The whole protocol on the manager: a client with a small chunk size is brought up to date in
    /// chunks, each sent only after the previous one is acknowledged, every node exactly once;
    /// then the stream is quiet until something moves.
    #[actix::test]
    async fn chunks_follow_acknowledgements_and_the_stream_goes_quiet_when_the_client_is_current() {
        let mut m = ClientManager::new();
        let (r, frames) = capture_client();
        let id = m.register_client(r);
        admit(&mut m, id);
        let mut cache = cache_of(8);
        let (nta, set, mut seq) = (loaded(), stream(3, 0.25, 5000), 0u64);

        let mut delivered = Vec::new();
        for round in 0..3 {
            pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
            // Nothing more is sent while the chunk is unacknowledged.
            let again = pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
            assert_eq!(
                again.sent, 0,
                "round {round}: one chunk in flight at a time"
            );
            actix::clock::sleep(Duration::from_millis(10)).await;
            let f = frames.lock().unwrap().last().unwrap().clone();
            assert!(frame_ids(&f).len() <= 3);
            delivered.extend(frame_ids(&f));
            assert!(m.acknowledge(id, frame_seq(&f)).is_some());
        }
        delivered.sort_unstable();
        assert_eq!(
            delivered,
            (1..=8).collect::<Vec<_>>(),
            "all eight, once each, in chunks of at most three"
        );

        let quiet = pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
        assert_eq!(quiet.sent, 0, "current client: nothing to send");

        cache.insert(
            5,
            BinaryNodeDataClient {
                x: 5.0 + 3.0,
                ..node(5)
            },
        );
        assert_eq!(
            pump_all_now(&mut m, &cache, &nta, &set, &mut seq).sent,
            1,
            "a real move is sent"
        );
        actix::clock::sleep(Duration::from_millis(10)).await;
        let n = frames.lock().unwrap().len();
        assert_eq!(ids_of(&frames, n - 1), vec![5], "only the node that moved");
    }

    /// A client that never acknowledges (or a lost frame) is not abandoned: after the stored timeout
    /// its chunk is rebuilt and sent again with a new sequence number.
    #[actix::test]
    async fn an_unacknowledged_chunk_is_rebuilt_and_resent_after_the_timeout() {
        let mut m = ClientManager::new();
        let (r, frames) = capture_client();
        let id = m.register_client(r);
        admit(&mut m, id);
        let cache = cache_of(4);
        let (nta, set, mut seq) = (loaded(), stream(100, 0.25, 500), 0u64);
        let t0 = Instant::now();

        let classes = NodeClassFlags::default();
        let cx = |now| PumpContext {
            cache: &cache,
            nta: &nta,
            classes: &classes,
            settings: &set,
            analytics: None,
            now,
        };
        assert_eq!(m.pump_all(&cx(t0), &mut seq).sent, 1);
        assert_eq!(
            m.pump_all(&cx(t0 + Duration::from_millis(100)), &mut seq)
                .sent,
            0,
            "still waiting"
        );
        assert_eq!(
            m.pump_all(&cx(t0 + Duration::from_millis(501)), &mut seq)
                .sent,
            1,
            "timed out: resent"
        );
        actix::clock::sleep(Duration::from_millis(10)).await;
        let f = frames.lock().unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(frame_ids(&f[1]), frame_ids(&f[0]), "the same nodes");
        assert!(
            frame_seq(&f[1]) > frame_seq(&f[0]),
            "a fresh, larger sequence number"
        );
        drop(f);
        assert_eq!(
            m.acknowledge(id, 1),
            Some(4),
            "the late ack for the replaced chunk is honoured"
        );
        assert_eq!(
            m.acknowledge(id, 2),
            Some(4),
            "and the newer chunk is still acknowledgeable"
        );
    }

    /// One client's acknowledgement never settles another client's chunk.
    #[actix::test]
    async fn acknowledgements_are_per_client() {
        let mut m = ClientManager::new();
        let ((r1, f1), (r2, f2)) = (capture_client(), capture_client());
        let (a, b) = (m.register_client(r1), m.register_client(r2));
        for id in [a, b] {
            admit(&mut m, id);
        }
        let cache = cache_of(3);
        let (nta, set, mut seq) = (loaded(), stream(100, 0.25, 5000), 0u64);
        pump_all_now(&mut m, &cache, &nta, &set, &mut seq);
        actix::clock::sleep(Duration::from_millis(10)).await;
        let (sa, sb) = (
            frame_seq(&f1.lock().unwrap()[0]),
            frame_seq(&f2.lock().unwrap()[0]),
        );
        assert_ne!(sa, sb, "each chunk has its own sequence");
        assert!(
            m.acknowledge(a, sb).is_none(),
            "client a cannot acknowledge client b's chunk"
        );
        assert_eq!(m.acknowledge(a, sa), Some(3));
        assert_eq!(m.acknowledge(b, sb), Some(3));
    }
}
