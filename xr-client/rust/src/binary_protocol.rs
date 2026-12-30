//! gdext class decoding the live `/wss` graph position stream.
//!
//! The wire format is Protocol V3 (server `src/utils/binary_protocol.rs`,
//! ADR-031 Analytics Extension): a single version byte `0x03` followed by N
//! fixed 52-byte node records. Decoding is fallible (never `.unwrap()`) so a
//! malformed frame can never panic the Quest render loop.
//!
//! Record layout (little-endian):
//!   id@0 u32 (flag bits 26-31), pos@4 f32x3, vel@16 f32x3, sssp_dist@28 f32,
//!   sssp_parent@32 i32, cluster_id@36 u32, anomaly@40 f32, community@44 u32,
//!   centrality@48 f32.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use thiserror::Error;
#[cfg(not(test))]
use tracing::{debug, error, warn};

#[cfg(not(test))]
use godot::prelude::*;

/// Protocol version byte that prefixes every V3 graph position frame.
pub const PROTOCOL_V3: u8 = 0x03;

/// Protocol V5 wraps a V3 body with an 8-byte broadcast sequence number:
/// `[0x05][u64 broadcast_seq][V3 node records]`.
pub const PROTOCOL_V5: u8 = 0x05;
const V5_SEQ_BYTES: usize = 8;
/// Bytes per node record in a V3 frame.
pub const NODE_RECORD_BYTES: usize = 52;
const HEADER_BYTES: usize = 1;

/// Hard-reject bound (metres): a position component beyond this is treated as a
/// corrupt/hostile frame and the record is dropped. Server physics bounds are
/// ±400 m, so 10 km leaves ample slack for legitimate overshoot.
const WORLD_LIMIT_M: f32 = 10_000.0;

/// Node ID occupies bits 0-25; bits 26-31 carry the node-type flags.
pub const NODE_ID_MASK: u32 = 0x03FF_FFFF;
const AGENT_NODE_FLAG: u32 = 0x8000_0000;
const KNOWLEDGE_NODE_FLAG: u32 = 0x4000_0000;
const ONTOLOGY_TYPE_MASK: u32 = 0x1C00_0000;
const ONTOLOGY_CLASS_FLAG: u32 = 0x0400_0000;
const ONTOLOGY_INDIVIDUAL_FLAG: u32 = 0x0800_0000;
const ONTOLOGY_PROPERTY_FLAG: u32 = 0x1000_0000;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("frame too short: need {need} bytes, got {got}")]
    TooShort { need: usize, got: usize },
    #[error("unexpected protocol version 0x{version:02x}, expected 0x{expected:02x}")]
    BadVersion { version: u8, expected: u8 },
    #[error("payload length {len} not aligned to {NODE_RECORD_BYTES}-byte node record")]
    Misaligned { len: usize },
}

/// Node-type encoded in the high flag bits of the wire id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Agent,
    Knowledge,
    OntologyClass,
    OntologyIndividual,
    OntologyProperty,
    Plain,
}

impl NodeKind {
    fn from_wire_id(raw: u32) -> Self {
        if raw & AGENT_NODE_FLAG != 0 {
            Self::Agent
        } else if raw & KNOWLEDGE_NODE_FLAG != 0 {
            Self::Knowledge
        } else {
            match raw & ONTOLOGY_TYPE_MASK {
                ONTOLOGY_CLASS_FLAG => Self::OntologyClass,
                ONTOLOGY_INDIVIDUAL_FLAG => Self::OntologyIndividual,
                ONTOLOGY_PROPERTY_FLAG => Self::OntologyProperty,
                _ => Self::Plain,
            }
        }
    }
}

/// Node class code for the type show/hide filter (Wave 2, Feature 3), collapsing
/// the five wire kinds into the three UI-toggleable classes plus "other":
/// `0` knowledge, `1` ontology (class/individual/property), `2` agent, `3` plain.
/// Mirrors [`crate::render_store`] `KIND_*` constants.
pub fn node_class_code(kind: NodeKind) -> u8 {
    match kind {
        NodeKind::Knowledge => 0,
        NodeKind::OntologyClass | NodeKind::OntologyIndividual | NodeKind::OntologyProperty => 1,
        NodeKind::Agent => 2,
        NodeKind::Plain => 3,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeUpdate {
    pub node_id: u32,
    pub kind: NodeKind,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// ADR-031 analytics tail (record bytes 28..52). The server computes these
    /// on the GPU; the XR renderer uses community for colour, centrality for
    /// size/importance and anomaly for highlighting — same visual language as
    /// the desktop client.
    pub sssp_distance: f32,
    pub sssp_parent: i32,
    pub cluster_id: u32,
    pub anomaly: f32,
    pub community_id: u32,
    pub centrality: f32,
}

/// One edge from the `initialGraphLoad` topology message. `edge_type` is the
/// predicate (`edge.edge_type` on the wire, snake_case); `None`/absent = untyped.
/// Carried client-side (Phase D) so the visual query builder can derive triples
/// with the real predicate instead of a wildcard. Not `Copy` (owns a String).
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeSpec {
    pub source: u32,
    pub target: u32,
    pub weight: f32,
    pub edge_type: Option<String>,
    /// Epistemic status (Wave 3 asserted/inferred channel): `true` when this edge
    /// is a reasoner ENTAILMENT rather than an asserted triple. Parsed from the
    /// `inferred` field on the `initialGraphLoad` edge (absent ⇒ `false`, asserted).
    /// Drives the amber-dashed style code so the wire can light the channel up the
    /// moment the backend materialises inferred edges (see the module note).
    pub inferred: bool,
}

/// Parse a `/wss` text frame; returns the edge topology when the frame is an
/// `initialGraphLoad` message, `None` for every other text frame. Wire shape
/// (server `visionclaw-protocol::socket_flow_messages`, snake_case fields):
/// `{"type":"initialGraphLoad","nodes":[...],"edges":[{"id":"..","source_id":u32,
/// "target_id":u32,"weight":f32?,..}],"timestamp":u64}`.
pub fn parse_initial_graph_load(text: &str) -> Option<Vec<EdgeSpec>> {
    parse_initial_graph(text).map(|(edges, _)| edges)
}

/// One node's proximity-label metadata from `initialGraphLoad` (source of truth:
/// `visionclaw-protocol::socket_flow_messages::InitialNodeData`). Only the fields
/// the in-headset label overlay needs — id, display label, node type, and one
/// useful metadata value for the detail line — are kept; the full metadata map is
/// deliberately dropped to bound client memory at 13k nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeMetaWire {
    pub id: u32,
    pub metadata_id: String,
    pub label: String,
    pub node_type: String,
    pub detail: String,
    /// `metadata.file_size` in bytes (page / ontology_node carry it; 0 otherwise).
    /// Feeds the desktop-parity metadata size formula's log-volume term.
    pub file_size: u64,
    /// Corpus domain for the WP1 palette: `metadata.domain ?? metadata.source_domain`
    /// (the desktop `GemNodes` lookup order). Empty when neither is present.
    pub domain: String,
    /// Authored quality for the WP2 node filter:
    /// `quality_score ?? quality ?? qualityScore` (desktop `useGraphFiltering`).
    /// `None` when absent or non-numeric — the filter then uses the degree fallback.
    pub quality: Option<f32>,
    /// Authored authority: `authority ?? authorityScore ?? authority_score`. The
    /// last key is the server filter's (`client_filter.rs`); the desktop omits it.
    pub authority: Option<f32>,
    /// Population origin for the `linked_page` gate: `metadata.type || node_type`
    /// (server `Node::population_type`, desktop filter).
    pub population_type: String,
    /// Ontology IRIs this node carries (`metadata.class_iri`, `metadata.page_iri`,
    /// top-level `owl_class_iri`; `link_index::extract_iris`). VisionClaw nodes only.
    pub iris: Vec<String>,
    /// `metadata.ontology_refs` (`<iri>#L<n> …`, ADR-2164 D2). Codescape nodes only.
    pub ontology_refs: String,
    /// `metadata.source_file`: the path a code link's provenance names.
    pub source_file: String,
    /// Codescape snapshot repository label.
    pub source_repo: String,
    /// Monotonic snapshot revision, not a Git commit SHA.
    pub source_revision: Option<u64>,
}

/// `iri → [wire ids]` over a topology's node metadata (one IRI may sit on several nodes).
/// Ids are sorted and unique. Feeds the code-link join (ADR-2164 D4).
pub fn iri_table_from_metas(metas: &[NodeMetaWire]) -> std::collections::HashMap<String, Vec<u32>> {
    let mut t: std::collections::HashMap<String, Vec<u32>> = std::collections::HashMap::new();
    for m in metas {
        for iri in &m.iris {
            t.entry(iri.clone()).or_default().push(m.id);
        }
    }
    for ids in t.values_mut() {
        ids.sort_unstable();
        ids.dedup();
    }
    t
}

/// The annotated code nodes of a topology (those whose `ontology_refs` parse to at least one
/// well-formed ref), as `link_index::CodeRef`s. `is_file` is `node_type == "file"`.
pub fn code_refs_from_metas(metas: &[NodeMetaWire]) -> Vec<crate::link_index::CodeRef> {
    metas
        .iter()
        .filter(|m| !m.ontology_refs.is_empty())
        .filter_map(|m| {
            let refs = crate::link_index::parse_ontology_refs(&m.ontology_refs);
            (!refs.is_empty()).then(|| crate::link_index::CodeRef {
                key: m.metadata_id.clone(),
                id: m.id,
                path: m.source_file.clone(),
                repo: m.source_repo.clone(),
                revision: m.source_revision,
                is_file: m.node_type == "file",
                refs,
            })
        })
        .collect()
}

/// First numeric value among `keys` in a node's metadata map. Values arrive as
/// numbers or numeric strings; empty or non-numeric strings count as absent.
fn meta_score(meta: Option<&serde_json::Value>, keys: &[&str]) -> Option<f32> {
    let m = meta?;
    keys.iter().find_map(|k| {
        let v = m.get(*k)?;
        let f = match v {
            serde_json::Value::Number(n) => n.as_f64(),
            serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }?;
        f.is_finite().then_some(f as f32)
    })
}

fn meta_str<'a>(meta: Option<&'a serde_json::Value>, key: &str) -> Option<&'a str> {
    meta?.get(key)?.as_str().filter(|s| !s.is_empty())
}

/// Parse a `metadata.file_size` JSON value defensively: it may arrive as a byte
/// count number OR a numeric string (the backend emits a string for page /
/// ontology_node). Anything non-numeric, negative or fractional-only → 0.
fn parse_file_size(v: &serde_json::Value) -> u64 {
    if let Some(n) = v.as_u64() {
        return n;
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f > 0.0 {
            return f as u64;
        }
    }
    if let Some(s) = v.as_str() {
        return s.trim().parse::<u64>().unwrap_or(0);
    }
    0
}

/// Parse an `initialGraphLoad` frame into `(edges, node metadata)` in a single
/// JSON pass (the frame is ~28 MB at full density, so parsing once matters).
/// Returns `None` for any non-`initialGraphLoad` text frame. Edge shape:
/// `edges:[{source_id:u32,target_id:u32,weight:f32?}]`; node shape:
/// `nodes:[{id:u32,label,node_type?,metadata:{source_domain|type|source_file,…}}]`.
pub fn parse_initial_graph(text: &str) -> Option<(Vec<EdgeSpec>, Vec<NodeMetaWire>)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("type").and_then(|t| t.as_str()) != Some("initialGraphLoad") {
        return None;
    }
    let mut edges = Vec::new();
    if let Some(arr) = v.get("edges").and_then(|e| e.as_array()) {
        edges.reserve(arr.len());
        for e in arr {
            let (Some(source), Some(target)) = (
                e.get("source_id").and_then(|s| s.as_u64()),
                e.get("target_id").and_then(|t| t.as_u64()),
            ) else {
                continue;
            };
            if source > u32::MAX as u64 || target > u32::MAX as u64 {
                continue;
            }
            let weight = e.get("weight").and_then(|w| w.as_f64()).unwrap_or(1.0) as f32;
            let edge_type = e
                .get("edge_type")
                .and_then(|t| t.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            // Wave 3 asserted/inferred channel: forward-compatible: absent ⇒ false
            // (asserted). The backend does not emit this yet (inference is
            // class-level today — see module note), so every current edge parses
            // as asserted; the client already renders the channel the instant it
            // starts arriving.
            let inferred = e.get("inferred").and_then(|b| b.as_bool()).unwrap_or(false);
            edges.push(EdgeSpec {
                source: source as u32 & NODE_ID_MASK,
                target: target as u32 & NODE_ID_MASK,
                weight,
                edge_type,
                inferred,
            });
        }
    }
    let mut metas = Vec::new();
    if let Some(nodes) = v.get("nodes").and_then(|n| n.as_array()) {
        metas.reserve(nodes.len());
        for node in nodes {
            let Some(id) = node
                .get("id")
                .or_else(|| node.get("node_id"))
                .and_then(json_u32)
            else {
                continue;
            };
            let metadata_id = node
                .get("metadata_id")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .to_string();
            let label = node
                .get("label")
                .and_then(|l| l.as_str())
                .unwrap_or("")
                .to_string();
            let node_type = node
                .get("node_type")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string();
            // One useful metadata value for the detail line; the rest is dropped.
            let detail = node
                .get("metadata")
                .and_then(|m| {
                    m.get("source_domain")
                        .or_else(|| m.get("type"))
                        .or_else(|| m.get("source_file"))
                })
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string();
            // Byte count for the metadata size formula (string or number on the wire).
            let file_size = node
                .get("metadata")
                .and_then(|m| m.get("file_size"))
                .map(parse_file_size)
                .unwrap_or(0);
            let meta = node.get("metadata");
            let domain = meta_str(meta, "domain")
                .or_else(|| meta_str(meta, "source_domain"))
                .unwrap_or("")
                .to_string();
            let quality = meta_score(meta, &["quality_score", "quality", "qualityScore"]);
            let authority = meta_score(meta, &["authority", "authorityScore", "authority_score"]);
            let population_type = meta_str(meta, "type")
                .unwrap_or(node_type.as_str())
                .to_string();
            let iris = crate::link_index::extract_iris(node);
            let ontology_refs = meta_str(meta, "ontology_refs").unwrap_or("").to_string();
            let source_file = meta_str(meta, "source_file").unwrap_or("").to_string();
            if metadata_id.is_empty()
                && label.is_empty()
                && node_type.is_empty()
                && detail.is_empty()
                && file_size == 0
                && domain.is_empty()
                && quality.is_none()
                && authority.is_none()
                && iris.is_empty()
                && ontology_refs.is_empty()
            {
                continue;
            }
            metas.push(NodeMetaWire {
                id: id & NODE_ID_MASK,
                metadata_id,
                label,
                node_type,
                detail,
                file_size,
                domain,
                quality,
                authority,
                population_type,
                iris,
                ontology_refs,
                source_file,
                source_repo: meta_str(meta, "repo").unwrap_or("").to_string(),
                source_revision: meta
                    .and_then(|m| m.get("revision"))
                    .and_then(serde_json::Value::as_u64),
            });
        }
    }
    Some((edges, metas))
}

/// Extract `(node_id, did_nostr)` pairs for agent nodes from an
/// `initialGraphLoad` text frame — the additive DID-carrying channel for the
/// selection arbiter (COM-14 / M4, ADR-130 Decision 4/6).
///
/// The fixed 52-byte binary position record (0x03) has no room for a 32-byte
/// pubkey, so agent identity rides the `initialGraphLoad` node metadata instead.
/// This reads an optional `did_nostr` / `didNostr` string per node (keyed by the
/// node's `id` / `node_id`, masked with [`NODE_ID_MASK`] to drop the type-flag
/// bits) and returns only the nodes that carry one.
///
/// **Named server-side integration point:** the VisionClaw graph server must
/// include `did_nostr` on each agent node in the `initialGraphLoad` payload
/// (source: the agent record's `did_nostr` field landed by COM-14 P0 in
/// `src/services/bots_client.rs` / `agent_visualization_protocol.rs`). Until the
/// server emits it, this returns an empty map and selections carry `None` — an
/// honest absence, not a fabricated identity. GDScript feeds the result into
/// `SelectionArbiterNode::register_identity`.
pub fn parse_agent_identities(text: &str) -> Vec<(u32, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    if v.get("type").and_then(|t| t.as_str()) != Some("initialGraphLoad") {
        return Vec::new();
    }
    let Some(nodes) = v.get("nodes").and_then(|n| n.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for node in nodes {
        let did = node
            .get("did_nostr")
            .or_else(|| node.get("didNostr"))
            .and_then(|d| d.as_str());
        let Some(did) = did else { continue };
        if did.is_empty() {
            continue;
        }
        let raw_id = node
            .get("id")
            .or_else(|| node.get("node_id"))
            .and_then(json_u32);
        let Some(raw_id) = raw_id else { continue };
        out.push((raw_id & NODE_ID_MASK, did.to_owned()));
    }
    out
}

/// Build the text envelope that pins `node_id` at `position` for everyone, or without a
/// position hands it back to physics. Pure (no Godot deps) so the wire shape is unit-tested.
/// Server contract: `{"type":"nodePin","data":{"nodeId":<id>,"position":{x,y,z}}}` and
/// `{"type":"nodeUnpin","data":{"nodeId":<id>}}`, answered by `nodePinAck` / `nodeUnpinAck`,
/// or `layoutWriteRefused`. A drag leaves nothing pinned (ADR-2169). `page` as in
/// [`layout_data`].
pub fn build_node_pin_msg(node_id: u32, page: &str, position: Option<[f32; 3]>) -> String {
    let kind = if position.is_some() {
        "nodePin"
    } else {
        "nodeUnpin"
    };
    serde_json::json!({ "type": kind, "data": layout_data(node_id, page, position) }).to_string()
}

/// The `data` of a message that moves, pins or releases a node. A number can go to another page
/// when the server loads the graph again, so the message names the page too, and the page
/// decides (ADR-2169 item 13). A node without a page name (`""`) goes by its number.
fn layout_data(node_id: u32, page: &str, position: Option<[f32; 3]>) -> serde_json::Value {
    let mut data = serde_json::json!({ "nodeId": node_id });
    if !page.is_empty() {
        data["metadataId"] = page.into();
    }
    if let Some([x, y, z]) = position {
        data["position"] = serde_json::json!({ "x": x, "y": y, "z": z });
    }
    data
}

/// The pages of the nodes this client holds, as they were called when each was taken. A new
/// graph can give the number to another page before the hand has opened.
#[derive(Debug, Default)]
pub struct HeldPages(std::collections::HashMap<u32, String>);

impl HeldPages {
    /// The page that a drag message about `node_id` names. `now` is the page that has the number
    /// at present, which only the start of a drag asks.
    pub fn page_for(&mut self, msg_type: &str, node_id: u32, now: String) -> String {
        match msg_type {
            DRAG_START_TYPE => {
                self.0.insert(node_id, now.clone());
                now
            }
            DRAG_END_TYPE => self.0.remove(&node_id).unwrap_or(now),
            _ => self.0.get(&node_id).cloned().unwrap_or(now),
        }
    }

    /// Another connection holds nothing.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Server drag/pin routing literals. The server (`src/handlers/socket_flow_handler/
/// message_routing.rs:80-87`) routes these message types by EXACT camelCase match;
/// a snake_case `"node_drag_*"` type falls through unrouted and is silently dropped
/// (server-authoritative drag/pin never fires). Keep these byte-identical to the
/// server's `Some("nodeDragStart")` / `…Update` / `…End` arms.
pub const DRAG_START_TYPE: &str = "nodeDragStart";
pub const DRAG_UPDATE_TYPE: &str = "nodeDragUpdate";
pub const DRAG_END_TYPE: &str = "nodeDragEnd";

/// Build a drag message envelope. Pure (no Godot deps) so the wire shape is
/// unit-tested directly. `position` present → `data.position {x,y,z}`; `None` →
/// `data` carries none. `page` as in [`layout_data`]. Data field names are camelCase (`nodeId`,
/// `position`) exactly as `position_updates.rs::handle_node_drag_*` reads them.
pub fn build_drag_msg(
    msg_type: &str,
    node_id: u32,
    page: &str,
    position: Option<[f32; 3]>,
) -> String {
    let data = layout_data(node_id, page, position);
    serde_json::json!({ "type": msg_type, "data": data }).to_string()
}

/// What the headset sends as it takes, moves or lets go of `node_id`: the page is the one it was
/// taken with, whatever has the number in `store` by now.
pub fn drag_frame(
    store: &crate::render_store::RenderStore,
    held: &mut HeldPages,
    msg_type: &str,
    node_id: u32,
    position: Option<[f32; 3]>,
) -> String {
    let page = held.page_for(msg_type, node_id, store.meta_id_of(node_id));
    build_drag_msg(msg_type, node_id, &page, position)
}

/// What the headset sends to pin `node_id` where it is drawn now, or to unpin it.
pub fn node_pin_frame(
    store: &crate::render_store::RenderStore,
    node_id: u32,
    pinned: bool,
) -> String {
    let position = pinned.then(|| store.position_of(node_id));
    build_node_pin_msg(node_id, &store.meta_id_of(node_id), position)
}

/// Whether a node's class bit is set in `mask`; false for an unrecorded class.
fn class_in_mask(class: Option<u8>, mask: i64) -> bool {
    mask > 0 && class.is_some_and(|c| c < 63 && mask & (1i64 << c) != 0)
}

/// Ids within `radius` of `center` whose class is in `mask`, nearest first, at most
/// `max`. An id with no recorded class is never selected.
pub fn nodes_near_in_mask(
    store: &crate::render_store::RenderStore,
    center: [f32; 3],
    radius: f32,
    max: usize,
    mask: i64,
    class_of: impl Fn(u32) -> Option<u8>,
) -> Vec<u32> {
    store.nodes_near_where(center, radius, max, |id| class_in_mask(class_of(id), mask))
}

/// Ids from `ids` whose class code bit is set in `mask` (bit `1 << class_code`, XR phase-1
/// contract §1: knowledge `0b0001`, ontology `0b0010`, agent `0b0100`, plain/Codescape `0b1000`).
/// An id with no recorded class is skipped. Order follows `ids`. Pure, so the `cfg(test)` module
/// covers what `BinaryProtocolClient::node_ids_for_mask` exposes to Godot.
pub fn ids_for_class_mask(
    ids: &[u32],
    mask: i64,
    class_of: impl Fn(u32) -> Option<u8>,
) -> Vec<i32> {
    if mask <= 0 {
        return Vec::new();
    }
    ids.iter()
        .copied()
        .filter(|&id| class_in_mask(class_of(id), mask))
        .map(|id| id as i32)
        .collect()
}

/// Edge pairs (flattened `[s0, t0, s1, t1, …]`) whose two endpoints both have a class in
/// `mask`, heaviest first (stable on ties), at most `max` pairs. A volume draws only its own
/// edges; a cross-volume edge belongs to the link layer (ADR-2164), not to either volume.
/// Direct neighbours of `id` in a flat pair list: unique, wire order, at most `max`.
pub fn neighbours_in(flat: &[i32], id: i64, max: usize) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    if id < 0 || max == 0 {
        return out;
    }
    let id = id as i32;
    for p in flat.as_chunks::<2>().0 {
        let other = if p[0] == id {
            p[1]
        } else if p[1] == id {
            p[0]
        } else {
            continue;
        };
        if other != id && !out.contains(&other) {
            out.push(other);
            if out.len() >= max {
                break;
            }
        }
    }
    out
}

/// Number of edges `edges_for_class_mask` would return with no cap: both ends in
/// the volume's class mask. The dropped-edge readout (ADR-2188 D2) is this minus
/// what the volume drew, so a cap never clips silently.
pub fn edge_count_for_class_mask(
    flat: &[i32],
    mask: i64,
    class_of: impl Fn(u32) -> Option<u8>,
) -> usize {
    if mask <= 0 {
        return 0;
    }
    let inside = |id: i32| {
        id >= 0
            && class_of(id as u32)
                .map(|c| c < 63 && mask & (1i64 << c) != 0)
                .unwrap_or(false)
    };
    flat.as_chunks::<2>()
        .0
        .iter()
        .filter(|p| inside(p[0]) && inside(p[1]))
        .count()
}

pub fn edges_for_class_mask(
    flat: &[i32],
    weights: &[f32],
    mask: i64,
    max: usize,
    class_of: impl Fn(u32) -> Option<u8>,
) -> Vec<i32> {
    if mask <= 0 || max == 0 {
        return Vec::new();
    }
    let inside = |id: i32| {
        id >= 0
            && class_of(id as u32)
                .map(|c| c < 63 && mask & (1i64 << c) != 0)
                .unwrap_or(false)
    };
    let mut keep: Vec<(usize, f32)> = flat
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, p)| inside(p[0]) && inside(p[1]))
        .map(|(i, _)| {
            (
                i,
                weights
                    .get(i)
                    .copied()
                    .filter(|w| w.is_finite())
                    .unwrap_or(1.0),
            )
        })
        .collect();
    keep.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    keep.truncate(max);
    let mut out = Vec::with_capacity(keep.len() * 2);
    for (i, _) in keep {
        out.push(flat[2 * i]);
        out.push(flat[2 * i + 1]);
    }
    out
}

/// Full-extent (0th to 100th percentile) AABB `[minx, miny, minz, maxx, maxy, maxz]` over the
/// positions of `ids`, skipping every id in `exclude` (the grabbed nodes: up to one per hand, so
/// a set, ADR-2172), ids `position_of` does not know, and non-finite positions. `None` when
/// nothing qualifies. Nothing is trimmed: a volume's fit must contain every
/// node it draws (ADR-2158 E7).
pub fn full_aabb_of(
    ids: &[i32],
    exclude: &[i32],
    position_of: impl Fn(u32) -> Option<[f32; 3]>,
) -> Option<[f32; 6]> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for &raw in ids {
        if raw < 0 || exclude.contains(&raw) {
            continue;
        }
        let id = raw as u32;
        let Some(p) = position_of(id) else { continue };
        if !p.iter().all(|c| c.is_finite()) {
            continue;
        }
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
        any = true;
    }
    any.then_some([lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
}

/// Read a u32 from a JSON value that may be a number or a numeric string.
fn json_u32(v: &serde_json::Value) -> Option<u32> {
    if let Some(n) = v.as_u64() {
        return (n <= u32::MAX as u64).then_some(n as u32);
    }
    v.as_str().and_then(|s| s.parse::<u32>().ok())
}

pub fn decode_position_frame(bytes: &[u8]) -> Result<Vec<NodeUpdate>, DecodeError> {
    decode_position_frame_with_sequence(bytes).map(|(_, updates)| updates)
}

/// Decode a position frame and return its broadcast sequence alongside the
/// records. `None` for V3, which carries no ordering information at all.
///
/// ADR-2018: [`decode_position_frame`] deliberately discards the sequence, which
/// is why a V5 envelope alone never established consumer ordering. Callers that
/// need freshness feed this sequence to a [`FreshnessGate`] — decoding a frame
/// and *deciding whether to apply it* are separate steps, because a stale frame
/// is still perfectly well-formed.
pub fn decode_position_frame_with_sequence(
    bytes: &[u8],
) -> Result<(Option<u64>, Vec<NodeUpdate>), DecodeError> {
    if bytes.len() < HEADER_BYTES {
        return Err(DecodeError::TooShort {
            need: HEADER_BYTES,
            got: bytes.len(),
        });
    }
    let version = bytes[0];
    // V5 = [version][8-byte broadcast_seq][V3 node records]. The sequence is part
    // of the envelope header: a frame cut off inside it is TooShort, never a
    // zero-sequence frame.
    let (body_offset, sequence) = match version {
        PROTOCOL_V3 => (HEADER_BYTES, None),
        PROTOCOL_V5 => {
            let need = HEADER_BYTES + V5_SEQ_BYTES;
            if bytes.len() < need {
                return Err(DecodeError::TooShort {
                    need,
                    got: bytes.len(),
                });
            }
            let mut raw = [0u8; V5_SEQ_BYTES];
            raw.copy_from_slice(&bytes[HEADER_BYTES..need]);
            (need, Some(u64::from_le_bytes(raw)))
        }
        _ => {
            return Err(DecodeError::BadVersion {
                version,
                expected: PROTOCOL_V3,
            });
        }
    };
    let payload = &bytes[body_offset..];
    if !payload.len().is_multiple_of(NODE_RECORD_BYTES) {
        return Err(DecodeError::Misaligned { len: payload.len() });
    }
    let count = payload.len() / NODE_RECORD_BYTES;
    let mut out = Vec::with_capacity(count);
    for chunk in payload.as_chunks::<NODE_RECORD_BYTES>().0 {
        // Drop records the server should never emit (NaN/Inf, absurd magnitude):
        // a single poisoned position propagates through the fit AABB and edge
        // layout, so reject at the decode boundary rather than downstream.
        if let Some(rec) = sanitize_node_update(parse_node_record(chunk)) {
            out.push(rec);
        }
    }
    Ok((sequence, out))
}

/// Opcode of the position acknowledgement the server's streaming protocol expects (ADR-2141).
pub const OPCODE_BROADCAST_ACK: u8 = 0x34;

/// Encode the acknowledgement of one position chunk: `[0x34][u64 sequence][u32 nodes][u64 ms]`,
/// little-endian, no generic header. A test pins these bytes to the shared wire fixture the server
/// decodes. The server builds the client's next chunk when it receives this.
pub fn encode_broadcast_ack(sequence: u64, nodes_received: u32, timestamp_ms: u64) -> Vec<u8> {
    let mut v = Vec::with_capacity(21);
    v.push(OPCODE_BROADCAST_ACK);
    v.extend_from_slice(&sequence.to_le_bytes());
    v.extend_from_slice(&nodes_received.to_le_bytes());
    v.extend_from_slice(&timestamp_ms.to_le_bytes());
    v
}

/// The sequence this client must acknowledge for a verdict, if any. Only frames that were
/// APPLIED are acknowledged: a rejected (stale / duplicate) frame was not taken, so the server must
/// not mark its nodes as held; it rebuilds the chunk after its ack timeout instead. A V3 frame has
/// no sequence to name.
pub fn ack_sequence(verdict: Freshness) -> Option<u64> {
    match verdict {
        Freshness::Accept { sequence } | Freshness::AcceptResync { sequence, .. } => Some(sequence),
        Freshness::AcceptUnsequenced
        | Freshness::RejectDuplicate { .. }
        | Freshness::RejectStale { .. } => None,
    }
}

/// The gate's verdict on one frame. Every variant names *why*, so a caller can
/// report a stale-state incident rather than silently dropping a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// In order. Apply it; the watermark advanced to `sequence`.
    Accept { sequence: u64 },
    /// A V3 frame, which carries no sequence at all. Applied, but it makes no
    /// ordering claim and leaves the watermark untouched — accepting it is a
    /// statement about legacy compatibility, not about freshness.
    AcceptUnsequenced,
    /// The first sequenced frame after a reconnect, re-baselining the sequence space. The
    /// sequence may legitimately move backwards here (the producer restarted), which is
    /// precisely why a bare `seq > watermark` rule is not sufficient. Every record is a
    /// whole position, never a delta, so any frame can re-baseline.
    AcceptResync {
        sequence: u64,
        previous: Option<u64>,
    },
    /// Exactly the watermark: a re-delivery. Refused: a chunk already applied adds nothing.
    RejectDuplicate { sequence: u64 },
    /// Older than the watermark: a genuinely stale frame from a slower producer
    /// or a reordered path. This is the case the closeout finding is about.
    RejectStale { sequence: u64, watermark: u64 },
}

/// Admission decision, optional applied records and optional acknowledgement bytes.
pub type ChunkAdmission = (Freshness, Option<Vec<NodeUpdate>>, Option<Vec<u8>>);

impl Freshness {
    /// Whether the caller should apply this frame's records.
    pub fn is_accepted(self) -> bool {
        matches!(
            self,
            Freshness::Accept { .. }
                | Freshness::AcceptUnsequenced
                | Freshness::AcceptResync { .. }
        )
    }
}

/// Running counts of gate verdicts, for the debug HUD and closeout probes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FreshnessStats {
    pub accepted: u64,
    pub accepted_unsequenced: u64,
    pub resyncs: u64,
    pub rejected_duplicate: u64,
    pub rejected_stale: u64,
}

/// Consumer-side ordering gate for the V5 broadcast sequence (ADR-2018).
///
/// # The contract
///
/// A sequence *envelope* only supplies ordering information; it does not enforce
/// it. Ordered delivery on one socket does not prove that concurrent producers, or a
/// reconnect to a restarted producer, can never hand this consumer older state than it
/// already has. (A frame carries whole positions for some of the nodes, so there are no
/// deltas to order.) This gate is the missing half:
///
/// | Situation | Verdict |
/// |---|---|
/// | first sequenced frame | `Accept`, watermark set |
/// | `seq > watermark` | `Accept`, watermark advances |
/// | `seq == watermark` | `RejectDuplicate` |
/// | `seq < watermark` | `RejectStale` |
/// | V3 frame (no sequence) | `AcceptUnsequenced`, watermark untouched |
/// | first sequenced frame after [`reconnect`](Self::reconnect) | `AcceptResync`, watermark re-based |
///
/// The watermark is monotonic *within* a connection epoch and only ever moves
/// backwards through an explicit resync, so a stale frame can never overwrite
/// newer positions.
#[derive(Debug, Clone, Default)]
pub struct FreshnessGate {
    watermark: Option<u64>,
    awaiting_resync: bool,
    stats: FreshnessStats,
}

impl FreshnessGate {
    /// A gate with no baseline yet: the first sequenced frame of either kind is
    /// accepted and sets the watermark.
    pub fn new() -> Self {
        Self::default()
    }

    /// Highest sequence accepted in the current epoch, if any.
    pub fn watermark(&self) -> Option<u64> {
        self.watermark
    }

    /// Verdict counters since construction.
    pub fn stats(&self) -> FreshnessStats {
        self.stats
    }

    /// Whether the gate is waiting for the first sequenced frame to re-establish a baseline.
    pub fn awaiting_resync(&self) -> bool {
        self.awaiting_resync
    }

    /// Note that the socket dropped and reconnected. The producer may have
    /// restarted its sequence space, so the existing watermark can no longer be
    /// compared against incoming sequences: the next sequenced frame re-baselines.
    pub fn reconnect(&mut self) {
        self.awaiting_resync = true;
    }

    /// Judge one frame's sequence. `sequence` is `None` for an unsequenced V3 frame.
    pub fn admit(&mut self, sequence: Option<u64>) -> Freshness {
        let Some(seq) = sequence else {
            // V3 carries no ordering information. Accept for compatibility, but
            // never let it move the watermark — an unsequenced frame must not be
            // able to unblock a sequence the gate has already refused.
            self.stats.accepted_unsequenced += 1;
            return Freshness::AcceptUnsequenced;
        };

        if self.awaiting_resync {
            let previous = self.watermark;
            self.watermark = Some(seq);
            self.awaiting_resync = false;
            self.stats.resyncs += 1;
            return Freshness::AcceptResync {
                sequence: seq,
                previous,
            };
        }

        match self.watermark {
            None => {
                self.watermark = Some(seq);
                self.stats.accepted += 1;
                Freshness::Accept { sequence: seq }
            }
            Some(wm) if seq > wm => {
                self.watermark = Some(seq);
                self.stats.accepted += 1;
                Freshness::Accept { sequence: seq }
            }
            Some(wm) if seq == wm => {
                self.stats.rejected_duplicate += 1;
                Freshness::RejectDuplicate { sequence: seq }
            }
            Some(wm) => {
                self.stats.rejected_stale += 1;
                Freshness::RejectStale {
                    sequence: seq,
                    watermark: wm,
                }
            }
        }
    }

    /// Decode a frame and gate it in one step. Returns the records only when the
    /// verdict admits them, so a caller cannot accidentally apply a rejected
    /// frame it already decoded.
    pub fn admit_frame(
        &mut self,
        bytes: &[u8],
    ) -> Result<(Freshness, Option<Vec<NodeUpdate>>), DecodeError> {
        let (sequence, updates) = decode_position_frame_with_sequence(bytes)?;
        let verdict = self.admit(sequence);
        Ok(if verdict.is_accepted() {
            (verdict, Some(updates))
        } else {
            (verdict, None)
        })
    }

    /// [`admit_frame`](Self::admit_frame) plus the acknowledgement owed for it: `Some(bytes)` only
    /// when the frame was applied and names a sequence (ADR-2141). The caller applies the records,
    /// THEN sends the ack, so the server's next chunk is paced by what this client has consumed.
    pub fn admit_and_ack(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<ChunkAdmission, DecodeError> {
        let (verdict, updates) = self.admit_frame(bytes)?;
        let ack = match (&updates, ack_sequence(verdict)) {
            (Some(u), Some(seq)) => Some(encode_broadcast_ack(seq, u.len() as u32, now_ms)),
            _ => None,
        };
        Ok((verdict, updates, ack))
    }
}

/// Validate one decoded record. Returns `None` (drop it) when a position or
/// velocity component is non-finite or a position exceeds [`WORLD_LIMIT_M`];
/// otherwise clamps positions to [`WORLD_CLAMP_M`] and neutralises any
/// non-finite analytics-tail scalar so colour/size mapping stays well-defined.
fn sanitize_node_update(mut u: NodeUpdate) -> Option<NodeUpdate> {
    for c in u.position.iter().chain(u.velocity.iter()) {
        if !c.is_finite() {
            return None;
        }
    }
    // Hard-reject corrupt magnitudes only. Do NOT clamp survivors: the live
    // layout legitimately overshoots the physics volume (observed r_max ~3200),
    // and clamping collapses distinct outliers onto the bounds-cube faces —
    // which renders as an edge fan converging on the clamped face.
    for c in u.position.iter() {
        if c.abs() > WORLD_LIMIT_M {
            return None;
        }
    }
    if !u.anomaly.is_finite() {
        u.anomaly = 0.0;
    }
    if !u.centrality.is_finite() {
        u.centrality = 0.0;
    }
    if !u.sssp_distance.is_finite() {
        u.sssp_distance = 0.0;
    }
    Some(u)
}

#[inline]
fn read_f32(bytes: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

#[inline]
fn read_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn parse_node_record(bytes: &[u8]) -> NodeUpdate {
    let raw_id = read_u32(bytes, 0);
    let kind = NodeKind::from_wire_id(raw_id);
    let node_id = raw_id & NODE_ID_MASK;
    let position = [read_f32(bytes, 4), read_f32(bytes, 8), read_f32(bytes, 12)];
    let velocity = [
        read_f32(bytes, 16),
        read_f32(bytes, 20),
        read_f32(bytes, 24),
    ];
    NodeUpdate {
        node_id,
        kind,
        position,
        velocity,
        sssp_distance: read_f32(bytes, 28),
        sssp_parent: read_u32(bytes, 32) as i32,
        cluster_id: read_u32(bytes, 36),
        anomaly: read_f32(bytes, 40),
        community_id: read_u32(bytes, 44),
        centrality: read_f32(bytes, 48),
    }
}

/// Protocol version byte of a frame, or `None` if empty.
pub fn frame_version(bytes: &[u8]) -> Option<u8> {
    bytes.first().copied()
}

/// Message-type byte prefixing a binary `0x23 AGENT_ACTION` beam frame (server
/// `src/utils/binary_protocol.rs` `MessageType::AgentAction = 0x23`). Fanned to
/// every `/wss` client via `broadcast_to_all` — the same binary path as position
/// frames — so the XR socket receives it. Distinguished from position frames
/// (`0x03`/`0x05`) by this leading byte.
pub const MSG_AGENT_ACTION: u8 = 0x23;

/// One decoded agent→node action from a `0x23` beam frame (Pillar 2 data plane).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentAction {
    /// Acting agent's wire id (may carry `AGENT_NODE_FLAG`; the store masks it).
    pub source_agent_id: u32,
    /// KG-space id of the node being acted on (plain node id, no flag bits).
    pub target_node_id: u32,
    /// `AgentActionType` (0 Query..5 Transform).
    pub action_type: u8,
    /// Server timestamp (ms, `% u32::MAX`).
    pub timestamp: u32,
    /// Task/intent line extracted from the optional action payload (empty if none).
    pub task: String,
    /// `state` from the payload when this is a **state frame** (ADR-2142 amendment:
    /// `working` | `done` | `retired`), `None` for an ordinary action.
    pub state: Option<String>,
    /// `name` from a state frame's payload (empty if none).
    pub name: String,
    /// `quiet_s` from a state frame's payload: the agent's last action was this many seconds
    /// ago, and nothing has been heard since (ADR-2266).
    pub quiet_s: Option<u32>,
    /// `blocked` from a state frame's payload: the agent has said that it cannot go on without
    /// its user.
    pub blocked: bool,
}

/// Apply one decoded `0x23` batch to the registry: the single agent ingest path for demo,
/// real and hub agents alike (ADR-2109 D3, ADR-2142). A state frame (payload `state`) is
/// presence and state only; an ordinary action is work evidence, and only an applied
/// (in-order) action moves the drift (ADR-2135).
pub fn apply_agent_actions(
    store: &mut crate::render_store::RenderStore,
    actions: &[AgentAction],
    now_s: f64,
) {
    for a in actions {
        // Only the server's keep-alives carry `blocked`, and they have no words of the agent's: for
        // one on a roster the `intent` is its name (ADR-2266). It must not replace the question.
        let words = if a.blocked { "" } else { a.task.as_str() };
        // A question belongs to the wait and to the page it was asked at. Neither is over because
        // nothing was heard for a while, which clears the agent's status and target.
        let page = a.target_node_id & crate::render_store::NODE_ID_MASK;
        let question_ends = words.is_empty()
            && store.agent_rec(a.source_agent_id).is_some_and(|rec| {
                if a.blocked {
                    page != 0 && page != rec.task_page
                } else {
                    rec.waits
                }
            });
        if let Some(state) = &a.state {
            let applied = store.apply_agent_state_frame(
                a.source_agent_id,
                a.target_node_id,
                state,
                words,
                &a.name,
                a.timestamp,
            );
            if applied && question_ends {
                store.forget_agent_task(a.source_agent_id);
            }
            if applied && a.blocked {
                store.set_agent_blocked(a.source_agent_id);
            } else if let (true, Some(quiet_s)) = (applied, a.quiet_s) {
                store.set_agent_silent(a.source_agent_id, quiet_s);
            }
            continue;
        }
        let applied = store.record_agent_action(
            a.source_agent_id,
            a.target_node_id,
            a.action_type,
            a.timestamp,
            words,
        );
        if applied && question_ends {
            store.forget_agent_task(a.source_agent_id);
        }
        if applied {
            store.record_agent_drift(a.source_agent_id, a.target_node_id, now_s);
        }
    }
}

/// The `state`, `name`, `quiet_s` and `blocked` keys of a `0x23` payload, when it is a JSON object carrying a
/// `state` string (a state frame from the server's real-agent producer). Never fails.
fn extract_action_state(payload: &[u8]) -> (Option<String>, String, Option<u32>, bool) {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(payload) else {
        return (None, String::new(), None, false);
    };
    let state = val.get("state").and_then(|v| v.as_str()).map(str::to_owned);
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let quiet_s = val
        .get("quiet_s")
        .and_then(|v| v.as_u64())
        .map(|s| u32::try_from(s).unwrap_or(u32::MAX));
    let blocked = val.get("blocked").and_then(|v| v.as_bool()) == Some(true);
    (state, name, quiet_s, blocked)
}

/// Best-effort extraction of a human task line from a `0x23` action payload. The
/// payload (desktop parity, `parseActionPayload`) is either a JSON object with an
/// `intent` field, or a bare intent string, or absent. Never fails: an
/// unparseable payload yields an empty string.
fn extract_action_task(payload: &[u8]) -> String {
    if payload.is_empty() {
        return String::new();
    }
    let Ok(text) = std::str::from_utf8(payload) else {
        return String::new();
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(intent) = val.get("intent").and_then(|v| v.as_str()) {
            return intent.to_owned();
        }
        // A JSON string literal payload ("...") decodes to a Value::String.
        if let Some(s) = val.as_str() {
            return s.to_owned();
        }
        // JSON object without an `intent` key ⇒ no task line.
        if val.is_object() {
            return String::new();
        }
    }
    // Bare (non-JSON) string payload.
    trimmed.to_owned()
}

/// Decode a binary `0x23 AGENT_ACTION` batch frame into its actions. Wire layout
/// (server `encode_agent_actions`): `[0x23][u16 count]( [u16 ev_len][ev_len bytes] )*`
/// where each event body is `source u32 | target u32 | action u8 | ts u32 |
/// duration u16 | payload…` (15-byte fixed header + variable payload). Returns
/// `None` if the frame is not a `0x23` frame; otherwise a (possibly empty) list.
/// Never panics on a short/malformed frame — a truncated event ends the parse.
pub fn decode_agent_action_frame(bytes: &[u8]) -> Option<Vec<AgentAction>> {
    if bytes.first().copied() != Some(MSG_AGENT_ACTION) {
        return None;
    }
    let mut out = Vec::new();
    if bytes.len() < 3 {
        return Some(out); // header-only / truncated count ⇒ no events
    }
    let count = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
    let mut off = 3usize;
    const EV_HEADER: usize = 15;
    for _ in 0..count {
        if off + 2 > bytes.len() {
            break;
        }
        let ev_len = u16::from_le_bytes([bytes[off], bytes[off + 1]]) as usize;
        off += 2;
        if off + ev_len > bytes.len() || ev_len < EV_HEADER {
            break;
        }
        let ev = &bytes[off..off + ev_len];
        off += ev_len;
        let source_agent_id = u32::from_le_bytes([ev[0], ev[1], ev[2], ev[3]]);
        let target_node_id = u32::from_le_bytes([ev[4], ev[5], ev[6], ev[7]]);
        let action_type = ev[8];
        let timestamp = u32::from_le_bytes([ev[9], ev[10], ev[11], ev[12]]);
        // ev[13..15] = duration_ms (animation hint) — unused by the data plane.
        let task = extract_action_task(&ev[EV_HEADER..]);
        let (state, name, quiet_s, blocked) = extract_action_state(&ev[EV_HEADER..]);
        out.push(AgentAction {
            source_agent_id,
            target_node_id,
            action_type,
            timestamp,
            task,
            state,
            name,
            quiet_s,
            blocked,
        });
    }
    Some(out)
}

#[cfg(not(test))]
use std::collections::VecDeque;
#[cfg(not(test))]
use std::sync::{Arc, Mutex};
#[cfg(not(test))]
use std::time::Instant;

/// Network → main-thread events for the `/wss` graph stream. The recv pump runs
/// on the tokio runtime and can never touch Godot objects (not `Send`), so it
/// pushes events here; `poll()` drains them on the scene-tree thread. This is a
/// plain transport data type (no Godot deps) so it is available under `cfg(test)`
/// for the transport module's own tests.
pub enum GraphInbound {
    Connected,
    /// The connection could not be made, and why. `Disconnected` follows.
    Failed(crate::secure::Problem),
    Disconnected,
    Frame(Vec<u8>),
    /// Edge topology + node label metadata from the `initialGraphLoad` text frame.
    Topology {
        edges: Vec<EdgeSpec>,
        metas: Vec<NodeMetaWire>,
    },
    /// Any other JSON text frame on the multiplexed `/wss` socket (e.g.
    /// `broker:new_case`, `broker:case_decided`). Forwarded verbatim to GDScript
    /// via `text_message`; the scene layer routes by the envelope `type`.
    Text(String),
}

/// Classify an inbound text frame from the multiplexed `/wss` graph socket.
/// The `initialGraphLoad` topology is decoded into [`GraphInbound::Topology`];
/// every other JSON envelope (broker events, acks, info frames) is forwarded
/// verbatim as [`GraphInbound::Text`] for the scene layer to route by `type`.
/// Pure (no Godot deps) so it is unit-testable under `cfg(test)`.
pub fn classify_graph_text(text: &str) -> GraphInbound {
    match parse_initial_graph(text) {
        Some((edges, metas)) => GraphInbound::Topology { edges, metas },
        None => GraphInbound::Text(text.to_owned()),
    }
}

#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct BinaryProtocolClient {
    inbox: Arc<Mutex<VecDeque<GraphInbound>>>,
    handle: Option<crate::transport::ConnHandle>,
    outbound: Option<tokio::sync::mpsc::UnboundedSender<crate::transport::Outbound>>,
    /// Latest edge topology from `initialGraphLoad`, flattened for Godot.
    edges_flat: Vec<i32>,
    edge_weights: Vec<f32>,
    /// Per-edge predicate (parallel to the `get_edges()` pair list); empty string
    /// = untyped. Feeds the visual query builder's concrete-predicate triples.
    edge_types: Vec<String>,
    /// Hot-path render store: owns node targets/positions and packs the MultiMesh
    /// instance buffers so GDScript never loops per-instance (PRD-008 perf).
    store: crate::render_store::RenderStore,
    hide_filtered: bool,
    /// Class code (0 knowledge, 1 ontology, 2 agent, 3 plain) of every node applied from a
    /// position frame since connect, for the per-volume class masks (XR phase-1 §2.4). The
    /// render store keeps the same map privately for its type filter; this copy keeps
    /// `render_store.rs` untouched. Cleared on connect, pruned when agents are retired.
    node_class: std::collections::HashMap<u32, u8>,
    /// Code-link tables for the current topology (ADR-2164 D4): this connection's IRI → ids
    /// (VisionClaw) and annotated code nodes (Codescape). Rebuilt on every initialGraphLoad.
    iri_ids: std::collections::HashMap<String, Vec<u32>>,
    code_refs: Vec<crate::link_index::CodeRef>,
    held_pages: HeldPages,
    /// ADR-2018 consumer freshness gate for the V5 broadcast sequence. Decoding
    /// a frame and deciding whether to apply it are separate steps: a stale frame
    /// is perfectly well-formed, and only this gate stops it overwriting newer
    /// positions after a reorder or a reconnect to a restarted producer.
    freshness: FreshnessGate,
    /// ADR-2034 server-clock anchor: the newest action timestamp seen (server ms)
    /// paired with the local instant it arrived. Agent evidence is stamped on the
    /// server clock, which this client does not otherwise hold, so expiry ages
    /// evidence against this anchor advanced by locally elapsed time.
    clock_anchor: Option<(u32, Instant)>,
    /// WP2: ADR-2047 receive state for `settingsUpdated` frames.
    settings: crate::settings_sync::SettingsSync,
    /// WP2: coalesces `graphUpdated` into `requestInitialData` the server serves.
    refetch: crate::settings_sync::RefetchGate,
    /// WP4: signature of the last hull mesh handed to GDScript.
    hull_sig: Option<u64>,
    created: Instant,
    /// Wall time of the last node / edge LOD pack, including the hand-off to a
    /// Godot packed array (the benchmark's `pack_ms`).
    last_node_pack: std::time::Duration,
    last_edge_pack: std::time::Duration,
    /// Thread-CPU time of the same spans (the timing gate; immune to preemption).
    last_node_pack_cpu: std::time::Duration,
    last_edge_pack_cpu: std::time::Duration,
    /// Origin of the render store's local millisecond clock (attention-heat decay).
    heat_epoch: Instant,
    /// Last heat sweep, so cold entries are dropped at ~1 Hz.
    last_heat_sweep: Instant,
    /// Latches once this connection has applied its first position frame, so
    /// `stream_live` fires once per connection. Cleared on connect, close and drop.
    stream_live: bool,
    base: Base<RefCounted>,
}

#[cfg(not(test))]
#[godot_api]
impl BinaryProtocolClient {
    #[signal]
    fn connection_changed(connected: bool);

    /// The connection could not be made: a [`crate::secure::Problem`] as JSON.
    /// `connection_changed(false)` follows.
    #[signal]
    fn connection_failed(problem: GString);

    /// Fired when an `initialGraphLoad` topology lands; read the edge list via
    /// `get_edges()` / `get_edge_weights()`.
    #[signal]
    fn topology_updated(edge_count: u32);

    /// Fired for every non-topology JSON text frame on the multiplexed `/wss`
    /// socket (e.g. `broker:new_case`). The scene layer parses the envelope and
    /// routes by its `type`; the Rust side stays transport-only.
    #[signal]
    fn text_message(json: GString);

    /// Fired once per connection, when the first position frame passes the
    /// freshness gate and is applied. A socket that upgrades and then closes never
    /// fires it, so the scene's reconnect backoff resets on this, not on
    /// `connection_changed(true)` (audit D3).
    #[signal]
    fn stream_live();

    #[func]
    fn create() -> Gd<Self> {
        Gd::from_init_fn(|base| Self {
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            handle: None,
            outbound: None,
            held_pages: HeldPages::default(),
            edges_flat: Vec::new(),
            edge_weights: Vec::new(),
            edge_types: Vec::new(),
            store: crate::render_store::RenderStore::new(),
            hide_filtered: false,
            node_class: std::collections::HashMap::new(),
            iri_ids: std::collections::HashMap::new(),
            code_refs: Vec::new(),
            freshness: FreshnessGate::new(),
            clock_anchor: None,
            settings: crate::settings_sync::SettingsSync::new(),
            refetch: crate::settings_sync::RefetchGate::default(),
            hull_sig: None,
            created: Instant::now(),
            last_node_pack: std::time::Duration::ZERO,
            last_edge_pack: std::time::Duration::ZERO,
            last_node_pack_cpu: std::time::Duration::ZERO,
            last_edge_pack_cpu: std::time::Duration::ZERO,
            heat_epoch: Instant::now(),
            last_heat_sweep: Instant::now(),
            stream_live: false,
            base,
        })
    }

    /// Connect to the `/wss` graph stream (positions are streamed to a registered session; this client acknowledges each chunk), binary position
    /// updates, and queue every frame for `poll()` to decode on the main
    /// thread. Non-blocking: the connection is established on the tokio
    /// runtime. `nostr_secret_hex` (optional) authenticates the session with a
    /// NIP-98 event so mutating messages (node drag/pin) are accepted by the
    /// server; without it the stream is anonymous and read-only.
    #[func]
    fn connect_to_url(&mut self, url: GString, nostr_secret_hex: GString) {
        self.store.clear();
        self.held_pages.clear();
        self.node_class.clear();
        self.iri_ids.clear();
        self.code_refs.clear();
        // A fresh inbox per connection: the previous pump may still push (an aborted task can
        // finish its current send) and anything it queued belongs to the old generation's id
        // space. Swapping, rather than clearing, makes "wire ids are valid only within one
        // generation" (XR phase-1 §1) hold for every event poll() drains from here on.
        if let Some(h) = self.handle.take() {
            h.abort();
        }
        self.inbox = Arc::new(Mutex::new(VecDeque::new()));
        // An aborted pump never emits Disconnected, so apply its resets here: the new
        // socket may meet a producer that restarted its sequence space (ADR-2018) and
        // owes a fresh initialGraphLoad cooldown.
        self.freshness.reconnect();
        self.refetch.reset_connection();
        self.stream_live = false;
        let (handle, outbound) = crate::transport::spawn_graph_stream(
            url.to_string(),
            nostr_secret_hex.to_string(),
            self.inbox.clone(),
        );
        self.handle = Some(handle);
        self.outbound = Some(outbound);
    }

    #[func]
    fn close(&mut self) {
        if let Some(h) = self.handle.take() {
            h.abort();
        }
        self.outbound = None;
        self.stream_live = false;
        // Drop whatever the closed socket queued: nothing from it may surface after close.
        self.inbox = Arc::new(Mutex::new(VecDeque::new()));
    }

    /// Drain queued network events on the scene-tree thread, decoding frames and
    /// emitting this client's signals. Call once per frame.
    #[func]
    fn poll(&mut self) {
        let drained: Vec<GraphInbound> = {
            let Ok(mut q) = self.inbox.lock() else {
                return;
            };
            q.drain(..).collect()
        };
        // Attention heat decays, and agents fall silent, on a local clock. It is advanced before
        // the frames are applied, so after a long pause they count as heard now.
        self.store
            .set_clock_ms(self.heat_epoch.elapsed().as_secs_f64() * 1000.0);
        for ev in drained {
            match ev {
                GraphInbound::Connected => {
                    self.base_mut()
                        .emit_signal("connection_changed", &[Variant::from(true)]);
                }
                GraphInbound::Failed(problem) => {
                    let json = GString::from(problem.to_json());
                    self.base_mut()
                        .emit_signal("connection_failed", &[Variant::from(json)]);
                }
                GraphInbound::Disconnected => {
                    // ADR-2018: the producer may restart its sequence space, so the
                    // watermark can no longer be compared against incoming
                    // sequences. Arm a resync — the next frame re-baselines.
                    self.freshness.reconnect();
                    // A new connection gets a fresh initialGraphLoad and a fresh
                    // server-side requestInitialData cooldown.
                    self.refetch.reset_connection();
                    self.stream_live = false;
                    self.base_mut()
                        .emit_signal("connection_changed", &[Variant::from(false)]);
                }
                GraphInbound::Frame(bytes) => self.emit_frame(&bytes),
                GraphInbound::Topology { edges, metas } => {
                    self.edges_flat.clear();
                    self.edge_weights.clear();
                    self.edge_types.clear();
                    let mut edge_inferred: Vec<bool> = Vec::with_capacity(edges.len());
                    for e in &edges {
                        self.edges_flat.push(e.source as i32);
                        self.edges_flat.push(e.target as i32);
                        self.edge_weights.push(e.weight);
                        self.edge_types
                            .push(e.edge_type.clone().unwrap_or_default());
                        edge_inferred.push(e.inferred);
                    }
                    // Register per-edge styles for the edge shader's INSTANCE_CUSTOM.a
                    // channel: relation grammar (Wave 2, Feature 4) with the Wave 3
                    // asserted/inferred override — an inferred edge is code 3
                    // (amber-dashed) regardless of predicate.
                    let codes: Vec<u8> = self
                        .edge_types
                        .iter()
                        .zip(edge_inferred.iter())
                        .map(|(t, &inf)| crate::render_store::edge_style_code_prov(t, inf))
                        .collect();
                    self.store.set_edge_styles(&self.edges_flat, &codes);
                    // Per-node degree = incident edge count (desktop parity) — one
                    // O(E) pass over the full edge list, drives the size formula.
                    self.store.compute_degrees(&self.edges_flat);
                    // Code-link tables, cached per topology (contract §2.4).
                    self.iri_ids = iri_table_from_metas(&metas);
                    self.code_refs = code_refs_from_metas(&metas);
                    // Feed node label metadata + file_size into the render store for
                    // the proximity-label overlay and the metadata size formula.
                    self.store.keep_meta(&metas.iter().map(|m| m.id).collect());
                    for m in metas {
                        // set_meta replaces the whole entry, so set_file_size AFTER
                        // it (merges into the just-inserted entry).
                        self.store.set_node_domain(m.id, &m.domain);
                        self.store.set_filter_inputs(
                            m.id,
                            crate::settings_sync::FilterInputs {
                                quality: m.quality,
                                authority: m.authority,
                                linked_page: m.population_type == "linked_page",
                            },
                        );
                        self.store
                            .set_meta(m.id, m.metadata_id, m.label, m.node_type, m.detail);
                        self.store.set_file_size(m.id, m.file_size);
                    }
                    let count = edges.len() as u32;
                    self.base_mut()
                        .emit_signal("topology_updated", &[Variant::from(count)]);
                }
                GraphInbound::Text(json) => {
                    self.base_mut()
                        .emit_signal("text_message", &[Variant::from(GString::from(json))]);
                }
            }
        }
        self.age_agents();
        if self.last_heat_sweep.elapsed().as_millis() >= 1000 {
            self.last_heat_sweep = Instant::now();
            self.store.sweep_heat();
        }
    }

    /// Send a raw JSON text frame on the graph socket (e.g. the beat-clock
    /// ping). No-op before `connect_to_url`.
    #[func]
    fn send_text(&mut self, json: GString) {
        if let Some(tx) = self.outbound.as_ref() {
            let _ = tx.send(crate::transport::Outbound::Text(json.to_string()));
        }
    }

    /// Flattened edge topology `[src0, tgt0, src1, tgt1, ...]` from the most
    /// recent `initialGraphLoad`. Pair i = (edges[2i], edges[2i+1]).
    #[func]
    fn get_edges(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.edges_flat.as_slice())
    }

    /// Edge weights parallel to the `get_edges()` pair list.
    #[func]
    fn get_edge_weights(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.edge_weights.as_slice())
    }

    /// Per-edge predicate strings parallel to the `get_edges()` pair list (empty
    /// string = untyped). Drives the visual query builder's concrete-predicate
    /// triples (Phase D).
    #[func]
    fn get_edge_types(&self) -> PackedStringArray {
        let mut out = PackedStringArray::new();
        for t in &self.edge_types {
            out.push(&GString::from(t.as_str()));
        }
        out
    }

    /// Begin a server-authoritative drag: the server pins the node and every
    /// connected client sees it move. Requires the NIP-98-authenticated
    /// connection (`nostr_secret_hex` in `connect_to_url`).
    #[func]
    fn send_drag_start(&mut self, node_id: u32, position: Vector3) {
        self.send_drag(DRAG_START_TYPE, node_id, Some(position));
    }

    #[func]
    fn send_drag_update(&mut self, node_id: u32, position: Vector3) {
        self.send_drag(DRAG_UPDATE_TYPE, node_id, Some(position));
    }

    /// End a drag: the server hands the node back to physics, pinned nowhere (ADR-2169).
    #[func]
    fn send_drag_end(&mut self, node_id: u32) {
        self.send_drag(DRAG_END_TYPE, node_id, None);
    }

    /// Pin a node where it is now, for everyone, or hand it back to physics. The one sender of
    /// both; it rides the outbound graph socket as `send_drag_*` does. Returns whether there was
    /// a socket to send on: the pin counts only when the server acknowledges it.
    #[func]
    fn send_node_pin(&mut self, node_id: u32, pinned: bool) -> bool {
        let Some(tx) = self.outbound.as_ref() else {
            return false;
        };
        let frame = node_pin_frame(&self.store, node_id, pinned);
        tx.send(crate::transport::Outbound::Text(frame)).is_ok()
    }

    // --- WP1 colour mode -------------------------------------------------------

    /// 0 = domain (desktop default), 1 = community (golden walk), 2 = codescape
    /// (the Codescape web client's community palette).
    #[func]
    fn set_color_mode(&mut self, mode: i64) {
        self.store
            .set_color_mode(crate::domain_palette::ColorMode::from_code(mode));
    }

    #[func]
    fn get_color_mode(&self) -> i64 {
        self.store.color_mode().code()
    }

    /// Whether the server has computed communities; without them Community colouring is
    /// one grey, and the HUD says so.
    #[func]
    fn has_communities(&self) -> bool {
        self.store.has_communities()
    }

    /// The colour mode a backend selects by default ("codescape" → 2, else 0).
    /// GDScript applies it on boot and on every backend switch (ADR-2143).
    #[func]
    fn default_color_mode_for_backend(&self, backend: GString) -> i64 {
        crate::domain_palette::ColorMode::for_backend(&backend.to_string()).code()
    }

    /// Per-viewer switch for the agent hover offset (default on). Off draws agents at
    /// their server position; the desktop client has the matching toggle.
    #[func]
    fn set_agent_offsets(&mut self, on: bool) {
        self.store.set_agent_offsets(on);
    }

    #[func]
    fn get_agent_offsets(&self) -> bool {
        self.store.agent_offsets()
    }

    // --- WP2 settings / filter sync ---------------------------------------------

    /// This session's signing pubkey, so its own `settingsUpdated` echoes drop.
    #[func]
    fn set_own_pubkey(&mut self, hex: GString) {
        self.settings.set_own_pubkey(&hex.to_string());
    }

    /// Route one `/wss` text frame through the ADR-2047 rules. Applies a
    /// `nodeFilter` to the render store itself and returns what the scene must
    /// do: `{kind: "node_filter"|"refetch"|"filter_ack"|"graph_updated"|"ignored",
    /// …}`. Receipt never writes anything back to the server.
    #[func]
    fn handle_settings_text(&mut self, json: GString) -> Dictionary {
        use crate::settings_sync::TextEvent;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut d = Dictionary::new();
        match self.settings.handle(&json.to_string(), now_ms) {
            TextEvent::NodeFilter(f) => {
                self.store.set_node_filter(Some(f));
                d.set("kind", "node_filter");
                d.set("enabled", f.enabled);
                d.set("include_linked_pages", f.include_linked_pages);
            }
            TextEvent::Refetch(category) => {
                d.set("kind", "refetch");
                d.set("category", GString::from(category));
            }
            TextEvent::FilterAck { enabled } => {
                d.set("kind", "filter_ack");
                if let Some(e) = enabled {
                    d.set("enabled", e);
                }
            }
            TextEvent::GraphUpdated { revision, reason } => {
                let ms = self.created.elapsed().as_millis() as i64;
                let accepted = self.refetch.note(revision, ms);
                d.set("kind", "graph_updated");
                d.set("accepted", accepted);
                d.set("reason", GString::from(reason));
            }
            TextEvent::Ignored(why) => {
                d.set("kind", "ignored");
                d.set("reason", why.as_str());
            }
        }
        d
    }

    /// Send `requestInitialData` when a coalesced `graphUpdated` is due. Call
    /// once per frame; returns true when a refetch went out.
    #[func]
    fn poll_graph_refetch(&mut self) -> bool {
        let ms = self.created.elapsed().as_millis() as i64;
        if !self.refetch.poll(ms) {
            return false;
        }
        match self.outbound.as_ref() {
            Some(tx) => tx
                .send(crate::transport::Outbound::Text(
                    r#"{"type":"requestInitialData"}"#.to_string(),
                ))
                .is_ok(),
            None => false,
        }
    }

    /// Nodes the received filter excludes (as of the last node-buffer build). Since
    /// ADR-2188 D4 they are greyed out, not removed.
    #[func]
    fn filter_hidden_count(&self) -> i64 {
        self.store.filter_hidden_count() as i64
    }

    /// Replace one highlight bit (ADR-2188 D4: 1 SELECTED, 2 HOVERED, 4 SEARCH_HIT,
    /// 16 FOCUS_NEIGHBOUR) with exactly `ids`. FILTERED_OUT (8) belongs to the
    /// filters and is ignored here. Returns whether any byte changed. Applied on the
    /// per-frame pack path, so it never invalidates the pack plans.
    #[func]
    fn set_highlight_ids(&mut self, bit: i64, ids: PackedInt32Array) -> bool {
        if !(0..=255).contains(&bit) {
            return false;
        }
        let v: Vec<u32> = ids
            .as_slice()
            .iter()
            .filter(|&&x| x >= 0)
            .map(|&x| x as u32)
            .collect();
        self.store.set_highlight_ids(bit as u8, &v)
    }

    /// ADR-2183 level of a node: 0 greyed out, 1 normal, 2 emphasised.
    #[func]
    fn highlight_level_of(&self, node_id: i64) -> i64 {
        if node_id < 0 {
            return 1;
        }
        self.store.highlight_level_of(node_id as u32) as i64
    }

    /// Nodes an interactive filter greys out (received filter or type filter).
    #[func]
    fn filtered_out_count(&self) -> i64 {
        self.store.filtered_out_count() as i64
    }

    /// Whether a node filter is active: the headset's quality toggle, or a received
    /// `nodeFilter` (`enabled` or the linked_page gate).
    #[func]
    fn has_node_filter(&self) -> bool {
        self.store.node_filter().is_some()
    }

    /// The headset's quality toggle, applied locally (audit A4): `enabled` greys
    /// nodes scored below `quality_threshold` (and linked pages) on the next node
    /// pack, with no server round trip; off restores the received filter, or none.
    /// Kept across reconnects. The scene still sends `filter_update` for the server.
    #[func]
    fn set_local_quality_filter(&mut self, enabled: bool, quality_threshold: f32) {
        let f =
            enabled.then(|| crate::settings_sync::NodeFilter::headset_quality(quality_threshold));
        self.store.set_local_quality_filter(f);
    }

    /// Whether the headset's quality toggle filter is on.
    #[func]
    fn local_quality_filter_on(&self) -> bool {
        self.store.local_quality_filter().is_some()
    }

    /// Parse a `GET /api/settings/physics` body into the fields XR tracks
    /// (`repel_k`, `rest_length`, `dag_bias_k`, `dag_level_distance`,
    /// `plane_bias_k`, `plane_spacing`, `axis_compression_z`); absent ones are
    /// omitted, a non-object body yields an empty dictionary.
    #[func]
    fn parse_physics_view(&self, body: GString) -> Dictionary {
        let mut d = Dictionary::new();
        if let Some(v) = crate::settings_sync::PhysicsView::parse(&body.to_string()) {
            for (k, x) in v.fields() {
                d.set(k, x as f64);
            }
        }
        d
    }

    // --- WP4 cluster hulls ------------------------------------------------------

    /// Hull mesh for `source` (0 off, 1 clusters, 2 communities) over the drawn
    /// nodes. When `only_if_changed` and the input signature is unchanged, returns
    /// `{changed: false}` without building anything. Otherwise `{changed: true,
    /// vertices, normals, colors, hulls, triangles}` for one ArrayMesh surface.
    #[func]
    fn build_hull_mesh(
        &mut self,
        source: i64,
        padding: f64,
        max_hulls: i64,
        only_if_changed: bool,
    ) -> Dictionary {
        let src = crate::hulls::HullSource::from_code(source);
        let params = crate::hulls::HullParams {
            padding: padding as f32,
            max_hulls: max_hulls.max(0) as usize,
            ..Default::default()
        };
        let sig = self.store.hull_signature(src, params);
        let mut d = Dictionary::new();
        if only_if_changed && self.hull_sig == Some(sig) {
            d.set("changed", false);
            return d;
        }
        self.hull_sig = Some(sig);
        let mesh = self.store.hull_mesh(src, params);
        hull_mesh_dict(&mut d, &mesh);
        d
    }

    /// Hulls from explicit points and group ids (benchmark/fixture path, no
    /// live graph needed). `groups[i] > 0` is point i's cluster id.
    #[func]
    fn hull_mesh_from_points(
        &self,
        points: PackedVector3Array,
        groups: PackedInt32Array,
        padding: f64,
        max_hulls: i64,
    ) -> Dictionary {
        let pts: Vec<crate::hulls::HullPoint> = points
            .as_slice()
            .iter()
            .zip(groups.as_slice().iter())
            .map(|(p, &g)| crate::hulls::HullPoint {
                cluster_id: g.max(0) as u32,
                community_id: 0,
                pos: [p.x, p.y, p.z],
            })
            .collect();
        let params = crate::hulls::HullParams {
            padding: padding as f32,
            max_hulls: max_hulls.max(0) as usize,
            ..Default::default()
        };
        let mesh = crate::hulls::build_hull_mesh(&pts, crate::hulls::HullSource::Clusters, params);
        let mut d = Dictionary::new();
        hull_mesh_dict(&mut d, &mesh);
        d
    }

    /// Feed one `/wss` text frame through the same classify → poll path the
    /// socket uses (topology decode or `text_message` signal). Fixture and test
    /// door: it exercises the real ingest path, never a scene-side shortcut.
    #[func]
    fn ingest_text(&mut self, json: GString) {
        let ev = classify_graph_text(&json.to_string());
        if let Ok(mut q) = self.inbox.lock() {
            q.push_back(ev);
        }
        self.poll();
    }

    /// Decode an explicit frame (e.g. captured fixture) and emit signals.
    #[func]
    fn ingest(&mut self, payload: PackedByteArray) {
        self.emit_frame(payload.as_slice());
    }

    // --- Agent-swarm data plane (Pillar 1-3, P1) --------------------------------

    /// Number of live agents in the swarm registry. P1 diagnostics surface: a
    /// non-zero count confirms the `0x23`
    /// beam stream is flowing to the XR socket before any visuals exist.
    #[func]
    fn agent_count(&self) -> i64 {
        self.store.agent_count() as i64
    }

    /// Sorted live agent ids — roster order for the Agents place (P5) and a probe
    /// for diagnostics.
    /// ADR-2135: a `memory_flash` credits the memory vertex of the separated
    /// layout to agent `agent_id` (a wire id; `< 0` = unnamed, shared by every
    /// registered agent). Fed by `beat_pulse.gd` from MemoryFlashCodec's
    /// `agent_id`.
    #[func]
    fn record_memory_flash(&mut self, agent_id: i64) {
        let now_s = self.created.elapsed().as_secs_f64();
        let agent = u32::try_from(agent_id).ok();
        self.store.record_memory_drift(agent, now_s);
    }

    /// ADR-2135: ease every agent's drift to now (GraphScene calls it at the
    /// embodiment cadence while the layout is separated).
    #[func]
    fn step_agent_drift(&mut self) {
        let now_s = self.created.elapsed().as_secs_f64();
        self.store.step_agent_drift(now_s);
    }

    /// ADR-2135: an agent's offset from the separated-layout centroid in server
    /// space (zero when idle). The work layer rests at the centroid plus this
    /// offset.
    #[func]
    fn agent_drift_offset(&self, agent_id: i64) -> Vector3 {
        let o = u32::try_from(agent_id)
            .map(|a| self.store.agent_drift_offset(a))
            .unwrap_or([0.0; 3]);
        Vector3::new(o[0], o[1], o[2])
    }

    #[func]
    fn agent_ids(&self) -> PackedInt32Array {
        let ids: Vec<i32> = self
            .store
            .agent_ids()
            .into_iter()
            .map(|id| id as i32)
            .collect();
        PackedInt32Array::from(ids.as_slice())
    }

    /// KG-space target node id an agent is currently working on, or `-1` if the
    /// agent is unknown or has no current target. Feeds the hover glide (P2) and
    /// work beam (P3).
    #[func]
    fn agent_target_node(&self, agent_id: i64) -> i64 {
        match self.store.agent_rec(agent_id as u32) {
            Some(rec) if rec.target_node_id != 0 => rec.target_node_id as i64,
            _ => -1,
        }
    }

    /// Derived status channel for an agent (`0` idle, `1` working, `2` blocked,
    /// `3` done, `4` no word), or `-1` if unknown. Drives the status halo (P2) + roster dot (P5).
    #[func]
    fn agent_status(&self, agent_id: i64) -> i64 {
        match self.store.agent_rec(agent_id as u32) {
            Some(rec) => rec.status as i64,
            None => -1,
        }
    }

    /// Current task line for an agent, or how long nothing has been heard from it (empty
    /// string if unknown or none). Rendered
    /// in the proximity label (P4) + Swarm roster (P5).
    #[func]
    fn agent_task(&self, agent_id: i64) -> GString {
        GString::from(self.store.agent_line(agent_id as u32).as_str())
    }

    /// Pack the work-beam MultiMesh buffer (Pillar 2, P3): one cylinder per active
    /// agent→target-node link, 16 floats/instance (12 transform + 4 custom, with
    /// the agent status code in `INSTANCE_CUSTOM.a`). Assign the result to the
    /// `AgentMulti` MultiMesh `buffer` (its `agent_beam` material reads `.a`);
    /// `buffer.size() / 16` is the instance count. Call once per render phase.
    /// `radius_comp` folds GraphRoot scale into the beam's cylinder radius.
    #[func]
    fn build_beam_buffer(&self, radius_comp: f32) -> PackedFloat32Array {
        PackedFloat32Array::from(self.store.build_beam_buffer(radius_comp).as_slice())
    }

    /// Publish embodiment anchors (server space) for agents the scene embodies:
    /// `ids[i]` pairs with `positions[i]`. The work beam starts at the
    /// avatar the user sees, and only there: an agent with no anchor has no beam, and its id is
    /// never read as a graph node id. Visual-only: node positions and physics are never touched. Call once per frame for embodied agents.
    #[func]
    fn set_agent_anchors(&mut self, ids: PackedInt32Array, positions: PackedVector3Array) {
        let ids: Vec<u32> = ids.as_slice().iter().map(|&x| x as u32).collect();
        let pos: Vec<[f32; 3]> = positions
            .as_slice()
            .iter()
            .map(|p| [p.x, p.y, p.z])
            .collect();
        self.store.set_agent_anchors(&ids, &pos);
    }

    /// Remove agents from the registry outright (record + anchor). The explicit
    /// lifecycle end for agents that will not return — the headset retires the
    /// demo's synthetic ids when the server-side demo stops (`graph_parity.gd`)
    /// so no demo state can outlive the demo. Returns
    /// the number of records removed.
    #[func]
    fn retire_agents(&mut self, ids: PackedInt32Array) -> i64 {
        let ids: Vec<u32> = ids.as_slice().iter().map(|&x| x as u32).collect();
        self.forget_agent_class(&ids);
        self.store.retire_agents(&ids) as i64
    }

    // --- hot-path render API (PRD-008): the store owns positions; GDScript calls
    // these per frame instead of looping per instance. ------------------------

    /// Ease every render position toward its streamed target. `grab_id` < 0 means
    /// no grab; otherwise that node is pinned to `grab_pos` (server space) so it
    /// tracks the hand. Call once per poll (per frame).
    #[func]
    fn hunt(&mut self, ease: f32, grab_id: i64, grab_pos: Vector3) {
        let gid = if grab_id < 0 {
            None
        } else {
            Some(grab_id as u32)
        };
        self.store
            .hunt(ease, gid, [grab_pos.x, grab_pos.y, grab_pos.z]);
    }

    /// `hunt` for any number of held nodes (one per hand). `ids[i]` is pinned to
    /// `positions[i]` (server space); the arrays are zipped, extra entries in the
    /// longer one are ignored. Empty arrays mean no grab.
    #[func]
    fn hunt_grabs(&mut self, ease: f32, ids: PackedInt32Array, positions: PackedVector3Array) {
        let grabs: Vec<(u32, [f32; 3])> = ids
            .as_slice()
            .iter()
            .zip(positions.as_slice().iter())
            .filter(|(id, _)| **id >= 0)
            .map(|(id, p)| (*id as u32, [p.x, p.y, p.z]))
            .collect();
        self.store.hunt_grabs(ease, &grabs);
    }

    /// Pack the node MultiMesh buffer for the drawn `ids` (20 floats/instance:
    /// transform + colour + custom). `scale_comp` folds GraphRoot scale + the HUD
    /// node-size factor; size eases `size_lo..size_hi` by sqrt(centrality-norm).
    #[func]
    fn build_node_buffer(
        &mut self,
        ids: PackedInt32Array,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> PackedFloat32Array {
        let v = self
            .store
            .build_node_buffer(ids.as_slice(), scale_comp, size_lo, size_hi);
        PackedFloat32Array::from(v.as_slice())
    }

    /// Set the nodes whose proximity/grab label overlay is showing. They ease to
    /// 30 % alpha (`LABEL_FADE_ALPHA`) and are packed into the transparent-pass
    /// buffer (`faded_node_buffer`) instead of the opaque one, so the co-located
    /// label reads through the sphere. Pass empty to fade everything back.
    #[func]
    fn set_labelled(&mut self, ids: PackedInt32Array) {
        let v: Vec<u32> = ids.as_slice().iter().map(|&x| x as u32).collect();
        self.store.set_labelled(&v);
    }

    /// The transparent-pass node buffer from the last `build_node_buffer` (same
    /// 20-float stride, COLOR.a = fade alpha). Assign it to NodesFadedMulti right
    /// after the opaque buffer; empty when nothing is labelled or fading.
    #[func]
    fn faded_node_buffer(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.store.faded_node_buffer())
    }

    /// Node-mesh LOD build (PRD-008 triangle budget): like `build_node_buffer`,
    /// but returns only the gem tier — the `near_cap` nodes nearest `cam` within
    /// `near_max_dist` (both in GraphRoot/server space; labelled nodes count
    /// against the cap). Read the remaining drawn nodes with
    /// `impostor_node_buffer()` for the 2-triangle impostor MultiMesh.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn build_node_buffer_lod(
        &mut self,
        ids: PackedInt32Array,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
        cam: Vector3,
        near_cap: i64,
        near_max_dist: f32,
    ) -> PackedFloat32Array {
        let t0 = crate::thread_cpu::CpuStopwatch::start();
        let v = self.store.build_node_buffer_lod(
            ids.as_slice(),
            scale_comp,
            size_lo,
            size_hi,
            [cam.x, cam.y, cam.z],
            near_cap.max(0) as usize,
            near_max_dist,
        );
        let out = PackedFloat32Array::from(v);
        (self.last_node_pack_cpu, self.last_node_pack) = t0.stop();
        out
    }

    /// Box of the nodes drawn by the last `build_node_buffer_lod` as `[minx, miny, minz, maxx,
    /// maxy, maxz]`, held nodes included; empty when it drew none.
    #[func]
    fn drawn_aabb(&self) -> PackedFloat32Array {
        self.store
            .drawn_aabb()
            .map_or_else(PackedFloat32Array::new, |bb| {
                PackedFloat32Array::from(bb.as_slice())
            })
    }

    /// Impostor-tier instances from the last `build_node_buffer_lod` (20-float
    /// stride, same layout as the node buffer).
    #[func]
    fn impostor_node_buffer(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.store.impostor_node_buffer())
    }

    /// Edge LOD build: like `build_edge_buffer`, but returns only the cylinder
    /// tier — the `near_cap` edges whose midpoint is nearest `cam` within
    /// `near_max_dist` (GraphRoot/server space). Read the rest with
    /// `ribbon_edge_buffer()` for the 2-triangle ribbon MultiMesh. Both buffers
    /// are 16 floats per instance (Invariant 3).
    #[func]
    fn build_edge_buffer_lod(
        &mut self,
        pairs: PackedInt32Array,
        radius_comp: f32,
        cam: Vector3,
        near_cap: i64,
        near_max_dist: f32,
    ) -> PackedFloat32Array {
        let t0 = crate::thread_cpu::CpuStopwatch::start();
        let v = self.store.build_edge_buffer_lod(
            pairs.as_slice(),
            radius_comp,
            [cam.x, cam.y, cam.z],
            near_cap.max(0) as usize,
            near_max_dist,
        );
        let out = PackedFloat32Array::from(v);
        (self.last_edge_pack_cpu, self.last_edge_pack) = t0.stop();
        out
    }

    /// Triangles the graph layers draw at these instance counts
    /// (`lod::graph_layer_triangles`), for the live FrameBudget pass.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn graph_layer_triangles(
        &self,
        gems: i64,
        faded: i64,
        halos: i64,
        impostors: i64,
        cylinders: i64,
        ribbons: i64,
        hull_tris: i64,
    ) -> i64 {
        let u = |v: i64| v.max(0) as usize;
        crate::lod::graph_layer_triangles(
            u(gems),
            u(faded),
            u(halos),
            u(impostors),
            u(cylinders),
            u(ribbons),
            u(hull_tris),
        ) as i64
    }

    /// Milliseconds spent in the last node + edge LOD pack (Rust side, including
    /// the near-tier hand-off; the far-tier getters are separate calls).
    #[func]
    fn last_pack_ms(&self) -> f64 {
        (self.last_node_pack + self.last_edge_pack).as_secs_f64() * 1000.0
    }

    /// Thread-CPU milliseconds of the last node + edge LOD pack: the timing gate
    /// (`thread_cpu.rs`), unaffected by time the thread spent descheduled.
    #[func]
    fn last_pack_cpu_ms(&self) -> f64 {
        (self.last_node_pack_cpu + self.last_edge_pack_cpu).as_secs_f64() * 1000.0
    }

    /// The calling thread's CPU clock in milliseconds, for bracketing a span in
    /// GDScript (`CLOCK_THREAD_CPUTIME_ID`; wall clock where unavailable).
    #[func]
    fn thread_cpu_ms(&self) -> f64 {
        crate::thread_cpu::thread_cpu_ns() as f64 / 1.0e6
    }

    /// Keeps the calling (main) thread on the CPUs that share its L3 cache: the
    /// scene as it starts, and the benchmark. Returns those CPUs; empty when
    /// unavailable, as on Android (see `thread_cpu::pin_current_thread_to_l3`).
    #[func]
    fn pin_thread_to_l3(&self) -> PackedInt32Array {
        crate::thread_cpu::pin_current_thread_to_l3()
            .map(|d| d.into_iter().map(|c| c as i32).collect())
            .unwrap_or_default()
    }

    /// Ribbon-tier edges from the last `build_edge_buffer_lod` (16-float stride).
    #[func]
    fn ribbon_edge_buffer(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.store.ribbon_edge_buffer())
    }

    /// Pack the edge MultiMesh buffer for the ranked `pairs` (16 floats/instance:
    /// 12 transform + 4 INSTANCE_CUSTOM, custom `.a` = relation-type style code).
    /// Only edges with both endpoints in the last node buffer's drawn set survive.
    #[func]
    fn build_edge_buffer(
        &mut self,
        pairs: PackedInt32Array,
        radius_comp: f32,
    ) -> PackedFloat32Array {
        let v = self.store.build_edge_buffer(pairs.as_slice(), radius_comp);
        PackedFloat32Array::from(v.as_slice())
    }

    /// Apply a server fold plan (Wave 3 fold-level ladder). `hidden` = ids to
    /// suppress (L1); `members[i]` folds into `reps[i]` (L2/L3, parallel arrays).
    /// The badge count per representative is derived from the remap. Members hide,
    /// their edges re-route to the representative, and the representative shows a
    /// "+N" badge via the INSTANCE_CUSTOM.g channel. Call `clear_fold_plan` (or
    /// pass empty arrays) to return to full density.
    #[func]
    fn set_fold_plan(
        &mut self,
        hidden: PackedInt32Array,
        members: PackedInt32Array,
        reps: PackedInt32Array,
    ) {
        let to_u32 =
            |a: &PackedInt32Array| -> Vec<u32> { a.as_slice().iter().map(|&x| x as u32).collect() };
        self.store
            .set_fold_plan(&to_u32(&hidden), &to_u32(&members), &to_u32(&reps));
    }

    /// Clear the active fold plan (return to full density ∅).
    #[func]
    fn clear_fold_plan(&mut self) {
        self.store.clear_fold_plan();
    }

    /// Fold badge count for a node — members collapsed into it as a representative
    /// (0 when it is not a representative or no fold is active). Drives the
    /// proximity-label "(+N)" suffix.
    #[func]
    fn fold_badge_of(&self, node_id: u32) -> i64 {
        self.store.badge_of(node_id) as i64
    }

    /// Pack a semantic-plane node buffer (query result subgraph): `ids` at their
    /// stored positions lifted by `y_offset` (server space), community-coloured,
    /// no fold/query overlay. 20 floats/instance.
    #[func]
    fn build_plane_node_buffer(
        &self,
        ids: PackedInt32Array,
        y_offset: f32,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> PackedFloat32Array {
        let v = self.store.build_plane_node_buffer(
            ids.as_slice(),
            y_offset,
            scale_comp,
            size_lo,
            size_hi,
        );
        PackedFloat32Array::from(v.as_slice())
    }

    /// Pack a semantic-plane edge buffer: directed `pairs` at their stored endpoint
    /// positions lifted by `y_offset`. No drawn filter. 12 floats/instance.
    #[func]
    fn build_plane_edge_buffer(
        &self,
        pairs: PackedInt32Array,
        y_offset: f32,
        radius_comp: f32,
    ) -> PackedFloat32Array {
        let v = self
            .store
            .build_plane_edge_buffer(pairs.as_slice(), y_offset, radius_comp);
        PackedFloat32Array::from(v.as_slice())
    }

    /// Drawn node ids from the last `build_node_buffer`, for the interaction ray.
    #[func]
    fn get_render_ids(&self) -> PackedInt32Array {
        let ids: Vec<i32> = self
            .store
            .render_ids()
            .iter()
            .map(|&id| id as i32)
            .collect();
        PackedInt32Array::from(ids.as_slice())
    }

    /// Drawn render positions (server space) parallel to `get_render_ids()`.
    #[func]
    fn get_render_positions(&self) -> PackedVector3Array {
        let mut out = PackedVector3Array::new();
        for p in self.store.render_positions() {
            out.push(Vector3::new(p[0], p[1], p[2]));
        }
        out
    }

    /// Drawn node ids from the last node pack into pack slot `slot` (one per volume, see
    /// `set_pack_slot`), read without selecting the slot: the per-volume interaction ray
    /// reads every volume's own drawn set after all of them packed. Empty for an unknown slot.
    #[func]
    fn get_render_ids_for_slot(&self, slot: i64) -> PackedInt32Array {
        let ids: Vec<i32> = self
            .store
            .render_ids_for_slot(slot)
            .iter()
            .map(|&id| id as i32)
            .collect();
        PackedInt32Array::from(ids.as_slice())
    }

    /// Render positions (graph units) parallel to `get_render_ids_for_slot(slot)`.
    #[func]
    fn get_render_positions_for_slot(&self, slot: i64) -> PackedVector3Array {
        let mut out = PackedVector3Array::new();
        for p in self.store.render_positions_for_slot(slot) {
            out.push(Vector3::new(p[0], p[1], p[2]));
        }
        out
    }

    /// Node count in the store.
    #[func]
    fn node_count(&self) -> i64 {
        self.store.len() as i64
    }

    /// Where a node is drawn (ZERO if unknown) — used at grab start. Resolved by the same
    /// fold-aware answer the edges and the cross-volume links use.
    #[func]
    fn node_position(&self, node_id: u32) -> Vector3 {
        let p = self.store.position_of(node_id);
        Vector3::new(p[0], p[1], p[2])
    }

    /// The node's drawn radius over its volume's base radius, for the packer's size range.
    #[func]
    fn drawn_scale_of(&self, node_id: u32, size_lo: f32, size_hi: f32) -> f32 {
        self.store.drawn_scale_of(node_id, size_lo, size_hi)
    }

    /// The graph's robust bounds `[cx, cy, cz, radius]` in server (GraphRoot)
    /// space over every node position — the desktop's `graphBoundsFor` of the
    /// live position buffer, used to frame the memory cloud. The separated
    /// layout is folded out first so the bounds are one graph's (ADR-2135).
    /// Empty when the store holds no finite position.
    #[func]
    fn graph_robust_bounds(&self) -> PackedFloat32Array {
        match self.store.graph_robust_bounds() {
            Some(b) => {
                PackedFloat32Array::from(&[b.centre[0], b.centre[1], b.centre[2], b.radius][..])
            }
            None => PackedFloat32Array::new(),
        }
    }

    /// Select the pack slot (one per volume fed by this connection) that the following
    /// `build_*_buffer*` calls and last-pack reads (`get_render_ids`, `impostor_node_buffer`,
    /// `faded_node_buffer`, `ribbon_edge_buffer`) use. Slot 0 is the default.
    #[func]
    fn set_pack_slot(&mut self, slot: i64) {
        self.store.select_pack_slot(slot);
    }

    #[func]
    fn pack_slot(&self) -> i64 {
        self.store.active_pack_slot()
    }

    /// Forget a slot's plans and outputs (its volume closed).
    #[func]
    fn drop_pack_slot(&mut self, slot: i64) {
        self.store.drop_pack_slot(slot);
    }

    /// Local draw-list policy. Keep the full topology available for restoring the view.
    #[func]
    fn set_hide_filtered(&mut self, hide: bool) {
        self.hide_filtered = hide;
    }

    /// Ids in the render store whose class code bit is set in `mask` (`1 << class_code`; XR
    /// phase-1 §1). A volume's content source calls this once per topology or fit recompute.
    #[func]
    fn node_ids_for_mask(&mut self, mask: i64) -> PackedInt32Array {
        if self.hide_filtered {
            self.store.refresh_filter();
        }
        let ids = ids_for_class_mask(self.store.all_ids(), mask, |id| self.draw_class(id));
        PackedInt32Array::from(ids.as_slice())
    }

    /// `{iri: PackedInt32Array of wire ids}` for the current topology (ADR-2164 D4).
    #[func]
    fn iri_table(&self) -> Dictionary {
        let mut d = Dictionary::new();
        for (iri, ids) in &self.iri_ids {
            let v: Vec<i32> = ids.iter().map(|&i| i as i32).collect();
            d.set(
                GString::from(iri.as_str()),
                PackedInt32Array::from(v.as_slice()),
            );
        }
        d
    }

    /// `[{key, id, path, is_file, refs: [[iri, line], …]}]` for the current topology.
    #[func]
    fn code_refs(&self) -> VariantArray {
        let mut out = VariantArray::new();
        for c in &self.code_refs {
            let mut refs = VariantArray::new();
            for (iri, line) in &c.refs {
                let mut pair = VariantArray::new();
                pair.push(&GString::from(iri.as_str()).to_variant());
                pair.push(&(*line as i64).to_variant());
                refs.push(&pair.to_variant());
            }
            let mut d = Dictionary::new();
            d.set("key", GString::from(c.key.as_str()));
            d.set("id", c.id as i64);
            d.set("path", GString::from(c.path.as_str()));
            d.set("is_file", c.is_file);
            d.set("refs", refs);
            out.push(&d.to_variant());
        }
        out
    }

    /// Join `code`'s annotated nodes (the Codescape connection's client) against this
    /// client's IRI table (`link_index::join`). Returns `{records: [ADR-2164 D5 Dictionary],
    /// unresolved: int}`; class codes come from this client's applied frames, so an IRI on a
    /// node whose position has not arrived yet counts as unresolved until it does.
    #[func]
    fn join_code_links(
        &self,
        code: Gd<BinaryProtocolClient>,
        code_gen: i64,
        vc_gen: i64,
    ) -> Dictionary {
        let code = code.bind();
        let res = crate::link_index::join(&code.code_refs, code_gen, &self.iri_ids, vc_gen, |id| {
            self.node_class.get(&id).copied().unwrap_or(u8::MAX)
        });
        let mut records = VariantArray::new();
        for r in &res.records {
            records.push(&link_record_dict(r).to_variant());
        }
        let mut d = Dictionary::new();
        d.set("records", records);
        d.set("unresolved", res.unresolved as i64);
        d
    }

    /// Edge pairs inside one class mask, heaviest first, at most `max` pairs (see
    /// [`edges_for_class_mask`]).
    #[func]
    fn edges_for_mask(&mut self, mask: i64, max: i64) -> PackedInt32Array {
        if self.hide_filtered {
            self.store.refresh_filter();
        }
        let pairs = edges_for_class_mask(
            &self.edges_flat,
            &self.edge_weights,
            mask,
            max.max(0) as usize,
            |id| self.draw_class(id),
        );
        PackedInt32Array::from(pairs.as_slice())
    }

    /// Direct neighbours of `node_id` in the topology, unique, in wire order, at most
    /// `max` (ADR-2188 D4 FOCUS_NEIGHBOUR). One pass over the edge list in Rust, so a
    /// selection never copies the topology into GDScript.
    #[func]
    fn neighbours_of(&self, node_id: i64, max: i64) -> PackedInt32Array {
        let out = neighbours_in(&self.edges_flat, node_id, max.max(0) as usize);
        PackedInt32Array::from(out.as_slice())
    }

    /// Edges whose two ends are both in `mask`, before any cap (ADR-2188 D2).
    #[func]
    fn edge_count_for_mask(&self, mask: i64) -> i64 {
        edge_count_for_class_mask(&self.edges_flat, mask, |id| {
            self.node_class.get(&id).copied()
        }) as i64
    }

    /// Class code of a node (0 knowledge, 1 ontology, 2 agent, 3 plain), -1 when unknown.
    #[func]
    fn class_of(&self, node_id: i64) -> i64 {
        if node_id < 0 {
            return -1;
        }
        self.node_class
            .get(&(node_id as u32))
            .map(|&c| c as i64)
            .unwrap_or(-1)
    }

    /// Full-extent AABB `[minx,miny,minz,maxx,maxy,maxz]` (server space) over `ids`, skipping
    /// every id in `exclude` (the nodes held by a hand; empty = none) and ids not in the store.
    /// Empty array when none qualify.
    #[func]
    fn render_aabb_ids(
        &self,
        ids: PackedInt32Array,
        exclude: PackedInt32Array,
    ) -> PackedFloat32Array {
        let known = |id: u32| {
            self.node_class
                .contains_key(&id)
                .then(|| self.store.position_of(id))
        };
        match full_aabb_of(ids.as_slice(), exclude.as_slice(), known) {
            Some(bb) => PackedFloat32Array::from(bb.as_slice()),
            None => PackedFloat32Array::new(),
        }
    }

    /// The nodes a spoken name means (ADR-2262), among the classes in `class_mask`:
    /// `{ids, total, sure}`.
    #[func]
    fn find_named(&self, name: GString, class_mask: i64) -> Dictionary {
        let found = self.store.find_named(&name.to_string(), |id| {
            self.node_class
                .get(&id)
                .is_some_and(|&c| class_mask & (1i64 << (c as u32)) != 0)
        });
        let ids: Vec<i32> = found.ids.iter().map(|&id| id as i32).collect();
        dict! {
            "ids": PackedInt32Array::from(ids.as_slice()),
            "total": found.total as i64,
            "sure": found.sure,
        }
    }

    /// Whether a name offered a moment ago may still be gone to: its node is of a class
    /// in `class_mask` and on screen.
    #[func]
    fn can_find(&self, id: i64, class_mask: i64) -> bool {
        let id = id as u32;
        self.node_class
            .get(&id)
            .is_some_and(|&c| class_mask & (1i64 << (c as u32)) != 0)
            && self.store.on_screen(id)
    }

    /// Top `max` labelled nodes by centrality (highest first), resolved to visible
    /// representatives under the fold plan. Drives the wand search-teleport "top
    /// labels" radial (Wave 2, Feature 2) — the keyboardless search path.
    #[func]
    fn top_labels(&self, max: u32) -> PackedInt32Array {
        let ids = self.store.top_by_centrality(max as usize);
        let out: Vec<i32> = ids.into_iter().map(|id| id as i32).collect();
        PackedInt32Array::from(out.as_slice())
    }

    /// Primary label for a node (empty if unknown).
    #[func]
    fn label_of(&self, node_id: u32) -> GString {
        GString::from(self.store.label_of(node_id))
    }

    /// Secondary detail line for a node (node type + a metadata value).
    #[func]
    fn detail_of(&self, node_id: u32) -> GString {
        GString::from(self.store.detail_of(node_id))
    }

    /// Slug source (metadata_id) for a node — the double-click document view
    /// slugifies this, falling back to the label when empty.
    #[func]
    fn meta_id_of(&self, node_id: u32) -> GString {
        GString::from(self.store.meta_id_of(node_id))
    }

    /// The number that the page `metadata_id` has in the present graph, or -1. For the few pages
    /// kept across a new graph: it looks through all of them.
    #[func]
    fn node_of_page(&self, metadata_id: GString) -> i64 {
        self.store
            .node_of_page(&metadata_id.to_string())
            .map_or(-1, i64::from)
    }

    /// Mark a node as query variable `palette_idx` (visual query builder). The
    /// node recolours to the query palette and rim-flags on the next node-buffer
    /// build. Re-marking updates the palette slot.
    #[func]
    fn set_query_var(&mut self, node_id: u32, palette_idx: i64) {
        let idx = palette_idx.rem_euclid(crate::render_store::QUERY_PALETTE_LEN as i64) as u8;
        self.store.set_query_var(node_id, idx);
    }

    /// Unmark a query-variable node (restores its community colour). No-op if the
    /// node was not marked.
    #[func]
    fn clear_query_var(&mut self, node_id: u32) {
        self.store.clear_query_var(node_id);
    }

    /// Clear every query-variable mark (Clear Query).
    #[func]
    fn clear_query_vars(&mut self) {
        self.store.clear_query_vars();
    }

    /// Turn the directed-cycle overlay on for the server's cyclic node ids
    /// (`GET /api/analytics/cycles`). Cycle members glow, every other node dims.
    #[func]
    fn set_cycle_overlay(&mut self, ids: PackedInt32Array) {
        let ids: Vec<u32> = ids.as_slice().iter().map(|&i| i as u32).collect();
        self.store.set_cycle_overlay(&ids);
    }

    /// Turn the directed-cycle overlay off, restoring every node's own colour.
    #[func]
    fn clear_cycle_overlay(&mut self) {
        self.store.clear_cycle_overlay();
    }

    /// Whether the directed-cycle overlay is on.
    #[func]
    fn cycle_overlay_active(&self) -> bool {
        self.store.cycle_overlay_active()
    }

    /// Whether a node is currently marked as a query variable.
    #[func]
    fn is_query_var(&self, node_id: u32) -> bool {
        self.store.is_query_var(node_id)
    }

    /// Show or hide a node class (Wave 2, Feature 3 — type show/hide filter).
    /// `class_code`: 0 knowledge, 1 ontology, 2 agent, 3 other. A hidden class
    /// drops from the next `build_node_buffer`; its edges then fail the
    /// both-endpoints-drawn test and vanish. Re-show to restore, no reload.
    #[func]
    fn set_type_visible(&mut self, class_code: i64, visible: bool) {
        if (0..4).contains(&class_code) {
            self.store.set_type_visible(class_code as u8, visible);
        }
    }

    /// Estimated current server-clock time in milliseconds (ADR-2034), derived
    /// from the newest action timestamp seen plus locally elapsed time. `None`
    /// until the first action anchors the clock — with no anchor there is no
    /// evidence to expire, so expiry is simply a no-op.
    fn estimated_server_now_ms(&self) -> Option<u32> {
        self.clock_anchor
            .map(|(ts, at)| ts.wrapping_add(at.elapsed().as_millis().min(u32::MAX as u128) as u32))
    }

    /// Additively merge expansion edges into the topology (Wave 2, Feature 1 —
    /// GraphDBViewerWeb additive-merge principle: no rebuild, no re-fit). The
    /// returned nodes are already in the position stream, so this only extends the
    /// edge list: `new_pairs` is `[s0,t0,s1,t1,…]`, `new_types` the parallel
    /// per-edge predicate strings (empty = untyped). Existing edges are untouched
    /// and duplicates (either direction) are skipped, so re-expanding never doubles
    /// edges. Registers the new edges' relation-type styles. Returns the number of
    /// edges actually added — call `get_edges()`/`get_edge_types()` afterwards to
    /// re-rank the draw list. Node positions are never disturbed.
    #[func]
    fn merge_expansion(
        &mut self,
        new_pairs: PackedInt32Array,
        new_types: PackedStringArray,
    ) -> i64 {
        let np = new_pairs.as_slice();
        let n = np.len() / 2;
        let new_types_vec: Vec<String> = (0..n)
            .map(|i| new_types.get(i).map(|g| g.to_string()).unwrap_or_default())
            .collect();
        let new_weights: Vec<f32> = vec![1.0; n];
        let before = self.edges_flat.len();
        let added = crate::render_store::append_new_edges(
            &mut self.edges_flat,
            &mut self.edge_weights,
            &mut self.edge_types,
            np,
            &new_weights,
            &new_types_vec,
        );
        if added > 0 {
            // Register styles for the appended tail only (additive, keeps existing).
            let tail_pairs: Vec<i32> = self.edges_flat[before..].to_vec();
            let tail_codes: Vec<u8> = self.edge_types[before / 2..]
                .iter()
                .map(|t| crate::render_store::edge_style_code(t))
                .collect();
            self.store.merge_edge_styles(&tail_pairs, &tail_codes);
            // Additively bump degree for the newly-attached edges' endpoints so
            // expansion grows node sizes without a full recount.
            self.store.add_degrees(&tail_pairs);
        }
        added as i64
    }
}

#[cfg(not(test))]
impl BinaryProtocolClient {
    // Reject both endpoints before ranking, so hidden edges cannot consume the budget.
    fn draw_class(&self, id: u32) -> Option<u8> {
        if self.hide_filtered && self.store.is_filtered_out(id) {
            return None;
        }
        self.node_class.get(&id).copied()
    }

    /// One volume's candidates for a title, best first: its nodes of a class in `mask` within
    /// `radius` of `center`, the nearest [`crate::title_pick::CANDIDATES`] of them ranked. The
    /// class filter runs before that cap, so another volume's crowd cannot use it up.
    pub fn title_candidates(&self, center: Vector3, radius: f32, mask: i64) -> Vec<u32> {
        let near = nodes_near_in_mask(
            &self.store,
            [center.x, center.y, center.z],
            radius,
            crate::title_pick::CANDIDATES,
            mask,
            |id| self.node_class.get(&id).copied(),
        );
        self.store.rank_label_candidates(&near)
    }

    /// The hot-path store, for the cross-volume link pack ([`crate::link_packer`]).
    pub(crate) fn render_store(&self) -> &crate::render_store::RenderStore {
        &self.store
    }

    /// End what has stopped: an agent with no news of work for 30 s is shown at rest (ADR-2034),
    /// and one that nothing has named for a minute is taken away (ADR-2266).
    fn age_agents(&mut self) {
        if let Some(now) = self.estimated_server_now_ms() {
            self.store
                .expire_stale_agents(now, crate::render_store::AGENT_EVIDENCE_TTL_MS);
        }
        let gone = self.store.retire_silent_agents();
        self.forget_agent_class(&gone);
    }

    fn forget_agent_class(&mut self, ids: &[u32]) {
        for id in ids {
            if self.node_class.get(id) == Some(&2) {
                self.node_class.remove(id);
            }
        }
    }

    fn send_drag(&mut self, msg_type: &str, node_id: u32, position: Option<Vector3>) {
        let Some(tx) = self.outbound.as_ref() else {
            return;
        };
        let pos = position.map(|p| [p.x, p.y, p.z]);
        let frame = drag_frame(&self.store, &mut self.held_pages, msg_type, node_id, pos);
        let _ = tx.send(crate::transport::Outbound::Text(frame));
    }

    fn emit_frame(&mut self, bytes: &[u8]) {
        // Agent-swarm data plane (Pillar 2, P1): a `0x23 AGENT_ACTION` beam frame
        // rides the same binary `/wss` path as position frames. Route it to the
        // agent registry instead of the position decoder. Never a position frame,
        // so return early once handled.
        if bytes.first().copied() == Some(MSG_AGENT_ACTION) {
            if let Some(actions) = decode_agent_action_frame(bytes) {
                if !actions.is_empty() {
                    // ADR-2034: anchor the server clock on the newest timestamp in
                    // this batch so expiry can age evidence without a server clock
                    // of its own. Wrap-safe: only a genuinely newer stamp re-anchors.
                    if let Some(newest) = actions.iter().map(|a| a.timestamp).reduce(|a, b| {
                        if crate::render_store::ts_is_newer(b, a) {
                            b
                        } else {
                            a
                        }
                    }) {
                        let readvance = self
                            .clock_anchor
                            .map(|(ts, _)| crate::render_store::ts_is_newer(newest, ts))
                            .unwrap_or(true);
                        if readvance {
                            self.clock_anchor = Some((newest, Instant::now()));
                        }
                    }
                }
                let now_s = self.created.elapsed().as_secs_f64();
                apply_agent_actions(&mut self.store, &actions, now_s);
                debug!(
                    count = actions.len(),
                    agents = self.store.agent_count(),
                    "ingested 0x23 agent-action frame"
                );
            }
            return;
        }
        // ADR-2018: gate on the V5 broadcast sequence before applying anything.
        // Frames are chunks of the nodes this client does not hold yet (ADR-2141);
        // the first one after a reconnect re-baselines the watermark.
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let (emit_buf, ack): (Vec<NodeUpdate>, Option<Vec<u8>>) =
            match self.freshness.admit_and_ack(bytes, now_ms) {
                Ok((_, Some(updates), ack)) => (updates, ack),
                Ok((verdict, None, _)) => {
                    // Not applied, so not acknowledged: the server rebuilds the chunk after its
                    // ack timeout rather than marking these nodes as held.
                    warn!(?verdict, "dropping stale position frame");
                    return;
                }
                Err(e) => {
                    error!(err = %e, "graph position frame decode failed");
                    return;
                }
            };
        for u in emit_buf {
            // The render store owns positions, colours and sizes and packs them into MultiMesh
            // buffers. No signal per node: at 13k nodes that was 13k emits a frame.
            self.store.upsert(
                u.node_id,
                u.position,
                u.community_id,
                u.anomaly,
                u.centrality,
            );
            self.store.set_cluster(u.node_id, u.cluster_id);
            // Record the node class for the type show/hide filter (Wave 2, Feature
            // 3). Cheap idempotent insert; the kind rides the wire-id flag bits.
            let class = node_class_code(u.kind);
            self.store.set_node_kind(u.node_id, class);
            self.node_class.insert(u.node_id, class);
        }
        // Applied: tell the server, which then builds this client's next chunk (ADR-2141).
        if let (Some(ack), Some(tx)) = (ack, self.outbound.as_ref()) {
            let _ = tx.send(crate::transport::Outbound::Binary(ack));
        }
        if !self.stream_live {
            self.stream_live = true;
            self.base_mut().emit_signal("stream_live", &[]);
        }
    }
}

/// One `link_index::LinkRecord` as the link layer's Dictionary (ADR-2164 D5 shape).
#[cfg(not(test))]
fn link_record_dict(r: &crate::link_index::LinkRecord) -> Dictionary {
    let end = |e: &crate::link_index::Endpoint| {
        let mut d = Dictionary::new();
        d.set("volume", GString::from(e.volume.as_str()));
        d.set("conn", GString::from(e.conn.as_str()));
        d.set("key", GString::from(e.key.as_str()));
        d.set("id", e.id as i64);
        d
    };
    let mut prov = Dictionary::new();
    prov.set("via", GString::from(r.provenance.via.as_str()));
    prov.set("repo", GString::from(r.provenance.repo.as_str()));
    prov.set("path", GString::from(r.provenance.path.as_str()));
    prov.set("line", r.provenance.line as i64);
    match r.provenance.revision {
        Some(v) => prov.set("revision", v as i64),
        None => prov.set("revision", Variant::nil()),
    }
    let mut gens = VariantArray::new();
    gens.push(&r.provenance.generations[0].to_variant());
    gens.push(&r.provenance.generations[1].to_variant());
    prov.set("generations", gens);
    let mut d = Dictionary::new();
    d.set("source", end(&r.source));
    d.set("target", end(&r.target));
    d.set("kind", GString::from(r.kind.as_str()));
    d.set("provenance", prov);
    d
}

#[cfg(not(test))]
fn hull_mesh_dict(d: &mut Dictionary, mesh: &crate::hulls::HullMesh) {
    let verts: PackedVector3Array = mesh
        .vertices
        .iter()
        .map(|v| Vector3::new(v[0], v[1], v[2]))
        .collect();
    let norms: PackedVector3Array = mesh
        .normals
        .iter()
        .map(|v| Vector3::new(v[0], v[1], v[2]))
        .collect();
    let cols: PackedColorArray = mesh
        .colors
        .iter()
        .map(|c| Color::from_rgba(c[0], c[1], c[2], 1.0))
        .collect();
    d.set("changed", true);
    d.set("vertices", verts);
    d.set("normals", norms);
    d.set("colors", cols);
    d.set("hulls", mesh.hull_count() as i64);
    d.set("triangles", mesh.triangle_count() as i64);
    d.set("clusters", mesh.clusters as i64);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a `0x23` batch frame the way the server `encode_agent_actions` does:
    /// `[0x23][u16 count]( [u16 ev_len][source u32|target u32|action u8|ts u32|
    /// duration u16|payload] )*`.
    fn build_agent_action_frame(events: &[(u32, u32, u8, u32, &[u8])]) -> Vec<u8> {
        let mut out = vec![MSG_AGENT_ACTION];
        out.extend_from_slice(&(events.len() as u16).to_le_bytes());
        for (src, tgt, action, ts, payload) in events {
            let mut ev = Vec::new();
            ev.extend_from_slice(&src.to_le_bytes());
            ev.extend_from_slice(&tgt.to_le_bytes());
            ev.push(*action);
            ev.extend_from_slice(&ts.to_le_bytes());
            ev.extend_from_slice(&0u16.to_le_bytes()); // duration_ms
            ev.extend_from_slice(payload);
            out.extend_from_slice(&(ev.len() as u16).to_le_bytes());
            out.extend_from_slice(&ev);
        }
        out
    }

    /// The shared real-agent fixture (ADR-2142 amendment 2026-11-01), written by the
    /// server's `RosterFeed` and the real `encode_agent_actions`: a `task-1` spawn,
    /// keep-alive, done and retirement. The desktop's vitest decodes the same file.
    const REAL_AGENT_FRAMES: &str =
        include_str!("../../../tests/fixtures/agents/real-agent-frames.v1.json");

    fn fixture_frame(name: &str) -> (u32, Vec<AgentAction>) {
        let doc: serde_json::Value = serde_json::from_str(REAL_AGENT_FRAMES).unwrap();
        let wire = doc["wireId"].as_u64().unwrap() as u32;
        let frame = doc["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap();
        let hex = frame["hex"].as_str().unwrap();
        let mut bytes = vec![MSG_AGENT_ACTION];
        for i in (0..hex.len()).step_by(2) {
            bytes.push(u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
        }
        (
            wire,
            decode_agent_action_frame(&bytes).expect("a 0x23 frame"),
        )
    }

    #[test]
    fn a_real_roster_agent_is_embodied_on_the_registry_path_and_retired() {
        use crate::render_store::{RenderStore, AGENT_DONE, AGENT_WORKING};
        let mut store = RenderStore::new();

        let (wire, spawn) = fixture_frame("spawn");
        assert_eq!(spawn.len(), 1);
        assert_eq!(spawn[0].state.as_deref(), Some("working"));
        apply_agent_actions(&mut store, &spawn, 0.0);
        let rec = store
            .agent_rec(wire)
            .expect("the real agent is a registry agent");
        assert_eq!(rec.status, AGENT_WORKING);
        assert_eq!(store.label_of(wire & NODE_ID_MASK), "agent task-1");
        assert_eq!(store.agent_count(), 1);

        // The keep-alive names the same id: one agent, not two.
        let (_, keep) = fixture_frame("keepalive");
        assert_eq!(keep[0].source_agent_id, wire);
        apply_agent_actions(&mut store, &keep, 5.0);
        assert_eq!(store.agent_count(), 1);

        let (_, done) = fixture_frame("done");
        apply_agent_actions(&mut store, &done, 6.0);
        assert_eq!(store.agent_rec(wire).unwrap().status, AGENT_DONE);

        let (_, retired) = fixture_frame("retired");
        apply_agent_actions(&mut store, &retired, 7.0);
        assert!(
            store.agent_rec(wire).is_none(),
            "retirement removes the record"
        );
        assert_eq!(store.agent_count(), 0);
    }

    /// F2: a done real agent stays while the server's keep-alives name it, however long the
    /// clock runs and however many expiry passes see it; the `retired` frame (the roster
    /// departure) removes it at once.
    #[test]
    fn a_done_real_agent_is_held_until_a_retired_frame() {
        use crate::render_store::{RenderStore, AGENT_DONE, AGENT_EVIDENCE_TTL_MS};
        let mut store = RenderStore::new();
        let (wire, spawn) = fixture_frame("spawn");
        apply_agent_actions(&mut store, &spawn, 0.0);
        let (_, done) = fixture_frame("done");
        apply_agent_actions(&mut store, &done, 6.0);
        assert_eq!(store.agent_rec(wire).unwrap().status, AGENT_DONE);
        for pass in 1..=720u32 {
            let now_ms = 7_000 + pass * 5_000; // an hour of 5 s steps
            store.set_clock_ms(f64::from(now_ms));
            apply_agent_actions(&mut store, &done, f64::from(now_ms) / 1000.0);
            store.expire_stale_agents(now_ms, AGENT_EVIDENCE_TTL_MS);
            store.retire_silent_agents();
            assert_eq!(
                store.agent_rec(wire).map(|r| r.status),
                Some(AGENT_DONE),
                "pass {pass}: still held"
            );
        }
        let (_, retired) = fixture_frame("retired");
        apply_agent_actions(&mut store, &retired, 4000.0);
        assert!(store.agent_rec(wire).is_none());
    }

    #[test]
    fn a_state_frame_is_presence_not_work() {
        use crate::render_store::RenderStore;
        let mut store = RenderStore::new();
        store.set_clock_ms(1_000.0);
        let state = br#"{"intent":"agent task-9","name":"agent task-9","state":"working"}"#;
        let frame = build_agent_action_frame(&[(0x8200_0009, 42, 0, 1_000, state)]);
        let actions = decode_agent_action_frame(&frame).unwrap();
        apply_agent_actions(&mut store, &actions, 0.0);
        assert_eq!(store.agent_rec(0x8200_0009).unwrap().target_node_id, 42);
        assert_eq!(
            store.heat_of(42),
            0.0,
            "a state frame adds no attention heat"
        );
        // An ordinary action on the same node does heat it.
        let work = build_agent_action_frame(&[(0x8200_0009, 42, 1, 1_001, b"")]);
        apply_agent_actions(&mut store, &decode_agent_action_frame(&work).unwrap(), 0.1);
        assert!(store.heat_of(42) > 0.0);
    }

    /// The frames as `RosterFeed::heard_event` writes them.
    #[test]
    fn a_keep_alive_that_says_quiet_shows_the_agent_as_silent_and_an_action_wakes_it() {
        use crate::render_store::{RenderStore, AGENT_NO_WORD, AGENT_WORKING};
        let mut store = RenderStore::new();
        store.set_clock_ms(9_000_000.0);
        let mut send = |ts: u32, payload: &[u8]| {
            let frame = build_agent_action_frame(&[(0x8000_0007, 42, 0, ts, payload)]);
            apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            let rec = store.agent_rec(7).unwrap();
            (rec.status, rec.target_node_id, store.agent_line(7))
        };
        let quiet = br#"{"intent":"Which gate?","quiet_s":725,"state":"working"}"#;
        let silent = (AGENT_NO_WORD, 42, "no word for 12 min".to_owned());
        assert_eq!(send(1_000, quiet), silent, "a headset that has just joined");
        let act = br#"{"intent":"Gate 3"}"#;
        let at_work = (AGENT_WORKING, 42, "Gate 3".to_owned());
        assert_eq!(send(2_000, act), at_work);
        assert_eq!(
            send(1_500, quiet),
            at_work,
            "an older frame changes nothing"
        );
        let alive = br#"{"intent":"Gate 3","state":"working"}"#;
        assert_eq!(send(3_000, alive), at_work);
    }

    /// Its own word first, then the keep-alives as `RosterFeed::heard_event` writes them.
    #[test]
    fn a_blocked_agent_stays_blocked_through_the_keep_alives_until_it_acts() {
        use crate::render_store::{RenderStore, AGENT_BLOCKED, AGENT_WORKING};
        let mut store = RenderStore::new();
        let mut send = |id: u32, ts: u32, payload: &[u8]| {
            let frame = build_agent_action_frame(&[(id, 42, 0, ts, payload)]);
            apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            (store.agent_rec(id).unwrap().status, store.agent_line(id))
        };
        let asks = br#"{"intent":"Which gate?","state":"blocked"}"#;
        let alive = br#"{"blocked":true,"name":"coder 1","state":"working"}"#;
        let waits = (AGENT_BLOCKED, "Which gate?".to_owned());
        assert_eq!(send(7, 1_000, asks), waits);
        assert_eq!(send(7, 6_000, alive), waits);
        assert_eq!(send(7, 7_000, br#"{"intent":"Gate 3"}"#).0, AGENT_WORKING);
        let joined_late = (AGENT_BLOCKED, "blocked".to_owned());
        assert_eq!(send(8, 6_000, alive), joined_late);
    }

    /// The keep-alives of an agent on a roster have its name as their `intent`, as
    /// `RosterFeed::state_event` writes them.
    #[test]
    fn a_roster_agents_question_stays_until_it_goes_on_and_goes_with_its_page() {
        use crate::render_store::{RenderStore, AGENT_BLOCKED, AGENT_WORKING};
        let asks = br#"{"intent":"Which gate?","state":"blocked","taskId":"t"}"#;
        let alive = br#"{"blocked":true,"intent":"coder 1","name":"coder 1","state":"working"}"#;
        let at_work = br#"{"intent":"coder 1","name":"coder 1","state":"working"}"#;
        let waits = |line: &str| (AGENT_BLOCKED, line.to_owned());
        let run = |frames: &[(u32, &[u8])]| {
            let mut store = RenderStore::new();
            for (i, &(page, payload)) in frames.iter().enumerate() {
                let ts = 1_000 + i as u32;
                let frame = build_agent_action_frame(&[(7, page, 0, ts, payload)]);
                apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            }
            (store.agent_rec(7).unwrap().status, store.agent_line(7))
        };
        assert_eq!(
            run(&[(42, asks), (42, alive), (42, alive)]),
            waits("Which gate?")
        );
        // A frame without a page does not move the agent.
        assert_eq!(run(&[(42, asks), (0, alive)]), waits("Which gate?"));
        let new = br#"{"intent":"Or no gate?","state":"blocked"}"#;
        assert_eq!(
            run(&[(42, asks), (42, alive), (42, new)]),
            waits("Or no gate?")
        );
        assert_eq!(
            run(&[(42, asks), (43, alive)]),
            waits("blocked"),
            "another page"
        );
        assert_eq!(
            run(&[(42, asks), (42, b"")]),
            (AGENT_WORKING, String::new())
        );
        assert_eq!(
            run(&[(42, asks), (42, at_work)]),
            (AGENT_WORKING, "coder 1".to_owned())
        );
        // Its roster calls it blocked, and nobody has heard why.
        assert_eq!(run(&[(42, alive)]), waits("blocked"));
        assert_eq!(run(&[(42, at_work), (42, alive)]), waits("blocked"));
    }

    // A gap clears the agent's status and target. The words it said still belong to their page.
    #[test]
    fn a_question_does_not_come_back_at_another_page_after_a_silence() {
        use crate::render_store::{RenderStore, AGENT_BLOCKED, AGENT_IDLE, AGENT_WORKING};
        let asks = br#"{"intent":"Which gate?","state":"blocked","taskId":"t"}"#;
        let reads = br#"{"intent":"Reading","state":"working"}"#;
        let alive = br#"{"blocked":true,"intent":"coder 1","name":"coder 1","state":"working"}"#;
        let run = |first: &[u8], after: &[(u32, &[u8])]| {
            let mut store = RenderStore::new();
            let tell = |store: &mut RenderStore, page, ts, payload: &[u8]| {
                let frame = build_agent_action_frame(&[(7, page, 0, ts, payload)]);
                apply_agent_actions(store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            };
            tell(&mut store, 42, 1_000, first);
            assert_eq!(store.expire_stale_agents(62_000, 30_000), 1);
            assert_eq!(store.agent_rec(7).unwrap().status, AGENT_IDLE);
            for (i, &(page, payload)) in after.iter().enumerate() {
                tell(&mut store, page, 62_000 + i as u32, payload);
            }
            (store.agent_rec(7).unwrap().status, store.agent_line(7))
        };
        let blocked = |line: &str| (AGENT_BLOCKED, line.to_owned());
        assert_eq!(run(asks, &[(43, alive)]), blocked("blocked"));
        assert_eq!(run(asks, &[(43, alive), (42, alive)]), blocked("blocked"));
        assert_eq!(run(asks, &[(42, alive)]), blocked("Which gate?"));
        assert_eq!(
            run(asks, &[(0, alive), (43, alive)]),
            blocked("blocked"),
            "a frame without a page in between"
        );
        assert_eq!(run(asks, &[(43, b"")]), (AGENT_WORKING, String::new()));
        assert_eq!(run(reads, &[(43, alive)]), blocked("blocked"));
    }

    /// Whose words a question is, and at which page, however the agent came to say them.
    #[test]
    fn a_question_is_kept_with_its_page_whichever_frame_brought_it() {
        use crate::render_store::{RenderStore, AGENT_BLOCKED, AGENT_WORKING};
        let asks = br#"{"intent":"Which gate?","state":"blocked","taskId":"t"}"#;
        let says = br#"{"intent":"Which gate?"}"#;
        let empty = br#"{"name":"coder 1","state":"working"}"#;
        let alive = br#"{"blocked":true,"intent":"coder 1","name":"coder 1","state":"working"}"#;
        let run = |told: &[(u32, &[u8])]| {
            let mut store = RenderStore::new();
            for (i, &(page, payload)) in told.iter().enumerate() {
                let frame = build_agent_action_frame(&[(7, page, 0, 1_000 + i as u32, payload)]);
                apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            }
            (store.agent_rec(7).unwrap().status, store.agent_line(7))
        };
        let blocked = |line: &str| (AGENT_BLOCKED, line.to_owned());
        assert_eq!(
            run(&[(42, says), (42, alive)]),
            blocked("Which gate?"),
            "said with an action"
        );
        assert_eq!(run(&[(42, says), (43, alive)]), blocked("blocked"));
        assert_eq!(
            run(&[(42, b""), (0, asks), (42, alive)]),
            blocked("Which gate?"),
            "asked without a page: it is about the one the agent is at"
        );
        assert_eq!(
            run(&[(42, asks), (42, says), (42, empty)]),
            (AGENT_WORKING, "Which gate?".to_owned()),
            "an action ends the wait, so what it says is no question and stays"
        );
        assert_eq!(
            run(&[(42, says), (42, alive), (42, empty)]),
            (AGENT_WORKING, String::new()),
            "a keep-alive that says blocked begins a wait, and going on ends the question"
        );
    }

    /// Review: whatever a frame claims as `quiet_s`, nothing breaks and only a `working`
    /// state frame can be shown as silent.
    #[test]
    fn an_odd_quiet_s_does_no_harm() {
        use crate::render_store::{RenderStore, AGENT_DONE, AGENT_NO_WORD, AGENT_WORKING};
        for (quiet, status) in [
            ("-5", AGENT_WORKING),
            ("1.5", AGENT_WORKING),
            ("\"60\"", AGENT_WORKING),
            ("null", AGENT_WORKING),
            ("[60]", AGENT_WORKING),
            ("1e400", AGENT_WORKING),
            ("0", AGENT_WORKING),
            ("4294967296", AGENT_NO_WORD),
            ("18446744073709551615", AGENT_NO_WORD),
            ("99999999999999999999999", AGENT_WORKING),
        ] {
            let mut store = RenderStore::new();
            store.set_clock_ms(1_000.0);
            let payload = format!(r#"{{"state":"working","quiet_s":{quiet}}}"#);
            let frame = build_agent_action_frame(&[(0x8000_0007, 42, 0, 1, payload.as_bytes())]);
            apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
            // A payload no JSON reader takes is a bare action: the agent is at work.
            assert_eq!(store.agent_rec(7).unwrap().status, status, "{quiet}");
            if status == AGENT_NO_WORD {
                assert_eq!(store.agent_line(7), "no word for over an hour");
            }
        }
        let mut store = RenderStore::new();
        let payload = br#"{"state":"done","quiet_s":600}"#;
        let frame = build_agent_action_frame(&[(0x8000_0007, 42, 0, 1, payload)]);
        apply_agent_actions(&mut store, &decode_agent_action_frame(&frame).unwrap(), 0.0);
        assert_eq!(store.agent_rec(7).unwrap().status, AGENT_DONE);
    }

    #[test]
    fn decodes_agent_action_batch_with_flag_and_intent() {
        let payload = br#"{"intent":"reading node"}"#;
        let frame = build_agent_action_frame(&[
            (0x8000_0005, 42, 0, 1234, payload), // agent-flagged source
            (0x8000_0006, 7, 1, 5678, b""),      // no payload
        ]);
        let actions = decode_agent_action_frame(&frame).expect("is a 0x23 frame");
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].source_agent_id, 0x8000_0005);
        assert_eq!(actions[0].target_node_id, 42);
        assert_eq!(actions[0].action_type, 0);
        assert_eq!(actions[0].timestamp, 1234);
        assert_eq!(actions[0].task, "reading node");
        assert_eq!(actions[1].target_node_id, 7);
        assert_eq!(actions[1].task, "");
    }

    #[test]
    fn agent_action_frame_rejects_non_0x23_and_survives_truncation() {
        // Wrong leading byte ⇒ not an agent-action frame.
        assert_eq!(decode_agent_action_frame(&[PROTOCOL_V3, 0, 0]), None);
        // Count says 3 but bytes run out mid-event: parse stops, no panic.
        let mut frame = build_agent_action_frame(&[(1, 2, 0, 0, b"")]);
        frame[1] = 3; // lie about the count
        let actions = decode_agent_action_frame(&frame).expect("still a 0x23 frame");
        assert_eq!(actions.len(), 1); // only the one real event decoded
                                      // Header-only frame ⇒ empty list, not an error.
        assert_eq!(decode_agent_action_frame(&[MSG_AGENT_ACTION]), Some(vec![]));
    }

    #[test]
    fn extract_action_task_handles_json_bare_and_garbage() {
        assert_eq!(extract_action_task(br#"{"intent":"x"}"#), "x");
        assert_eq!(extract_action_task(br#""bare string""#), "bare string");
        assert_eq!(extract_action_task(b"plain text"), "plain text");
        assert_eq!(extract_action_task(br#"{"other":1}"#), ""); // object w/o intent
        assert_eq!(extract_action_task(b""), "");
        assert_eq!(extract_action_task(&[0xff, 0xfe]), ""); // invalid utf-8
    }

    #[test]
    fn registry_records_action_masks_flag_and_derives_working() {
        use crate::render_store::{RenderStore, AGENT_BLOCKED, AGENT_DONE, AGENT_WORKING};
        let mut store = RenderStore::new();
        store.record_agent_action(0x8000_0005, 0x4000_002A, 2, 999, "building");
        assert_eq!(store.agent_count(), 1);
        assert_eq!(store.agent_actions_total(), 1);
        // Source flag masked to node-id space for the key; target masked too.
        let rec = store.agent_rec(5).expect("agent keyed by masked id");
        assert_eq!(rec.status, AGENT_WORKING);
        assert_eq!(rec.target_node_id, 0x4000_002A & NODE_ID_MASK);
        assert_eq!(rec.task, "building");
        // JSON state refines status; empty task must not blank the existing line.
        store.set_agent_state(5, "done", "");
        let rec = store.agent_rec(5).unwrap();
        assert_eq!(rec.status, AGENT_DONE);
        assert_eq!(rec.task, "building");
        // A later action flips it back to working and updates the target.
        store.record_agent_action(5, 8, 0, 1000, "");
        assert_eq!(store.agent_rec(5).unwrap().status, AGENT_WORKING);
        // Unknown status string ⇒ idle; error ⇒ blocked.
        store.set_agent_state(5, "error", "stuck");
        assert_eq!(store.agent_rec(5).unwrap().status, AGENT_BLOCKED);
    }

    fn build_frame(records: &[(u32, [f32; 3], [f32; 3])]) -> Vec<u8> {
        let mut out = vec![PROTOCOL_V3];
        for (id, pos, vel) in records {
            out.extend_from_slice(&id.to_le_bytes());
            for v in pos {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for v in vel {
                out.extend_from_slice(&v.to_le_bytes());
            }
            // sssp_dist, sssp_parent, cluster_id, anomaly, community, centrality
            out.extend_from_slice(&f32::INFINITY.to_le_bytes());
            out.extend_from_slice(&(-1i32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0f32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0f32.to_le_bytes());
        }
        out
    }

    #[test]
    fn record_is_52_bytes() {
        let frame = build_frame(&[(1, [0.0; 3], [0.0; 3])]);
        assert_eq!(frame.len(), HEADER_BYTES + NODE_RECORD_BYTES);
    }

    #[test]
    fn decodes_single_node_record() {
        let frame = build_frame(&[(7, [1.0, 2.0, 3.0], [0.1, 0.2, 0.3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].node_id, 7);
        assert_eq!(decoded[0].kind, NodeKind::Plain);
        assert_eq!(decoded[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(decoded[0].velocity, [0.1, 0.2, 0.3]);
    }

    #[test]
    fn strips_agent_flag_from_node_id() {
        let frame = build_frame(&[(AGENT_NODE_FLAG | 42, [0.0; 3], [0.0; 3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded[0].node_id, 42);
        assert_eq!(decoded[0].kind, NodeKind::Agent);
    }

    #[test]
    fn strips_knowledge_flag_from_node_id() {
        let frame = build_frame(&[(KNOWLEDGE_NODE_FLAG | 99, [0.0; 3], [0.0; 3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded[0].node_id, 99);
        assert_eq!(decoded[0].kind, NodeKind::Knowledge);
    }

    #[test]
    fn classifies_ontology_subtypes() {
        for (flag, want) in [
            (ONTOLOGY_CLASS_FLAG, NodeKind::OntologyClass),
            (ONTOLOGY_INDIVIDUAL_FLAG, NodeKind::OntologyIndividual),
            (ONTOLOGY_PROPERTY_FLAG, NodeKind::OntologyProperty),
        ] {
            let frame = build_frame(&[(flag | 5, [0.0; 3], [0.0; 3])]);
            let decoded = decode_position_frame(&frame).unwrap();
            assert_eq!(decoded[0].node_id, 5);
            assert_eq!(decoded[0].kind, want);
        }
    }

    #[test]
    fn decodes_v5_frame_by_skipping_broadcast_seq() {
        // Take a valid single-record V3 frame and rewrap it as V5.
        let v3 = build_frame(&[(7, [1.0, 2.0, 3.0], [0.1, 0.2, 0.3])]);
        let mut v5 = vec![PROTOCOL_V5];
        v5.extend_from_slice(&42u64.to_le_bytes());
        v5.extend_from_slice(&v3[HEADER_BYTES..]);
        let v3_decoded = decode_position_frame(&v3).unwrap();
        let v5_decoded = decode_position_frame(&v5).unwrap();
        assert_eq!(v3_decoded.len(), v5_decoded.len());
        assert_eq!(v3_decoded[0].node_id, v5_decoded[0].node_id);
    }

    #[test]
    fn rejects_truncated_v5_header() {
        let frame = vec![PROTOCOL_V5, 1, 2, 3];
        assert!(matches!(
            decode_position_frame(&frame),
            Err(DecodeError::TooShort { .. })
        ));
    }

    #[test]
    fn rejects_bad_version() {
        let frame = vec![0x99, 0, 0, 0];
        assert!(matches!(
            decode_position_frame(&frame),
            Err(DecodeError::BadVersion { .. })
        ));
    }

    #[test]
    fn rejects_misaligned_payload() {
        let mut frame = vec![PROTOCOL_V3];
        frame.extend_from_slice(&[0u8; 51]);
        assert!(matches!(
            decode_position_frame(&frame),
            Err(DecodeError::Misaligned { .. })
        ));
    }

    #[test]
    fn rejects_too_short_for_header() {
        assert!(matches!(
            decode_position_frame(&[]),
            Err(DecodeError::TooShort { .. })
        ));
    }

    #[test]
    fn drops_record_with_nan_position() {
        let frame = build_frame(&[
            (1, [f32::NAN, 0.0, 0.0], [0.0; 3]),
            (2, [1.0, 2.0, 3.0], [0.0; 3]),
        ]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1, "NaN record must be dropped");
        assert_eq!(decoded[0].node_id, 2);
    }

    #[test]
    fn drops_record_with_infinite_velocity() {
        let frame = build_frame(&[(1, [0.0; 3], [f32::INFINITY, 0.0, 0.0])]);
        assert!(decode_position_frame(&frame).unwrap().is_empty());
    }

    #[test]
    fn drops_record_beyond_world_limit() {
        let frame = build_frame(&[(1, [WORLD_LIMIT_M * 2.0, 0.0, 0.0], [0.0; 3])]);
        assert!(decode_position_frame(&frame).unwrap().is_empty());
    }

    #[test]
    fn preserves_legitimate_outlier_positions() {
        // Layout overshoot beyond the physics volume is legitimate; clamping it
        // used to collapse outliers onto the bounds cube (rendered as an edge
        // fan converging on the clamped face).
        let frame = build_frame(&[(1, [900.0, -9000.0, 0.0], [0.0; 3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].position[0], 900.0);
        assert_eq!(decoded[0].position[1], -9000.0);
    }

    #[test]
    fn neutralises_nonfinite_analytics_tail() {
        // build_frame writes sssp_distance = +Inf; sanitize must zero it, not drop.
        let frame = build_frame(&[(1, [0.0; 3], [0.0; 3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].sssp_distance, 0.0);
    }

    #[test]
    fn decodes_multi_node_frame() {
        let records = [
            (1u32, [1.0f32, 2.0, 3.0], [0.1f32, 0.2, 0.3]),
            (2, [4.0, 5.0, 6.0], [0.4, 0.5, 0.6]),
            (3, [7.0, 8.0, 9.0], [0.7, 0.8, 0.9]),
        ];
        let frame = build_frame(&records);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 3);
        for (i, (id, pos, vel)) in records.iter().enumerate() {
            assert_eq!(decoded[i].node_id, *id);
            assert_eq!(decoded[i].position, *pos);
            assert_eq!(decoded[i].velocity, *vel);
        }
    }

    #[test]
    fn zero_node_frame_is_valid() {
        let frame = vec![PROTOCOL_V3];
        let decoded = decode_position_frame(&frame).unwrap();
        assert!(decoded.is_empty());
    }

    #[test]
    fn frame_version_returns_first_byte() {
        assert_eq!(frame_version(&[PROTOCOL_V3, 0x00, 0x01]), Some(PROTOCOL_V3));
        assert_eq!(frame_version(&[0x04]), Some(0x04));
        assert_eq!(frame_version(&[]), None);
    }

    #[test]
    fn parse_preserves_negative_values() {
        let frame = build_frame(&[(42, [-1.5, -2.5, -3.5], [-0.1, -0.2, -0.3])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].node_id, 42);
        assert_eq!(decoded[0].position, [-1.5, -2.5, -3.5]);
        assert_eq!(decoded[0].velocity, [-0.1, -0.2, -0.3]);
    }

    #[test]
    fn max_node_id_within_mask() {
        let frame = build_frame(&[(NODE_ID_MASK, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0])]);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].node_id, NODE_ID_MASK);
    }

    fn build_record_with_tail(
        id: u32,
        sssp_distance: f32,
        sssp_parent: i32,
        cluster_id: u32,
        anomaly: f32,
        community_id: u32,
        centrality: f32,
    ) -> Vec<u8> {
        let mut out = vec![PROTOCOL_V3];
        out.extend_from_slice(&id.to_le_bytes());
        for v in [1.0f32, 2.0, 3.0, 0.1, 0.2, 0.3] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&sssp_distance.to_le_bytes());
        out.extend_from_slice(&sssp_parent.to_le_bytes());
        out.extend_from_slice(&cluster_id.to_le_bytes());
        out.extend_from_slice(&anomaly.to_le_bytes());
        out.extend_from_slice(&community_id.to_le_bytes());
        out.extend_from_slice(&centrality.to_le_bytes());
        out
    }

    #[test]
    fn analytics_tail_is_decoded() {
        let frame = build_record_with_tail(42, 7.5, 41, 9, 0.25, 314, 0.875);
        let decoded = decode_position_frame(&frame).unwrap();
        assert_eq!(decoded.len(), 1);
        let u = decoded[0];
        assert_eq!(u.sssp_distance, 7.5);
        assert_eq!(u.sssp_parent, 41);
        assert_eq!(u.cluster_id, 9);
        assert_eq!(u.anomaly, 0.25);
        assert_eq!(u.community_id, 314);
        assert_eq!(u.centrality, 0.875);
    }

    /// Fixture frames: two knowledge nodes, one ontology class, one agent, one plain node, all
    /// decoded through the real V3 decoder so the class codes come from the wire flags.
    type ClassStore = (Vec<u32>, std::collections::HashMap<u32, (u8, [f32; 3])>);

    fn fixture_class_store() -> ClassStore {
        let frame = build_frame(&[
            (1 | KNOWLEDGE_NODE_FLAG, [0.0, 0.0, 0.0], [0.0; 3]),
            (2 | KNOWLEDGE_NODE_FLAG, [4.0, -2.0, 1.0], [0.0; 3]),
            (3 | ONTOLOGY_CLASS_FLAG, [10.0, 10.0, 10.0], [0.0; 3]),
            (4 | AGENT_NODE_FLAG, [-50.0, 0.0, 0.0], [0.0; 3]),
            (5, [7.0, 8.0, 9.0], [0.0; 3]),
        ]);
        let updates = decode_position_frame(&frame).unwrap();
        let ids = updates.iter().map(|u| u.node_id).collect();
        let map = updates
            .iter()
            .map(|u| (u.node_id, (node_class_code(u.kind), u.position)))
            .collect();
        (ids, map)
    }

    #[test]
    fn nodes_near_in_mask_is_not_starved_by_a_nearer_class() {
        use crate::render_store::RenderStore;
        let mut store = RenderStore::new();
        // 100 ontology nodes (class 1) crowd the eye; two knowledge nodes sit behind.
        for id in 0..100u32 {
            store.upsert(id, [0.01 * id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        store.upsert(200, [3.0, 0.0, 0.0], 0, 0.0, 0.0);
        store.upsert(201, [2.0, 0.0, 0.0], 0, 0.0, 0.0);
        let class_of = |id: u32| match id {
            0..=99 => Some(1),
            200 | 201 => Some(0),
            _ => None,
        };
        let near = |mask, max| nodes_near_in_mask(&store, [0.0; 3], 5.0, max, mask, class_of);
        assert_eq!(
            near(0b0001, 64),
            vec![201, 200],
            "nearest first, own class only"
        );
        assert_eq!(near(0b0001, 1), vec![201], "the cap still holds");
        assert_eq!(near(0b0010, 64).len(), 64);
        assert!(near(0, 64).is_empty());
        // Unmasked, the same query never reaches them: the fault this guards.
        assert!(store
            .nodes_near([0.0; 3], 5.0, 64)
            .iter()
            .all(|&id| id < 100));
    }

    #[test]
    fn node_ids_for_mask_selects_only_the_masked_classes() {
        let (ids, map) = fixture_class_store();
        let class_of = |id: u32| map.get(&id).map(|e| e.0);
        assert_eq!(ids_for_class_mask(&ids, 0b0001, class_of), vec![1, 2]);
        assert_eq!(ids_for_class_mask(&ids, 0b0010, class_of), vec![3]);
        assert_eq!(ids_for_class_mask(&ids, 0b1000, class_of), vec![5]);
        assert_eq!(ids_for_class_mask(&ids, 0b0011, class_of), vec![1, 2, 3]);
        assert!(ids_for_class_mask(&ids, 0, class_of).is_empty());
        assert!(ids_for_class_mask(&ids, -1, class_of).is_empty());
        // An id with no recorded class is never selected.
        assert_eq!(ids_for_class_mask(&[1, 99], 0b1111, class_of), vec![1]);
    }

    #[test]
    fn neighbours_are_direct_unique_and_capped() {
        let flat = [1, 2, 3, 1, 1, 2, 4, 5, 1, 1, 6, 1];
        assert_eq!(neighbours_in(&flat, 1, 64), vec![2, 3, 6]);
        assert_eq!(neighbours_in(&flat, 1, 2), vec![2, 3]);
        assert!(neighbours_in(&flat, 9, 64).is_empty());
        assert!(neighbours_in(&flat, -1, 64).is_empty());
    }

    #[test]
    fn edge_count_for_mask_counts_what_the_capped_list_would_draw() {
        let (_, map) = fixture_class_store();
        let class_of = |id: u32| map.get(&id).map(|e| e.0);
        let flat = [1, 2, 1, 3, 3, 3, 2, 1, 5, 5, 9, 1];
        let w = [0.5, 9.0, 1.0, 2.0, 1.0, 1.0];
        for mask in [0b0001, 0b0010, 0b0011, 0b1000, 0] {
            assert_eq!(
                edge_count_for_class_mask(&flat, mask, class_of),
                edges_for_class_mask(&flat, &w, mask, usize::MAX, class_of).len() / 2
            );
        }
    }

    #[test]
    fn edges_for_mask_keeps_only_intra_volume_edges_heaviest_first() {
        let (_, map) = fixture_class_store();
        let class_of = |id: u32| map.get(&id).map(|e| e.0);
        // 1,2 knowledge; 3 ontology; 4 agent; 5 plain.
        let flat = [1, 2, 1, 3, 3, 3, 2, 1, 5, 5, 9, 1];
        let w = [0.5, 9.0, 1.0, 2.0, 1.0, 1.0];
        assert_eq!(
            edges_for_class_mask(&flat, &w, 0b0001, 10, class_of),
            vec![2, 1, 1, 2]
        );
        assert_eq!(
            edges_for_class_mask(&flat, &w, 0b0001, 1, class_of),
            vec![2, 1],
            "capped, heaviest kept"
        );
        assert_eq!(
            edges_for_class_mask(&flat, &w, 0b0010, 10, class_of),
            vec![3, 3]
        );
        assert_eq!(
            edges_for_class_mask(&flat, &w, 0b0011, 10, class_of),
            vec![1, 3, 2, 1, 3, 3, 1, 2]
        );
        assert_eq!(
            edges_for_class_mask(&flat, &w, 0b1000, 10, class_of),
            vec![5, 5]
        );
        assert!(edges_for_class_mask(&flat, &w, 0, 10, class_of).is_empty());
        // Missing weights default to 1.0, ties keep wire order.
        assert_eq!(
            edges_for_class_mask(&flat, &[], 0b0011, 10, class_of),
            vec![1, 2, 1, 3, 3, 3, 2, 1]
        );
    }

    #[test]
    fn topology_fills_iris_ontology_refs_and_both_link_tables() {
        let text = r#"{"type":"initialGraphLoad","edges":[],"nodes":[
            {"id":1,"label":"BM25","node_type":"ontology_node","metadata":{"class_iri":"urn:ngm:class:bm25"}},
            {"id":2,"label":"BM25 page","metadata":{"page_iri":"urn:visionflow:page:bm25","class_iri":"urn:ngm:class:bm25"}},
            {"id":3,"label":"other","owl_class_iri":"urn:ngm:class:rank"},
            {"id":10,"metadata_id":"src_rank","label":"rank.rs","node_type":"file",
             "metadata":{"source_file":"src/rank.rs","repo":"demo","revision":42,"ontology_refs":"urn:ngm:class:bm25#L12 junk urn:ngm:class:rank#L30"}},
            {"id":11,"metadata_id":"src_rank::score","label":"score","node_type":"function",
             "metadata":{"source_file":"src/rank.rs","ontology_refs":"urn:ngm:class:bm25#L12"}},
            {"id":12,"metadata_id":"plain","label":"plain","node_type":"file","metadata":{"source_file":"src/x.rs"}}
        ]}"#;
        let (_, metas) = parse_initial_graph(text).unwrap();
        let by_id = |id: u32| metas.iter().find(|m| m.id == id).unwrap();
        assert_eq!(by_id(1).iris, vec!["urn:ngm:class:bm25".to_string()]);
        assert_eq!(by_id(3).iris, vec!["urn:ngm:class:rank".to_string()]);
        assert_eq!(
            by_id(10).ontology_refs,
            "urn:ngm:class:bm25#L12 junk urn:ngm:class:rank#L30"
        );
        assert_eq!(by_id(10).source_file, "src/rank.rs");
        assert_eq!(by_id(10).source_repo, "demo");
        assert_eq!(by_id(10).source_revision, Some(42));
        let t = iri_table_from_metas(&metas);
        assert_eq!(t["urn:ngm:class:bm25"], vec![1, 2], "one IRI on two nodes");
        assert_eq!(t["urn:ngm:class:rank"], vec![3]);
        assert!(t.contains_key("urn:visionflow:page:bm25"));
        let code = code_refs_from_metas(&metas);
        assert_eq!(
            code.len(),
            2,
            "only annotated code nodes; the plain file has none"
        );
        let file = code.iter().find(|c| c.id == 10).unwrap();
        assert!(file.is_file);
        assert_eq!(file.key, "src_rank");
        assert_eq!(file.path, "src/rank.rs");
        assert_eq!(
            file.refs,
            vec![
                ("urn:ngm:class:bm25".to_string(), 12),
                ("urn:ngm:class:rank".to_string(), 30)
            ],
            "malformed token skipped"
        );
        assert!(!code.iter().find(|c| c.id == 11).unwrap().is_file);
        // End to end through D's join: the symbol beats the file's roll-up on (iri, path, line).
        let res = crate::link_index::join(&code, 4, &t, 9, |id| if id == 1 { 1 } else { 0 });
        let bm25: Vec<_> = res
            .records
            .iter()
            .filter(|r| r.target.key == "urn:ngm:class:bm25")
            .collect();
        assert_eq!(bm25.len(), 2, "one record per target node");
        assert!(
            bm25.iter().all(|r| r.source.id == 11),
            "symbol wins over file"
        );
        assert_eq!(
            bm25.iter()
                .find(|r| r.target.id == 1)
                .unwrap()
                .target
                .volume,
            "ontology"
        );
        assert_eq!(bm25[0].provenance.generations, [4, 9]);
    }

    #[test]
    fn render_aabb_ids_is_full_extent_and_honours_exclusion() {
        let (_, map) = fixture_class_store();
        let pos = |id: u32| map.get(&id).map(|e| e.1);
        assert_eq!(
            full_aabb_of(&[1, 2], &[], pos),
            Some([0.0, -2.0, 0.0, 4.0, 0.0, 1.0])
        );
        // Full extent: the far outlier is inside, not trimmed as a percentile box would.
        assert_eq!(
            full_aabb_of(&[1, 2, 3], &[], pos),
            Some([0.0, -2.0, 0.0, 10.0, 10.0, 10.0])
        );
        // The grabbed node is excluded.
        assert_eq!(
            full_aabb_of(&[1, 2, 3], &[3], pos),
            Some([0.0, -2.0, 0.0, 4.0, 0.0, 1.0])
        );
        // Unknown and negative ids are skipped; nothing left ⇒ None.
        assert_eq!(
            full_aabb_of(&[2, 77, -4], &[], pos),
            Some([4.0, -2.0, 1.0, 4.0, -2.0, 1.0])
        );
        assert_eq!(full_aabb_of(&[77], &[], pos), None);
        assert_eq!(full_aabb_of(&[], &[], pos), None);
        assert_eq!(full_aabb_of(&[3], &[3], pos), None);
        // A non-finite position never poisons the box.
        let nan = |id: u32| {
            (id == 9)
                .then_some([f32::NAN, 0.0, 0.0])
                .or_else(|| pos(id))
        };
        assert_eq!(full_aabb_of(&[9, 1], &[], nan), Some([0.0; 6]));
    }

    /// ADR-2172 F1: both hands can hold a node in one volume, so the refit excludes a SET.
    /// With only one id excluded the other held node still drags the box (and the scale) out.
    #[test]
    fn render_aabb_ids_excludes_every_held_node() {
        let (_, map) = fixture_class_store();
        let pos = |id: u32| map.get(&id).map(|e| e.1);
        // Node 3 is the far outlier (10,10,10); nodes 1 and 2 are the unheld cluster.
        let rest = Some([0.0, -2.0, 0.0, 4.0, 0.0, 1.0]);
        assert_eq!(
            full_aabb_of(&[1, 2, 3], &[3, 2], pos),
            full_aabb_of(&[1], &[], pos),
            "two held ids both leave the fit"
        );
        assert_eq!(full_aabb_of(&[1, 2, 3], &[3], pos), rest, "one held id");
        assert_eq!(
            full_aabb_of(&[1, 2, 3], &[2, 3], pos),
            full_aabb_of(&[1], &[], pos),
            "order does not matter"
        );
        assert_eq!(
            full_aabb_of(&[2, 3], &[3, 2], pos),
            None,
            "everything held ⇒ nothing to fit"
        );
        // Negative or unknown exclusions are harmless.
        assert_eq!(full_aabb_of(&[1, 2, 3], &[-1, 77, 3], pos), rest);
    }

    #[test]
    fn parse_initial_graph_load_extracts_edges() {
        let text = r#"{"type":"initialGraphLoad","nodes":[],"edges":[
            {"id":"a","source_id":1,"target_id":2,"weight":2.5},
            {"id":"b","source_id":3,"target_id":4}
        ],"timestamp":1}"#;
        let edges = parse_initial_graph_load(text).unwrap();
        assert_eq!(edges.len(), 2);
        assert_eq!(
            edges[0],
            EdgeSpec {
                source: 1,
                target: 2,
                weight: 2.5,
                edge_type: None,
                inferred: false,
            }
        );
        // Missing weight defaults to 1.0.
        assert_eq!(edges[1].weight, 1.0);
    }

    #[test]
    fn parse_initial_graph_reads_inferred_flag() {
        // Wave 3 asserted/inferred channel: `inferred:true` → entailed edge;
        // absent ⇒ asserted (false). Forward-compatible with today's wire.
        let text = r#"{"type":"initialGraphLoad","nodes":[],"edges":[
            {"id":"a","source_id":1,"target_id":2,"edge_type":"subclass_of","inferred":true},
            {"id":"b","source_id":3,"target_id":4,"edge_type":"subclass_of"}
        ],"timestamp":1}"#;
        let edges = parse_initial_graph_load(text).unwrap();
        assert!(edges[0].inferred, "explicit inferred:true is carried");
        assert!(!edges[1].inferred, "absent inferred defaults to asserted");
    }

    #[test]
    fn parse_initial_graph_reads_edge_type() {
        // edge_type present → Some; absent/empty → None. Drives the query builder's
        // concrete-predicate triples (Phase D).
        let text = r#"{"type":"initialGraphLoad","nodes":[],"edges":[
            {"id":"a","source_id":1,"target_id":2,"weight":1.0,"edge_type":"references"},
            {"id":"b","source_id":3,"target_id":4,"edge_type":""},
            {"id":"c","source_id":5,"target_id":6}
        ],"timestamp":1}"#;
        let (edges, _) = parse_initial_graph(text).unwrap();
        assert_eq!(edges[0].edge_type.as_deref(), Some("references"));
        assert_eq!(edges[1].edge_type, None, "empty edge_type → None");
        assert_eq!(edges[2].edge_type, None, "absent edge_type → None");
    }

    #[test]
    fn parse_file_size_handles_number_string_and_junk() {
        // Number, numeric string, float, and defensive fallbacks.
        assert_eq!(parse_file_size(&serde_json::json!(4096)), 4096);
        assert_eq!(parse_file_size(&serde_json::json!("8192")), 8192);
        assert_eq!(
            parse_file_size(&serde_json::json!(" 512 ")),
            512,
            "trimmed string"
        );
        assert_eq!(
            parse_file_size(&serde_json::json!(1234.0)),
            1234,
            "float byte count"
        );
        assert_eq!(parse_file_size(&serde_json::json!("notanumber")), 0);
        assert_eq!(parse_file_size(&serde_json::json!(-5)), 0, "negative → 0");
        assert_eq!(parse_file_size(&serde_json::json!(null)), 0);
    }

    #[test]
    fn parse_initial_graph_reads_file_size_from_metadata() {
        // file_size lives under node.metadata and may be a string or a number.
        let text = r#"{"type":"initialGraphLoad","nodes":[
            {"id":1,"label":"Page A","metadata":{"file_size":"4096"}},
            {"id":2,"label":"Page B","metadata":{"file_size":8192}},
            {"id":3,"label":"Owl","metadata":{}}
        ],"edges":[],"timestamp":1}"#;
        let (_, metas) = parse_initial_graph(text).unwrap();
        let by_id = |id: u32| metas.iter().find(|m| m.id == id).unwrap();
        assert_eq!(by_id(1).file_size, 4096, "string file_size parsed");
        assert_eq!(by_id(2).file_size, 8192, "numeric file_size parsed");
        assert_eq!(by_id(3).file_size, 0, "missing file_size → 0");
    }

    #[test]
    fn parse_initial_graph_reads_domain_scores_and_population_type() {
        // WP1/WP2: desktop parity reads `metadata.domain ?? metadata.source_domain`
        // for colour, `quality_score ?? quality ?? qualityScore` and
        // `authority ?? authorityScore ?? authority_score` (string or number) for
        // the node filter, and `metadata.type || node_type` for the linked_page gate.
        let text = r#"{"type":"initialGraphLoad","nodes":[
            {"id":1,"label":"A","node_type":"page","metadata":{"domain":"robotics","source_domain":"blockchain","quality_score":"0.82","authority":0.4,"type":"linked_page"}},
            {"id":2,"metadata":{"source_domain":"AI","qualityScore":0.3,"authority_score":"0.9"}},
            {"id":3,"label":"C","node_type":"linked_page","metadata":{"quality":"junk"}},
            {"id":4,"label":"D","metadata":{"authorityScore":"0.25","quality_score":""}}
        ],"edges":[],"timestamp":1}"#;
        let (_, metas) = parse_initial_graph(text).unwrap();
        let by_id = |id: u32| metas.iter().find(|m| m.id == id).expect("meta kept");
        assert_eq!(
            by_id(1).domain,
            "robotics",
            "metadata.domain wins over source_domain"
        );
        assert_eq!(by_id(1).quality, Some(0.82));
        assert_eq!(by_id(1).authority, Some(0.4));
        assert_eq!(
            by_id(1).population_type,
            "linked_page",
            "metadata.type first"
        );
        // Node 2 carries no label/type/file_size: the domain + scores alone keep it.
        assert_eq!(by_id(2).domain, "AI");
        assert_eq!(by_id(2).quality, Some(0.3));
        assert_eq!(
            by_id(2).authority,
            Some(0.9),
            "server key authority_score accepted"
        );
        assert_eq!(
            by_id(3).population_type,
            "linked_page",
            "node_type fallback"
        );
        assert_eq!(
            by_id(3).quality,
            None,
            "non-numeric quality → None (degree fallback)"
        );
        assert_eq!(by_id(3).domain, "");
        assert_eq!(by_id(4).authority, Some(0.25));
        assert_eq!(by_id(4).quality, None, "empty string is absent, not 0");
    }

    #[test]
    fn parse_initial_graph_load_masks_flag_bits() {
        // Wire ids can carry type flags in bits 26-31; topology must mask them
        // so edge endpoints match the masked ids from the binary stream.
        let raw = 0x4000_0005u32; // knowledge flag + id 5
        let text = format!(
            r#"{{"type":"initialGraphLoad","nodes":[],"edges":[{{"id":"x","source_id":{raw},"target_id":6}}],"timestamp":1}}"#
        );
        let edges = parse_initial_graph_load(&text).unwrap();
        assert_eq!(edges[0].source, 5);
    }

    #[test]
    fn parse_initial_graph_load_rejects_other_messages() {
        assert!(parse_initial_graph_load(r#"{"type":"pong"}"#).is_none());
        assert!(parse_initial_graph_load("not json").is_none());
        assert!(parse_initial_graph_load(r#"{"type":"initialDataInfo","message":"x"}"#).is_none());
    }

    #[test]
    fn classify_graph_text_topology_vs_text() {
        // initialGraphLoad → Topology (decoded edges).
        let topo = r#"{"type":"initialGraphLoad","nodes":[],"edges":[
            {"id":"a","source_id":1,"target_id":2,"weight":2.5}
        ],"timestamp":1}"#;
        match classify_graph_text(topo) {
            GraphInbound::Topology { edges, .. } => assert_eq!(edges.len(), 1),
            other => panic!(
                "expected Topology, got {:?}",
                std::mem::discriminant(&other)
            ),
        }

        // broker:new_case → forwarded verbatim as Text for the scene layer.
        let broker = r#"{"type":"broker:new_case","channel":"inbox","payload":{"caseId":"case-9","title":"Merge","category":"ontology"}}"#;
        match classify_graph_text(broker) {
            GraphInbound::Text(json) => {
                assert_eq!(json, broker);
                assert!(json.contains("broker:new_case"));
            }
            other => panic!("expected Text, got {:?}", std::mem::discriminant(&other)),
        }

        // An ack/info frame is also forwarded as Text (never silently dropped).
        match classify_graph_text(r#"{"type":"pong"}"#) {
            GraphInbound::Text(json) => assert_eq!(json, r#"{"type":"pong"}"#),
            other => panic!("expected Text, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn parse_agent_identities_extracts_did_and_masks_flags() {
        let did_a = format!("did:nostr:{}", "a".repeat(64));
        let did_b = format!("did:nostr:{}", "b".repeat(64));
        // node 1 has snake_case did; node with agent flag uses camelCase and a
        // numeric-string id; a third node has no DID and is dropped.
        let agent_flag_id = 0x8000_0000u32 | 42;
        let text = format!(
            r#"{{"type":"initialGraphLoad","nodes":[
                {{"id":1,"did_nostr":"{did_a}"}},
                {{"id":"{agent_flag_id}","didNostr":"{did_b}"}},
                {{"id":3}}
            ],"edges":[],"timestamp":1}}"#
        );
        let ids = parse_agent_identities(&text);
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], (1, did_a));
        // flag bits masked off -> node id 42
        assert_eq!(ids[1], (42, did_b));
    }

    #[test]
    fn build_node_pin_wire_shape() {
        let v: serde_json::Value =
            serde_json::from_str(&build_node_pin_msg(42, "Gate", Some([1.0, -2.0, 0.5]))).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "nodePin",
                "data": {"nodeId": 42, "metadataId": "Gate", "position": {"x": 1.0, "y": -2.0, "z": 0.5}}})
        );
        let v: serde_json::Value = serde_json::from_str(&build_node_pin_msg(42, "", None)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "nodeUnpin", "data": {"nodeId": 42}})
        );
    }

    #[test]
    fn drag_messages_use_server_routing_literals() {
        // These literals are hardcoded from the server routing table
        // (src/handlers/socket_flow_handler/message_routing.rs:80-87). The server
        // matches drag types by EXACT camelCase; the old snake_case
        // "node_drag_*" fell through unrouted (server-authoritative drag was dead).
        assert_eq!(DRAG_START_TYPE, "nodeDragStart");
        assert_eq!(DRAG_UPDATE_TYPE, "nodeDragUpdate");
        assert_eq!(DRAG_END_TYPE, "nodeDragEnd");

        let start: serde_json::Value = serde_json::from_str(&build_drag_msg(
            DRAG_START_TYPE,
            7,
            "",
            Some([1.0, 2.0, 3.0]),
        ))
        .unwrap();
        let update: serde_json::Value = serde_json::from_str(&build_drag_msg(
            DRAG_UPDATE_TYPE,
            7,
            "Gate",
            Some([4.0, 5.0, 6.0]),
        ))
        .unwrap();
        let end: serde_json::Value =
            serde_json::from_str(&build_drag_msg(DRAG_END_TYPE, 7, "", None)).unwrap();

        assert_eq!(start["type"], "nodeDragStart");
        assert_eq!(update["type"], "nodeDragUpdate");
        assert_eq!(end["type"], "nodeDragEnd");
        // data field names are camelCase (position_updates.rs handle_node_drag_*).
        assert_eq!(start["data"]["nodeId"], 7);
        assert_eq!(start["data"]["position"]["x"], 1.0);
        assert_eq!(start["data"]["position"]["y"], 2.0);
        assert_eq!(start["data"]["position"]["z"], 3.0);
        // The page beside the number, and no empty name for a node without one.
        assert!(start["data"].get("metadataId").is_none());
        assert_eq!(update["data"]["metadataId"], "Gate");
        // drag-end carries only nodeId (no position field).
        assert_eq!(end["data"]["nodeId"], 7);
        assert!(end["data"].get("position").is_none());
    }

    /// A graph in which number 7 is `page`, drawn at (1, 2, 3).
    fn graph_with(page: &str) -> crate::render_store::RenderStore {
        let mut store = crate::render_store::RenderStore::new();
        store.upsert(7, [1.0, 2.0, 3.0], 0, 0.0, 0.0);
        store.set_meta(
            7,
            page.into(),
            "A title".into(),
            String::new(),
            String::new(),
        );
        store
    }

    #[test]
    fn what_is_sent_of_a_held_node_names_the_page_it_was_taken_with() {
        let (gate, wall) = (graph_with("Gate"), graph_with("Wall"));
        let mut held = HeldPages::default();
        let mut sent = |store, kind, position| -> serde_json::Value {
            serde_json::from_str(&drag_frame(store, &mut held, kind, 7, position)).unwrap()
        };
        let at = Some([4.0, 5.0, 6.0]);
        let place = serde_json::json!({"x": 4.0, "y": 5.0, "z": 6.0});
        assert_eq!(
            sent(&gate, DRAG_START_TYPE, at),
            serde_json::json!({"type": "nodeDragStart",
                "data": {"nodeId": 7, "metadataId": "Gate", "position": place}})
        );
        // The graph is loaded again while the node is in the hand.
        assert_eq!(
            sent(&wall, DRAG_UPDATE_TYPE, at),
            serde_json::json!({"type": "nodeDragUpdate",
                "data": {"nodeId": 7, "metadataId": "Gate", "position": place}})
        );
        assert_eq!(
            sent(&wall, DRAG_END_TYPE, None),
            serde_json::json!({"type": "nodeDragEnd", "data": {"nodeId": 7, "metadataId": "Gate"}})
        );
        assert_eq!(
            sent(&wall, DRAG_START_TYPE, at)["data"]["metadataId"],
            "Wall"
        );
    }

    #[test]
    fn what_is_sent_of_a_pin_names_the_page_and_the_place_it_is_drawn_at() {
        let store = graph_with("Gate");
        let sent = |pinned| -> serde_json::Value {
            serde_json::from_str(&node_pin_frame(&store, 7, pinned)).unwrap()
        };
        assert_eq!(
            sent(true),
            serde_json::json!({"type": "nodePin", "data": {"nodeId": 7, "metadataId": "Gate",
                "position": {"x": 1.0, "y": 2.0, "z": 3.0}}})
        );
        assert_eq!(
            sent(false),
            serde_json::json!({"type": "nodeUnpin", "data": {"nodeId": 7, "metadataId": "Gate"}})
        );
    }

    #[test]
    fn a_held_node_keeps_the_page_it_was_taken_with() {
        let mut held = HeldPages::default();
        let gate = || "Gate".to_string();
        let wall = || "Wall".to_string(); // has the number since the graph was loaded again
        assert_eq!(held.page_for(DRAG_START_TYPE, 7, gate()), "Gate");
        assert_eq!(held.page_for(DRAG_UPDATE_TYPE, 7, wall()), "Gate");
        assert_eq!(held.page_for(DRAG_END_TYPE, 7, wall()), "Gate");
        assert_eq!(held.page_for(DRAG_START_TYPE, 7, wall()), "Wall");
        assert_eq!(held.page_for(DRAG_UPDATE_TYPE, 9, gate()), "Gate");
        held.clear();
        assert_eq!(held.page_for(DRAG_UPDATE_TYPE, 7, gate()), "Gate");
    }

    #[test]
    fn parse_agent_identities_ignores_empty_and_non_initial() {
        assert!(parse_agent_identities(r#"{"type":"pong"}"#).is_empty());
        assert!(parse_agent_identities("not json").is_empty());
        // present-but-empty DID is not an identity
        assert!(parse_agent_identities(
            r#"{"type":"initialGraphLoad","nodes":[{"id":1,"did_nostr":""}],"edges":[],"timestamp":1}"#
        )
        .is_empty());
    }

    // ---- hard rule: position records are whole positions, never deltas ----

    #[test]
    fn a_retired_v4_delta_frame_is_refused_not_applied() {
        // [4][frame][count:u16] + one 20-byte delta record: what the old encoder produced.
        let mut v4 = vec![0u8; 4 + 20];
        v4[0] = 4;
        v4[2] = 1;
        let err = decode_position_frame(&v4).expect_err("a V4 frame must never decode");
        assert!(
            matches!(err, DecodeError::BadVersion { version: 4, .. }),
            "got {err:?}"
        );
    }

    fn v5_frame(seq: u64, nodes: usize) -> Vec<u8> {
        let mut f = vec![PROTOCOL_V5];
        f.extend_from_slice(&seq.to_le_bytes());
        f.extend(std::iter::repeat_n(0u8, nodes * NODE_RECORD_BYTES));
        f
    }

    #[test]
    fn the_first_sequenced_frame_after_a_reconnect_rebaselines_and_nothing_is_awaiting_a_delta() {
        let mut gate = FreshnessGate::new();
        assert!(gate.admit_frame(&v5_frame(500, 3)).unwrap().0.is_accepted());
        gate.reconnect();
        assert!(gate.awaiting_resync());
        // The producer restarted: the sequence moves BACKWARDS, and the frame is still taken
        // because its records are whole positions and need nothing before them.
        let (verdict, updates) = gate.admit_frame(&v5_frame(7, 3)).unwrap();
        assert!(
            matches!(
                verdict,
                Freshness::AcceptResync {
                    sequence: 7,
                    previous: Some(500)
                }
            ),
            "got {verdict:?}"
        );
        assert_eq!(updates.map(|u| u.len()), Some(3));
        assert!(!gate.awaiting_resync());
        assert_eq!(gate.stats().resyncs, 1);
        // And a stale frame in the new epoch is still refused.
        assert!(matches!(
            gate.admit_frame(&v5_frame(6, 3)).unwrap().0,
            Freshness::RejectStale { .. }
        ));
    }

    // ---- position acknowledgement (ADR-2141) ----

    /// The acknowledgement is byte-for-byte the frame the shared wire fixture defines, which the
    /// server decodes.
    #[test]
    fn the_xr_ack_encoder_matches_the_shared_wire_fixture() {
        let ours = encode_broadcast_ack(48_113, 2500, 1_700_000_000_123);
        assert_eq!(ours.len(), 21);
        assert_eq!(ours[0], OPCODE_BROADCAST_ACK);
        assert_eq!(&ours[1..9], &48_113u64.to_le_bytes());
        assert_eq!(&ours[9..13], &2500u32.to_le_bytes());
        assert_eq!(&ours[13..21], &1_700_000_000_123u64.to_le_bytes());
        let hex: String = ours.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex, "34f1bb000000000000c40900007b68e5cf8b010000",
            "the golden frame shared with the web and server tests"
        );
    }

    #[test]
    fn an_applied_sequenced_frame_is_acknowledged_with_its_own_sequence_and_node_count() {
        let mut gate = FreshnessGate::new();
        let (_, updates, ack) = gate.admit_and_ack(&v5_frame(77, 4), 5).unwrap();
        assert_eq!(updates.map(|u| u.len()), Some(4));
        assert_eq!(ack, Some(encode_broadcast_ack(77, 4, 5)));
    }

    #[test]
    fn a_rejected_frame_is_never_acknowledged() {
        let mut gate = FreshnessGate::new();
        gate.admit_and_ack(&v5_frame(10, 2), 0).unwrap();
        let (_, applied, ack) = gate.admit_and_ack(&v5_frame(10, 2), 0).unwrap();
        assert!(
            applied.is_none() && ack.is_none(),
            "a duplicate is not taken, so not acknowledged"
        );
        let (_, applied, ack) = gate.admit_and_ack(&v5_frame(9, 2), 0).unwrap();
        assert!(
            applied.is_none() && ack.is_none(),
            "a stale frame is not acknowledged either"
        );
    }

    #[test]
    fn the_first_frame_after_a_reconnect_is_acknowledged_even_if_the_sequence_went_backwards() {
        let mut gate = FreshnessGate::new();
        gate.admit_and_ack(&v5_frame(500, 3), 0).unwrap();
        gate.reconnect();
        let (_, _, ack) = gate.admit_and_ack(&v5_frame(7, 3), 0).unwrap();
        assert_eq!(ack, Some(encode_broadcast_ack(7, 3, 0)));
    }

    #[test]
    fn an_unsequenced_v3_frame_names_nothing_to_acknowledge() {
        let mut gate = FreshnessGate::new();
        let mut v3 = vec![PROTOCOL_V3];
        v3.extend(std::iter::repeat_n(0u8, 2 * NODE_RECORD_BYTES));
        let (verdict, updates, ack) = gate.admit_and_ack(&v3, 0).unwrap();
        assert_eq!(verdict, Freshness::AcceptUnsequenced);
        assert!(updates.is_some() && ack.is_none());
    }
}
