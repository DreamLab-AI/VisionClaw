//! Hot-path graph render store (PRD-008 perf endgame).
//!
//! At full density (13,164 nodes / 145,692 edges) the previous GDScript per-frame
//! path — `_hunt_positions` over a 13k Dictionary plus `_update_multimesh` /
//! `_update_edge_multimesh` issuing ~100k `set_instance_*` calls — cost ~90 ms and
//! held the client at 11 fps. This module owns the position store in Rust, runs the
//! per-poll hunt (lerp render→target) in tight `Vec` loops, and packs the two
//! `MultiMesh` instance buffers as flat `PackedFloat32Array`s so GDScript does a
//! single `.buffer =` assignment per phase instead of one API call per instance.
//!
//! Pure (no Godot deps) so the buffer layout, hunt convergence, grabbed-node
//! override and AABB maths are unit-tested directly. `BinaryProtocolClient` wraps
//! it with thin `#[func]` adapters that convert to/from Godot packed arrays.
//!
//! ## MultiMesh buffer layout (must match GraphScene.tscn format flags)
//! * Nodes: `transform_format = TRANSFORM_3D` + `use_colors` + `use_custom_data`
//!   → **20 floats/instance**: 12 transform (row-major 3×4) + 4 colour (RGBA) +
//!   4 custom (INSTANCE_CUSTOM: cen_norm, fold_badge, query_var_flag, 1).
//! * Edges: `TRANSFORM_3D` + `use_custom_data` → **16 floats/instance** (12
//!   transform + 4 custom). The edge shader is uniform-tinted for geometry but
//!   reads INSTANCE_CUSTOM for the relation-type grammar (Wave 2, OntoAir
//!   clean-room). Custom channel map: `.r/.g/.b` reserved (0); **`.a` = relation
//!   style code** — `0.0` untyped (faint), `1.0` typed (solid), `2.0` subclass
//!   (dashed + dimmer). See [`edge_style_code`] for the wire-predicate → code map.
//!
//! The 12-float transform block is Godot's row-major 3×4: for basis columns
//! `c0,c1,c2` and origin `o` it is `[c0.x,c1.x,c2.x,o.x, c0.y,c1.y,c2.y,o.y,
//! c0.z,c1.z,c2.z,o.z]`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

// Per-frame pack plans (CPU budget): a child module so it reaches the store's
// private state without widening any visibility.
#[path = "render_store_pack.rs"]
mod pack;
pub use pack::{
    pack_links, LinkFrame, LinkSegment, LinkSpec, LinkVolume, LINK_HIGHLIGHT_LIFT,
    LINK_HIGHLIGHT_RADIUS_SCALE, LINK_MARKER_HEIGHT_M, LINK_MARKER_RADIUS_M, LINK_MIN_LENGTH_M,
    LINK_RADIUS_M, LINK_STRIDE, LINK_VOL_DRAWABLE, LINK_VOL_HIDDEN, LINK_VOL_UNMAPPED,
};

/// Proximity-label metadata for one node (kept small — no full metadata map).
#[derive(Default, Clone)]
struct NodeMeta {
    /// Stable id used as the narrativegoldmine page slug source (falls back to the
    /// slugified label when empty).
    meta_id: String,
    label: String,
    node_type: String,
    detail: String,
    /// Byte count from `metadata.file_size` (page / ontology_node carry it; 0 when
    /// absent). Feeds the desktop-parity metadata size formula's log-volume term.
    file_size: u64,
}

/// Floats per node instance in the MultiMesh buffer (12 transform + 4 colour + 4 custom).
pub const NODE_STRIDE: usize = 20;

/// Alpha a node settles to while its label shows within arm's length. The title
/// stands clear of its own sphere, but a sphere that close can cover the labels
/// behind it; 30 % keeps the node's colour and silhouette.
pub const LABEL_FADE_ALPHA: f32 = 0.3;
/// Per-build alpha step of the label fade. `build_node_buffer` runs at ~45 Hz on
/// the desktop-Vive path, so 0.1/build is a ~0.15 s ramp each way — fast enough to
/// track the 4 Hz label cadence, slow enough not to pop.
pub const LABEL_FADE_STEP: f32 = 0.1;
/// Floats per **semantic-plane** edge instance (12 transform only — plane edges
/// are uniform-tinted, no per-instance channel).
pub const EDGE_STRIDE: usize = 12;
/// Floats per **main** edge instance (12 transform + 4 INSTANCE_CUSTOM). The main
/// edge MultiMesh carries the relation-type style in custom `.a` (Wave 2, Feature
/// 4). See [`edge_style_code`].
pub const EDGE_STRIDE_TYPED: usize = 16;

/// Relation-type style code for the edge shader's INSTANCE_CUSTOM.a channel
/// (Wave 2, Feature 4 — OntoAir clean-room relation grammar). Maps a wire
/// predicate to a visual class: `2` = subclass/taxonomy (rendered dashed + dimmer),
/// `1` = typed (any named predicate — solid), `0` = untyped (empty predicate —
/// faint). Case-insensitive; the subclass family is matched on the local name
/// (after the last `/`, `#` or `:`) so both bare and IRI-qualified spellings hit.
pub fn edge_style_code(edge_type: &str) -> u8 {
    let t = edge_type.trim().to_lowercase();
    if t.is_empty() {
        return 0;
    }
    let local = t.rsplit(['/', '#', ':']).next().unwrap_or(t.as_str());
    match local {
        "subclassof" | "subclass_of" | "sub_class_of" | "subclass" | "is_a" | "isa" => 2,
        _ => 1,
    }
}

/// INSTANCE_CUSTOM.a style code for a reasoner-ENTAILED (inferred) edge (Wave 3,
/// asserted/inferred channel). Rendered amber + dashed, distinct from asserted
/// subclass (code 2, lilac-dashed). Extends the Wave-2 code map: 0 untyped, 1
/// typed, 2 subclass, **3 inferred**.
pub const STYLE_INFERRED: u8 = 3;

/// Edge style code with epistemic status folded in. An inferred edge is
/// [`STYLE_INFERRED`] regardless of its predicate (epistemic status is the
/// dominant visual channel); an asserted edge keeps its predicate-derived
/// [`edge_style_code`]. This is the single place the asserted/inferred decision
/// is made, so the wire only needs to carry a per-edge `inferred` bool.
pub fn edge_style_code_prov(edge_type: &str, inferred: bool) -> u8 {
    if inferred {
        STYLE_INFERRED
    } else {
        edge_style_code(edge_type)
    }
}

// Per-node metadata sizing (desktop parity — client/src/features/graph/utils/
// nodeScaling.ts, ontology branch). The desktop composes an ADDITIVE size
// `base + sqrt(degree)*connInfl + log(fileSize+1)*sizeInfl`; in VR we apply the
// same two terms (same 0.8:0.9 ratio and constants) but as a NORMALISED MULTIPLIER
// over the existing centrality band, so a zero-metadata node renders exactly as
// before (multiplier == 1.0) and hubs/large files grow up to a hard cap. The cap
// avoids giant hubs occluding the headset view.
/// Desktop `connectionInfluence` — weight on the sqrt(degree) term.
pub const META_CONN_INFLUENCE: f32 = 0.8;
/// Desktop `sizeInfluence` — weight on the log(file_size+1) volume term.
pub const META_SIZE_INFLUENCE: f32 = 0.9;
/// VR normalisation of the additive desktop term into a multiplier. Keeps the
/// degree:file ratio; tuned so a busy hub roughly doubles and stays under the cap.
pub const META_SIZE_NORM: f32 = 0.15;
/// Hard cap on the metadata multiplier's effect: final size ≤ `size_hi * this`.
pub const META_SIZE_CAP_FACTOR: f32 = 2.0;

/// Wire node id occupies bits 0-25; bits 26-31 are node-type flag bits (mirrors
/// `binary_protocol::NODE_ID_MASK`). Used to strip the `AGENT_NODE_FLAG` high bit
/// off agent/target ids so the registry keys in plain node-id space.
pub(crate) const NODE_ID_MASK: u32 = 0x03FF_FFFF;

/// Node class code for the type show/hide filter (Wave 2, Feature 3).
pub const KIND_KNOWLEDGE: u8 = 0;
pub const KIND_ONTOLOGY: u8 = 1;
pub const KIND_AGENT: u8 = 2;
pub const KIND_OTHER: u8 = 3;

/// Additively merge expansion edges into the flat topology (Feature 1 — the
/// GraphDBViewerWeb additive-merge principle: no rebuild, no re-fit). `flat` is the
/// `[s0,t0,s1,t1,…]` directed pair list; `weights`/`types` are parallel per-edge.
/// A new directed pair is appended only when neither `(s,t)` nor `(t,s)` already
/// exists, so re-expanding a node never duplicates edges. Returns the number of
/// index-pairs (edges) appended — the tail `flat[old_len..]` is exactly the new
/// edges, for the caller to register styles. Self-loops (`s == t`) are skipped.
pub fn append_new_edges(
    flat: &mut Vec<i32>,
    weights: &mut Vec<f32>,
    types: &mut Vec<String>,
    new_pairs: &[i32],
    new_weights: &[f32],
    new_types: &[String],
) -> usize {
    let mut seen: HashSet<(i32, i32)> = HashSet::with_capacity(flat.len() / 2);
    let existing = flat.len() / 2;
    for i in 0..existing {
        let (s, t) = (flat[i * 2], flat[i * 2 + 1]);
        seen.insert(if s <= t { (s, t) } else { (t, s) });
    }
    let mut added = 0usize;
    let n = new_pairs.len() / 2;
    for i in 0..n {
        let s = new_pairs[i * 2];
        let t = new_pairs[i * 2 + 1];
        if s == t {
            continue;
        }
        let key = if s <= t { (s, t) } else { (t, s) };
        if !seen.insert(key) {
            continue;
        }
        flat.push(s);
        flat.push(t);
        weights.push(new_weights.get(i).copied().unwrap_or(1.0));
        types.push(new_types.get(i).cloned().unwrap_or_default());
        added += 1;
    }
    added
}

/// Squared server-space distance under which a fold-transition member is treated
/// as having reached its representative (fold-in) or its target (fold-out) and is
/// dropped from the animation set. Node render radius is ~0.5, so 0.25 (=0.5²)
/// snaps them home just as they visually coincide.
const FOLD_ARRIVE_EPS2: f32 = 0.25;

/// HSV→RGB (all components in `[0,1]`), matching Godot `Color.from_hsv`.
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h - h.floor()) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Community id 0, which means no community (the server numbers them from 1): neutral
/// grey, so a graph with none computed does not look like thousands of them. The HUD's Key
/// repeats the colour (`KEY_NO_COMMUNITY` in hud_legend.gd).
pub const NO_COMMUNITY_RGB: [f32; 3] = [0.55, 0.58, 0.62];

/// Deterministic community colour: a golden-ratio hue walk keyed by community, grey for
/// community 0 (see [`NO_COMMUNITY_RGB`]), warm red blend for anomalies. The hue product
/// is done in f64 to match GDScript's double-precision `float` (`hud_legend.gd::community_swatch`).
pub fn community_color(community_id: u32, anomaly: f32) -> [f32; 4] {
    let rgb = if community_id == 0 {
        NO_COMMUNITY_RGB
    } else {
        let hue = ((community_id as f64) * 0.618_033_988_75).fract() as f32;
        hsv_to_rgb(hue, 0.6, 0.95)
    };
    anomaly_blend([rgb[0], rgb[1], rgb[2], 1.0], anomaly)
}

/// Codescape's community palette, a direct port of the desktop client's
/// `communityRgb` (`client/src/graph.ts`): hue `(community * 83) % 360` degrees,
/// HSL saturation 0.68 and lightness 0.56 through the CSS `hsl()` formula, fed to
/// the shader as-is (the web client does not linearise it either). Community 0
/// is hue 0 like the web client; there is no per-node fallback, so the headset
/// and the browser agree on every swatch. Activity heat (the record's anomaly
/// field under ADR-2143) keeps the warm blend as its tell.
pub fn codescape_community_color(community_id: u32, anomaly: f32) -> [f32; 4] {
    let hue = crate::domain_palette::community_hue_degrees(community_id);
    let rgb = css_hsl_to_rgb(hue, 0.68, 0.56);
    anomaly_blend([rgb[0], rgb[1], rgb[2], 1.0], anomaly)
}

/// CSS Color 4 `hsl()` → sRGB, `h` in degrees, `s`/`l` in `[0, 1]`; the same
/// arithmetic as the web client's `hslToRgb`.
fn css_hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (-1.0f32).max((k - 3.0).min((9.0 - k).min(1.0)))
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// Warm red blend for anomalous nodes (anomaly > 0.5), shared by the community
/// and domain colour modes so the anomaly tell survives a palette switch.
pub fn anomaly_blend(mut rgba: [f32; 4], anomaly: f32) -> [f32; 4] {
    if anomaly > 0.5 {
        let t = ((anomaly - 0.5) * 2.0).clamp(0.0, 0.85);
        let warn = [1.0, 0.15, 0.1];
        for c in 0..3 {
            rgba[c] += (warn[c] - rgba[c]) * t;
        }
    }
    rgba
}

/// Squared Euclidean distance between two server-space points.
#[inline]
fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Row-major 3×4 transform for a uniform-scaled, axis-aligned node at `pos`.
fn node_transform12(size: f32, pos: [f32; 3]) -> [f32; 12] {
    [
        size, 0.0, 0.0, pos[0], 0.0, size, 0.0, pos[1], 0.0, 0.0, size, pos[2],
    ]
}

/// Row-major 3×4 transform for a unit Y-cylinder rotated onto the edge `a→b`,
/// scaled `radius` across and to the span along Y, centred at the midpoint. Returns
/// `None` for a degenerate (near-zero length) edge. Ports the `scaled_local` basis
/// and the (anti)parallel-to-UP degenerate handling from `_update_edge_multimesh`.
fn edge_transform12(a: [f32; 3], b: [f32; 3], radius: f32) -> Option<[f32; 12]> {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 0.001 {
        return None;
    }
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    let dp = dir[1]; // UP·dir, UP = (0,1,0)
                     // Rotation basis columns c0,c1,c2 mapping local Y onto `dir`.
    let (mut c0, mut c1, mut c2): ([f32; 3], [f32; 3], [f32; 3]);
    if dp > 0.9999 {
        c0 = [1.0, 0.0, 0.0];
        c1 = [0.0, 1.0, 0.0];
        c2 = [0.0, 0.0, 1.0];
    } else if dp < -0.9999 {
        // 180° about X: Y→-Y, Z→-Z.
        c0 = [1.0, 0.0, 0.0];
        c1 = [0.0, -1.0, 0.0];
        c2 = [0.0, 0.0, -1.0];
    } else {
        // axis = normalize(UP × dir) = normalize((dir.z, 0, -dir.x)); angle = acos(dp).
        let ax = [dir[2], 0.0, -dir[0]];
        let al = (ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]).sqrt();
        let x = ax[0] / al;
        let y = ax[1] / al;
        let z = ax[2] / al;
        let c = dp.clamp(-1.0, 1.0);
        let s = (1.0 - c * c).max(0.0).sqrt();
        let omc = 1.0 - c;
        // Rodrigues rotation matrix, columns.
        c0 = [c + x * x * omc, y * x * omc + z * s, z * x * omc - y * s];
        c1 = [x * y * omc - z * s, c + y * y * omc, z * y * omc + x * s];
        c2 = [x * z * omc + y * s, y * z * omc - x * s, c + z * z * omc];
    }
    // scaled_local: scale each basis column along the cylinder's own axes.
    for k in 0..3 {
        c0[k] *= radius;
        c1[k] *= len;
        c2[k] *= radius;
    }
    let o = [a[0] + d[0] * 0.5, a[1] + d[1] * 0.5, a[2] + d[2] * 0.5];
    Some([
        c0[0], c1[0], c2[0], o[0], c0[1], c1[1], c2[1], o[1], c0[2], c1[2], c2[2], o[2],
    ])
}

/// Dense, compact-indexed node store. Ids are assigned a slot on first sight; all
/// per-node arrays are parallel-indexed by slot for cache-friendly frame loops.
/// Derived agent status channel (Pillar 3). The wire has no `blocked`/`done`,
/// so these are DERIVED: an inbound `0x23` action ⇒ `WORKING`; the JSON `state`
/// channel (`AgentStateUpdate.status` string + `current_task`) refines it via
/// [`RenderStore::set_agent_status`]. Codes are stable for the halo colour LUT
/// and the Agents roster dot.
pub const AGENT_IDLE: u8 = 0;
pub const AGENT_WORKING: u8 = 1;
pub const AGENT_BLOCKED: u8 = 2;
pub const AGENT_DONE: u8 = 3;
/// Known only by its actions, and silent since the last one: it may wait for its user, still
/// work, or have gone (ADR-2266).
pub const AGENT_NO_WORD: u8 = 4;

/// Map a server status STRING (free-form `String` on the wire — see
/// `src/services/agent_visualization_protocol.rs`) onto the derived 4-channel
/// status code. The backend emits `idle|busy|active|error|initializing|
/// terminating|offline`; P1 additionally documents `blocked`/`done` as valid
/// values (the field is already an unconstrained `String`, so this needs no
/// server schema change — only that producers may now set those two literals).
pub fn agent_status_code(status: &str) -> u8 {
    match status {
        "busy" | "active" | "working" | "running" => AGENT_WORKING,
        "blocked" | "error" => AGENT_BLOCKED,
        "done" | "terminating" | "offline" => AGENT_DONE,
        // idle | initializing | anything unknown ⇒ idle (fail-quiet)
        _ => AGENT_IDLE,
    }
}

/// Status halo colour (Pillar 3) for an agent node, keyed by the derived status
/// code. Applied in `build_node_buffer` (overriding the community colour) and used
/// by the Swarm roster dot (P5): idle = calm slate, working = the beam's green,
/// blocked = the beam's amber-red, done = cool cyan-white. No word = a greyer slate.
pub fn agent_status_color(status: u8) -> [f32; 4] {
    match status {
        AGENT_WORKING => [0.30, 0.90, 0.72, 1.0],
        AGENT_BLOCKED => [1.0, 0.35, 0.20, 1.0],
        AGENT_DONE => [0.60, 0.85, 1.0, 1.0],
        AGENT_NO_WORD => [0.62, 0.60, 0.72, 1.0],
        _ => [0.50, 0.58, 0.68, 1.0], // idle / unknown
    }
}

/// Embodiment (Pillar 1): how far, in server space, an active agent node hovers
/// from the node it is working on (node render radius ≈ 0.5, so ~1.5 keeps the
/// agent just outside the target) and how much it lifts above it.
const HOVER_RADIUS: f32 = 1.5;
const HOVER_LIFT: f32 = 0.5;

/// Minimum halo (INSTANCE_CUSTOM.r rim-glow tell) forced on an agent node so its
/// status colour always reads as a glowing inhabitant, regardless of centrality.
const AGENT_HALO_MIN: f32 = 0.7;

/// Deterministic hover point around a target node for an agent, so multiple agents
/// on one node fan out around it instead of stacking. Golden-angle walk keyed by
/// the agent id spreads them evenly on a ring, lifted slightly above the node.
fn agent_hover_offset(target: [f32; 3], agent_id: u32, radius: f32) -> [f32; 3] {
    let a = (agent_id as f32) * 2.399_963_2; // golden angle (rad)
    [
        target[0] + radius * a.cos(),
        target[1] + radius * HOVER_LIFT,
        target[2] + radius * a.sin(),
    ]
}

/// One live agent's work state (Pillar 1-3 data plane). Populated from the
/// binary `0x23 AGENT_ACTION` beam frame (`target_node_id` + `action_type`) and
/// refined by the JSON `state` channel (`status`/`current_task`). Pure data; the
/// hover glide (P2), work beam (P3) and Swarm roster (P5) all read from here.
#[derive(Default, Clone)]
pub struct AgentRec {
    /// KG-space id of the node this agent is currently acting on (plain node id,
    /// no flag bits — matches `position_of`). 0 ⇒ no current target (idle).
    pub target_node_id: u32,
    /// Last `AgentActionType` (0 Query..5 Transform); tints the beam later.
    pub action_type: u8,
    /// Derived status channel (`AGENT_IDLE|WORKING|BLOCKED|DONE|NO_WORD`).
    pub status: u8,
    /// Wire timestamp of the last action (server ms, `% u32::MAX` — may wrap).
    pub last_action_ts: u32,
    /// Server-clock timestamp at which the JSON `state` channel last spoke about
    /// this agent (ADR-2034). Zero until a state update arrives. Held separately
    /// from [`last_action_ts`](Self::last_action_ts) so the two channels can be
    /// ordered against each other rather than blindly overwriting.
    pub last_state_ts: u32,
    /// Whether the record has been demoted by [`RenderStore::expire_stale_agents`]
    /// because no evidence arrived within the TTL. Purely informational — the
    /// demotion itself already shows in `status`/`target_node_id`.
    pub expired: bool,
    /// Current task line from the JSON `state` channel (empty until it arrives).
    pub task: String,
    /// The node the agent was at when it said that (0: not known). Words belong to their page: they
    /// may not be shown at another, however long ago they were said (ADR-2266).
    pub task_page: u32,
    /// Whether the agent waits for its user. Unlike `status` it outlives
    /// [`RenderStore::expire_stale_agents`]: a long gap answers no question.
    pub waits: bool,
    /// With `AGENT_NO_WORD`: the store clock at the agent's last action. Kept as a moment, so
    /// the minutes run on between frames.
    pub silent_since_ms: f64,
    /// The store clock ([`RenderStore::set_clock_ms`]) when a frame last named this agent.
    pub heard_ms: f64,
    /// Display name from a `0x23` state frame (ADR-2142 amendment: real agents have
    /// no graph node to take a label from). Empty until one arrives.
    pub name: String,
}

impl AgentRec {
    /// Timestamp of the newest evidence applied to this record, from either
    /// channel. This is the value an incoming update must beat to be applied.
    pub fn evidence_ts(&self) -> u32 {
        if ts_is_newer(self.last_state_ts, self.last_action_ts) {
            self.last_state_ts
        } else {
            self.last_action_ts
        }
    }
}

/// Wrap-safe "is `candidate` strictly newer than `reference`?" on the server's
/// millisecond clock (ADR-2034).
///
/// Action timestamps are `u32` server milliseconds taken `% u32::MAX`, so they
/// **wrap** roughly every 49.7 days. A naive `a > b` would, at the wrap point,
/// treat every fresh timestamp as ancient and freeze every agent's status. This
/// is RFC 1982 serial-number arithmetic: the difference is interpreted as a
/// signed offset, so `5 > u32::MAX - 5` correctly reads as "newer" while an
/// genuinely old timestamp still reads as older.
pub fn ts_is_newer(candidate: u32, reference: u32) -> bool {
    (candidate.wrapping_sub(reference) as i32) > 0
}

/// Default time-to-live for live agent evidence (ADR-2034). An agent whose newest
/// action or state update is older than this is no longer credible evidence of
/// current work, so [`RenderStore::expire_stale_agents`] demotes it to idle and
/// drops its beam. Thirty seconds is well beyond the action cadence but short
/// enough that a disconnected agent stops claiming to be working.
pub const AGENT_EVIDENCE_TTL_MS: u32 = 30_000;

/// How long an agent that no frame names stays on show (ADR-2266). The server names every agent
/// it holds, finished ones too, every 5 s, so one that has been silent this long has gone and
/// its `retired` frame was never received, or its producer sends none.
pub const AGENT_SILENCE_TTL_MS: f64 = 60_000.0;

#[derive(Default)]
pub struct RenderStore {
    id_index: HashMap<u32, usize>,
    ids: Vec<u32>,
    targets: Vec<[f32; 3]>,
    positions: Vec<[f32; 3]>,
    centrality: Vec<f32>,
    color: Vec<[f32; 4]>,
    centrality_max: f32,
    // Drawn subset from the most recent build_node_buffer — the edge builder filters
    // against this so an edge only renders when BOTH endpoints are on screen.
    drawn: HashSet<u32>,
    render_ids: Vec<u32>,
    render_positions: Vec<[f32; 3]>,
    // Node label metadata (from initialGraphLoad), keyed by id — independent of the
    // position store so it survives whichever arrives first.
    meta: HashMap<u32, NodeMeta>,
    // Fold-level ladder (Wave 3, Phase 2). A server-computed fold plan applied as
    // an id→representative remap. `fold_hidden`: L1 low-signal ids suppressed from
    // the draw. `fold_remap`: memberId→representativeId (members hide, their edges
    // re-route to the representative). `fold_badge`: representativeId→collapsed
    // count, surfaced via the INSTANCE_CUSTOM.g channel. Empty maps ⇒ ∅ (no fold).
    // `fold_hidden`/`fold_remap`/`fold_badge` are the EFFECTIVE state actually
    // rendered; they are derived from the raw plan below minus the current
    // query-var lift-outs, and recomputed whenever either input changes.
    fold_hidden: HashSet<u32>,
    fold_remap: HashMap<u32, u32>,
    fold_badge: HashMap<u32, u32>,
    // The RAW server fold plan, retained verbatim so the effective state can be
    // re-derived non-destructively when the query-var set changes (clearing a
    // query var must re-fold the node it had lifted out, with no server refetch).
    raw_fold_hidden: Vec<u32>,
    raw_fold_members: Vec<u32>,
    raw_fold_reps: Vec<u32>,
    // Fold-transition animation (Phase 3). `folding`: memberId→representativeId for
    // members currently lerping INTO their representative (still drawn, in transit);
    // pruned to fully-folded (hidden) once they reach the rep. `unfolding`: members
    // currently lerping OUT of a representative (seeded at the rep, hunting to their
    // real target); pruned once they arrive. Both empty ⇒ steady state (snap). The
    // hunt drives the lerp; the two builders keep in-transit members visible.
    folding: HashMap<u32, u32>,
    unfolding: HashSet<u32>,
    // Visual-query-builder overlay (flagship): node id → variable palette index.
    // Marked nodes are recoloured to a saturated query-palette colour in
    // `build_node_buffer` and flagged in INSTANCE_CUSTOM.b so the node shader can
    // rim-glow them. Kept separate from `color` (community colour) so unmarking a
    // node restores its original colour with no reload.
    query_vars: HashMap<u32, u8>,
    // Directed-cycle overlay (server `GET /api/analytics/cycles`): `Some(ids)` =
    // overlay on, nodes in `ids` glow cycle-orange and every other node dims;
    // `None` = off. A separate channel from `query_vars`, so the two never clobber
    // each other and clearing one restores the other's colours untouched.
    cycle_nodes: Option<HashSet<u32>>,
    // Co-proximate label fade. `labelled` = ids whose label overlay is showing
    // right now (GDScript replaces it at the label cadence); `label_alpha` = the
    // per-node current alpha, eased toward LABEL_FADE_ALPHA while labelled and
    // back to 1.0 after, pruned once fully opaque again. Any node with an entry is
    // packed into `faded_buf` (the transparent NodesFadedMulti pass) instead of the
    // opaque main buffer, so the opaque pass never needs a transparent material.
    labelled: HashSet<u32>,
    label_alpha: HashMap<u32, f32>,
    faded_buf: Vec<f32>,
    // Wave 2 relation-type grammar (Feature 4). Per-edge style code keyed by
    // directed (source,target); 0 untyped / 1 typed / 2 subclass. Populated from
    // initialGraphLoad and additively extended by radial expansion. Looked up by
    // ORIGINAL (pre-fold-remap) endpoints so a folded rep→rep edge keeps the style
    // of the member edge it stands in for.
    edge_styles: HashMap<(u32, u32), u8>,
    // Wave 2 type show/hide filter (Feature 3). node id → class code (0 knowledge,
    // 1 ontology, 2 agent, 3 other). `type_hidden[c]` hides class c from the draw;
    // an unknown id is always visible. All-false ⇒ everything visible.
    node_kind: HashMap<u32, u8>,
    type_hidden: [bool; 4],
    // Per-node degree = incident edge count (desktop `connectionCountMap`). Computed
    // in one O(E) pass at topology and incremented additively on expansion merge.
    // Drives the sqrt(degree) term of the metadata size formula.
    degree: HashMap<u32, u32>,
    /// Agent hover offsets disabled (per-viewer switch). Stored inverted so the derived
    /// `Default` (false) keeps the long-standing behaviour: offsets on.
    agent_offsets_off: bool,
    // Agent-swarm data plane (Pillar 1-3). Live agents keyed by masked agent id
    // (node-id space, flag bits stripped). Fed by the binary `0x23 AGENT_ACTION`
    // beam frame and refined by the JSON `state` channel. Read by the hover glide
    // (P2), the work beam (P3) and the Swarm roster (P5). Empty ⇒ no swarm.
    agent_registry: HashMap<u32, AgentRec>,
    // ADR-2135: each agent's drift from the separated-layout centroid towards
    // the graphs it works on (the shared `visionclaw-tri-layout` rule), keyed
    // by the masked agent id like the registry.
    agent_drift: visionclaw_tri_layout::drift::DriftField,
    // Embodiment anchors (server space): where an agent's *avatar* currently is,
    // published by the scene each frame for agents it embodies. A work beam
    // starts at the anchor when one exists, else at the agent's streamed node
    // position. Lets synthetic (demo) agents and embodied live agents beam from
    // the body the user sees, without ever faking a position frame.
    agent_anchors: HashMap<u32, [f32; 3]>,
    // File-attention heat (desktop attentionHeat.ts): every applied 0x23 action
    // touches its target; build_node_buffer brightens hot nodes in place. Its
    // clock is `clock_ms`, a local monotonic millisecond value the owner advances
    // each frame (`set_clock_ms`), so tests drive decay deterministically.
    heat: crate::attention::AttentionHeat,
    clock_ms: f64,
    // Monotonic count of agent actions ever ingested — a liveness counter for the
    // P1 diagnostics surface (verifiable from the HP log before any visuals exist).
    agent_actions_total: u64,
    // ADR-2034 precedence/expiry counters: actions and state updates dropped for
    // arriving out of order, and records demoted once their evidence went stale.
    agent_actions_stale: u64,
    agent_states_stale: u64,
    agent_expiries_total: u64,
    // WP1/WP2/WP4 per-slot analytics kept beside `color`: the anomaly (for the
    // domain-mode blend) and the server cluster/community ids (hull grouping).
    anomaly: Vec<f32>,
    cluster: Vec<u32>,
    community: Vec<u32>,
    // WP1 domain palette (see the `impl` block at the end of this file).
    color_mode: crate::domain_palette::ColorMode,
    domain_hex: HashMap<u32, &'static str>,
    domain_rgb_cache: HashMap<u32, [f32; 4]>,
    // The node filter in force: the headset's own quality toggle when it is on,
    // else the received one. `None` until either exists, so the headset's draw is
    // unchanged until the operator or the server says otherwise.
    node_filter: Option<crate::settings_sync::NodeFilter>,
    // WP2 received node filter (a peer's `nodeFilter` broadcast).
    received_filter: Option<crate::settings_sync::NodeFilter>,
    // The headset's quality toggle (audit A4). View state: kept across clear().
    local_quality: Option<crate::settings_sync::NodeFilter>,
    filter_inputs: HashMap<u32, crate::settings_sync::FilterInputs>,
    filter_hidden: HashSet<u32>,
    filter_dirty: bool,
    // ADR-2188 D4 per-slot highlight mask. Interactive filters (the received
    // nodeFilter and the type show/hide filter) write FILTERED_OUT here instead of
    // removing nodes; selection, hover, search and focus write their own bits.
    highlight: crate::highlight::HighlightMask,
    // Node-mesh LOD: the impostor-tier buffer from the last LOD build and the
    // gem-tier ids it chose (hysteresis input for the next build).
    impostor_buf: Vec<f32>,
    // Edge LOD: ribbon-tier buffer from the last edge LOD build.
    ribbon_buf: Vec<f32>,
    // Pack plans (render_store_pack.rs): bumped by every mutation that can
    // change an instance's look or the drawn set; plans are reused only while
    // it is unchanged.
    visual_epoch: u64,
    /// Bumped when a node may have got or lost its page ([`RenderStore::nodes_of_pages`]).
    pages_epoch: u64,
    /// Bumped when a node joins or leaves the faded pass. The plan follows that in place: the
    /// titles near the wearer change all the time, and packing everything anew for each is a hitch.
    fade_epoch: u64,
    node_plan: pack::NodePlan,
    edge_plan: pack::EdgePlan,
    scratch: pack::PackScratch,
    // Pack slots (ADR-2159 D4, XR phase-1 §7.7): two volumes fed by one connection pack
    // different id lists every frame. Each slot keeps its own plans and last-pack outputs so
    // they never invalidate each other; the fields above always hold the active slot's state
    // and every other slot is parked here. Slot 0 is the default, so callers that never pick
    // a slot behave exactly as before.
    active_slot: i64,
    parked_slots: HashMap<i64, PackSlot>,
}

/// Everything one pack owns: the drawn set the edge and beam filters read, the render ids and
/// positions the interaction ray reads, the tier buffers, the node and edge plans and their
/// scratch. Swapped in and out of [`RenderStore`] by [`RenderStore::select_pack_slot`] with
/// `mem::swap`, so a switch moves Vec headers and never copies or reallocates.
#[derive(Default)]
struct PackSlot {
    drawn: HashSet<u32>,
    render_ids: Vec<u32>,
    render_positions: Vec<[f32; 3]>,
    faded_buf: Vec<f32>,
    impostor_buf: Vec<f32>,
    ribbon_buf: Vec<f32>,
    node_plan: pack::NodePlan,
    edge_plan: pack::EdgePlan,
    scratch: pack::PackScratch,
}

/// Distinct query-variable palette colours before they cycle — matches the client
/// marker's `?v1`,`?v2`,… palette length.
pub const QUERY_PALETTE_LEN: u8 = 8;

/// Saturated overlay colour for a query variable, keyed by palette index. A
/// golden-ratio hue walk (like [`community_color`]) at full saturation/value so a
/// marked `?vN` node reads as deliberately highlighted, not organically coloured.
pub fn query_var_color(palette_idx: u8) -> [f32; 4] {
    let slot = (palette_idx % QUERY_PALETTE_LEN) as f32;
    let hue = ((slot as f64) * 0.618_033_988_75).fract() as f32;
    let rgb = hsv_to_rgb(hue, 0.85, 1.0);
    [rgb[0], rgb[1], rgb[2], 1.0]
}

/// Colour of a node on a directed cycle while the cycle overlay is on
/// (matches the desktop client's `#FF5722`).
pub const CYCLE_NODE_COLOR: [f32; 4] = [1.0, 0.341, 0.133, 1.0];

/// Factor the colour of a node OFF every cycle is scaled by while the overlay is on.
pub const CYCLE_DIM: f32 = 0.22;

impl RenderStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Switch the agent hover offset (active agents glide to a ring around the node they
    /// work on). Off draws every agent at its server position. Per viewer; default on.
    pub fn set_agent_offsets(&mut self, on: bool) {
        self.agent_offsets_off = !on;
    }

    pub fn agent_offsets(&self) -> bool {
        !self.agent_offsets_off
    }

    pub fn clear(&mut self) {
        self.id_index.clear();
        self.ids.clear();
        self.targets.clear();
        self.positions.clear();
        self.centrality.clear();
        self.color.clear();
        self.centrality_max = 0.0;
        self.drawn.clear();
        self.render_ids.clear();
        self.render_positions.clear();
        self.meta.clear();
        self.pages_epoch += 1;
        self.fold_hidden.clear();
        self.fold_remap.clear();
        self.fold_badge.clear();
        self.raw_fold_hidden.clear();
        self.raw_fold_members.clear();
        self.raw_fold_reps.clear();
        self.folding.clear();
        self.unfolding.clear();
        self.query_vars.clear();
        self.cycle_nodes = None;
        self.labelled.clear();
        self.label_alpha.clear();
        self.faded_buf.clear();
        self.edge_styles.clear();
        self.node_kind.clear();
        self.type_hidden = [false; 4];
        self.degree.clear();
        self.agent_registry.clear();
        self.agent_drift = Default::default();
        self.heat.clear();
        self.agent_anchors.clear();
        self.agent_actions_total = 0;
        self.agent_actions_stale = 0;
        self.agent_states_stale = 0;
        self.agent_expiries_total = 0;
        self.anomaly.clear();
        self.cluster.clear();
        self.community.clear();
        self.domain_hex.clear();
        self.domain_rgb_cache.clear();
        self.filter_inputs.clear();
        self.filter_hidden.clear();
        self.highlight.clear();
        self.filter_dirty = true;
        self.impostor_buf.clear();
        self.ribbon_buf.clear();
        // Parked slots hold the old id space's drawn sets and buffers: drop them.
        self.parked_slots.clear();
        self.touch();
    }

    /// Make `slot` the pack slot every following pack and last-pack read uses (see
    /// [`PackSlot`]). Selecting the active slot is free; a new slot starts empty and builds
    /// its plans on its first pack.
    pub fn select_pack_slot(&mut self, slot: i64) {
        if slot == self.active_slot {
            return;
        }
        let mut current = PackSlot::default();
        self.swap_pack_slot(&mut current);
        self.parked_slots.insert(self.active_slot, current);
        let mut next = self.parked_slots.remove(&slot).unwrap_or_default();
        self.swap_pack_slot(&mut next);
        self.active_slot = slot;
    }

    /// The slot packs currently go to.
    pub fn active_pack_slot(&self) -> i64 {
        self.active_slot
    }

    /// Forget a parked slot (its volume closed). Dropping the active slot only empties its
    /// outputs; it stays selected.
    pub fn drop_pack_slot(&mut self, slot: i64) {
        if slot == self.active_slot {
            let mut empty = PackSlot::default();
            self.swap_pack_slot(&mut empty);
        } else {
            self.parked_slots.remove(&slot);
        }
    }

    fn swap_pack_slot(&mut self, other: &mut PackSlot) {
        use std::mem::swap;
        swap(&mut self.drawn, &mut other.drawn);
        swap(&mut self.render_ids, &mut other.render_ids);
        swap(&mut self.render_positions, &mut other.render_positions);
        swap(&mut self.faded_buf, &mut other.faded_buf);
        swap(&mut self.impostor_buf, &mut other.impostor_buf);
        swap(&mut self.ribbon_buf, &mut other.ribbon_buf);
        swap(&mut self.node_plan, &mut other.node_plan);
        swap(&mut self.edge_plan, &mut other.edge_plan);
        swap(&mut self.scratch, &mut other.scratch);
    }

    /// Record a node's `file_size` (bytes) for the metadata size formula. Merges
    /// into the existing meta entry (creating an empty one if the label metadata
    /// has not arrived yet), so ordering of the two feeds does not matter.
    pub fn set_file_size(&mut self, node_id: u32, file_size: u64) {
        self.touch();
        self.meta.entry(node_id).or_default().file_size = file_size;
    }

    /// Recompute every node's degree (incident edge count) from the full directed
    /// pair list in one O(E) pass. Both endpoints of each pair gain one. Replaces
    /// any prior degrees — call on a fresh topology.
    pub fn compute_degrees(&mut self, pairs: &[i32]) {
        self.degree.clear();
        self.add_degrees(pairs);
    }

    /// Additively add degree from a pair list (used after an expansion merge so a
    /// newly-attached edge bumps both endpoints without a full recount).
    pub fn add_degrees(&mut self, pairs: &[i32]) {
        self.touch();
        self.domain_rgb_cache.clear();
        self.filter_dirty = self.node_filter.is_some();
        let n = pairs.len() / 2;
        for i in 0..n {
            let s = pairs[i * 2] as u32;
            let t = pairs[i * 2 + 1] as u32;
            *self.degree.entry(s).or_insert(0) += 1;
            *self.degree.entry(t).or_insert(0) += 1;
        }
    }

    /// Degree (incident edge count) for a node — 0 when unknown.
    pub fn degree_of(&self, node_id: u32) -> u32 {
        self.degree.get(&node_id).copied().unwrap_or(0)
    }

    /// `file_size` (bytes) for a node — 0 when unknown.
    fn file_size_of(&self, node_id: u32) -> u64 {
        self.meta.get(&node_id).map(|m| m.file_size).unwrap_or(0)
    }

    /// Desktop-parity node size (client `nodeScaling.ts`). `base` is the desktop
    /// `metadata.size` default (1.0 — the XR wire carries no generic size field).
    /// The desktop's additive `sqrt(degree)*connInfl + log(fileSize+1)*sizeInfl`
    /// becomes a VR-normalised MULTIPLIER over the retained centrality band, so a
    /// zero-metadata node (degree 0, no file) yields multiplier 1.0 and renders at
    /// exactly the previous size, while hubs/large files grow up to the cap. All
    /// per-node inputs are the node's OWN (a fold representative sizes by its own
    /// degree/file_size, never the collapsed group's). Result is clamped to
    /// `[scale_comp*size_lo*0.5, scale_comp*size_hi*META_SIZE_CAP_FACTOR]`.
    fn node_size(
        &self,
        id: u32,
        cen_norm: f32,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> f32 {
        let base = 1.0_f32;
        let degree = self.degree_of(id) as f32;
        let file_size = self.file_size_of(id) as f32;
        let meta_term =
            degree.sqrt() * META_CONN_INFLUENCE + (file_size + 1.0).ln() * META_SIZE_INFLUENCE;
        let meta_factor = base + meta_term * META_SIZE_NORM; // 1.0 for a zero-meta node
        let cen_lerp = size_lo + (size_hi - size_lo) * cen_norm.sqrt();
        let size = scale_comp * cen_lerp * meta_factor;
        let cap = scale_comp * size_hi * META_SIZE_CAP_FACTOR;
        let floor = scale_comp * size_lo * 0.5; // keep tiny nodes ray-pickable
        size.clamp(floor, cap)
    }

    /// A node's drawn size as a multiple of its volume's base radius: what the packer
    /// multiplies by, so labels can clear the sphere the user sees.
    pub fn drawn_scale_of(&self, id: u32, size_lo: f32, size_hi: f32) -> f32 {
        let cen_norm = if self.centrality_max > 0.0 {
            (self.centrality_of(id) / self.centrality_max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.node_size(id, cen_norm, 1.0, size_lo, size_hi)
    }

    /// Record a node's class code (0 knowledge / 1 ontology / 2 agent / 3 other)
    /// for the type show/hide filter. Set once from the decoded frame's node kind.
    pub fn set_node_kind(&mut self, node_id: u32, class_code: u8) {
        // Called for every node of every frame: only a real change invalidates.
        if self.node_kind.insert(node_id, class_code) != Some(class_code) {
            self.touch();
        }
    }

    // --- Agent-swarm data plane (Pillar 1-3, P1) --------------------------------

    /// Ingest one decoded `0x23 AGENT_ACTION` beam event. `source_agent_id` may
    /// carry the `AGENT_NODE_FLAG` high bit (the server stamps it); it is masked
    /// to node-id space for the registry key. An action is live evidence the agent
    /// is WORKING, so status is set accordingly; the target and action type are
    /// recorded for the hover glide (P2) and work beam (P3). `task` is the optional
    /// intent string extracted from the action payload (empty when absent) — it
    /// only overwrites a prior task line when non-empty, so a bare action never
    /// blanks a task set by the richer JSON `state` channel.
    /// # Precedence and expiry (ADR-2034)
    ///
    /// The two channels — binary `0x23` actions and the JSON `state` channel —
    /// are independent producers writing to one record, so "last writer wins by
    /// arrival order" is wrong: a delayed action could resurrect WORKING after a
    /// completion had already been reported. The contract is instead:
    ///
    /// * Both channels carry a position on the same wrapping server-millisecond
    ///   clock, compared with [`ts_is_newer`].
    /// * An update is applied only if it is **strictly newer than the newest
    ///   evidence already applied from either channel**
    ///   ([`AgentRec::evidence_ts`]). An out-of-order or replayed update is
    ///   dropped whole — it cannot change status, target, action type or task.
    /// * Evidence goes stale: [`expire_stale_agents`](Self::expire_stale_agents)
    ///   demotes a live status whose newest evidence is older than the TTL.
    ///
    /// Returns `true` when the action was applied, `false` when it was dropped
    /// as out of order.
    ///
    /// `source_agent_id` may carry the `AGENT_NODE_FLAG` high bit (the server
    /// stamps it); it is masked to node-id space for the registry key. An applied
    /// action is live evidence the agent is WORKING, so status is set accordingly;
    /// the target and action type are recorded for the hover glide (P2) and work
    /// beam (P3). `task` is the optional intent string extracted from the action
    /// payload (empty when absent) — it only overwrites a prior task line when
    /// non-empty, so a bare action never blanks a task set by the richer JSON
    /// `state` channel.
    pub fn record_agent_action(
        &mut self,
        source_agent_id: u32,
        target_node_id: u32,
        action_type: u8,
        timestamp: u32,
        task: &str,
    ) -> bool {
        let key = source_agent_id & NODE_ID_MASK;
        let rec = self.agent_registry.entry(key).or_default();
        rec.heard_ms = self.clock_ms;

        // Reordered completion / replayed action: an action older than the newest
        // evidence must not flip a reported completion back to WORKING.
        let known = rec.target_node_id != 0 || rec.last_action_ts != 0 || rec.last_state_ts != 0;
        if known && !ts_is_newer(timestamp, rec.evidence_ts()) {
            self.agent_actions_stale = self.agent_actions_stale.saturating_add(1);
            return false;
        }

        rec.target_node_id = target_node_id & NODE_ID_MASK;
        rec.action_type = action_type;
        rec.status = AGENT_WORKING;
        rec.waits = false;
        rec.last_action_ts = timestamp;
        rec.expired = false;
        if !task.is_empty() {
            rec.task = task.to_owned();
            rec.task_page = rec.target_node_id;
        }
        let now = self.clock_ms;
        self.heat.touch(target_node_id, now);
        self.agent_actions_total = self.agent_actions_total.saturating_add(1);
        true
    }

    /// Advance the local millisecond clock that attention heat decays on. Call
    /// once per frame before `build_node_buffer`; any monotonic origin works.
    pub fn set_clock_ms(&mut self, now_ms: f64) {
        self.clock_ms = now_ms;
    }

    /// Current normalised attention heat (0..1) of a node at the store clock.
    pub fn heat_of(&self, node_id: u32) -> f64 {
        self.heat.get_heat(node_id, self.clock_ms)
    }

    /// Turn attention heat on or off (off freezes accumulation and drops the tint).
    pub fn set_heat_enabled(&mut self, on: bool) {
        self.heat.configure(None, Some(on), None);
    }

    /// Drop entries that have cooled to nothing (call at ~1 Hz).
    pub fn sweep_heat(&mut self) -> usize {
        let now = self.clock_ms;
        self.heat.sweep(now)
    }

    /// Refine an agent's status + task line from the JSON `state` channel (or a
    /// GDScript caller that parsed it), treating the update as **current** —
    /// i.e. newer than every action already seen. Creates the record if the beam
    /// frame has not been seen yet. An empty `task` leaves the existing task line
    /// untouched.
    ///
    /// The JSON channel carries no timestamp of its own, so "current" is the only
    /// honest reading of an untimestamped update: it is the latest word as of its
    /// arrival. It therefore supersedes evidence already applied, while a *later*
    /// action still supersedes it. Use [`set_agent_state_at`](Self::set_agent_state_at)
    /// when the caller does have a server timestamp and needs strict ordering.
    pub fn set_agent_state(&mut self, agent_id: u32, status: &str, task: &str) -> bool {
        let key = agent_id & NODE_ID_MASK;
        let current = self
            .agent_registry
            .get(&key)
            .map(|r| r.evidence_ts())
            .unwrap_or(0);
        self.set_agent_state_at(agent_id, status, task, current)
    }

    /// Apply a JSON `state` update stamped at a known server time, subject to the
    /// same precedence rule as actions: it is dropped when it is older than the
    /// newest evidence already applied. Returns `true` when applied.
    ///
    /// Note the deliberate asymmetry with [`set_agent_state`](Self::set_agent_state):
    /// there, an equal timestamp still applies (an untimestamped update means
    /// "now"); here, an update must be at least as new as the existing evidence,
    /// so a genuinely older completion report loses to a newer action.
    pub fn set_agent_state_at(
        &mut self,
        agent_id: u32,
        status: &str,
        task: &str,
        timestamp: u32,
    ) -> bool {
        let key = agent_id & NODE_ID_MASK;
        let rec = self.agent_registry.entry(key).or_default();
        rec.heard_ms = self.clock_ms;
        let known = rec.target_node_id != 0 || rec.last_action_ts != 0 || rec.last_state_ts != 0;
        if known && timestamp != rec.evidence_ts() && !ts_is_newer(timestamp, rec.evidence_ts()) {
            self.agent_states_stale = self.agent_states_stale.saturating_add(1);
            return false;
        }
        rec.status = agent_status_code(status);
        rec.waits = rec.status == AGENT_BLOCKED;
        rec.last_state_ts = timestamp;
        rec.expired = false;
        if !task.is_empty() {
            rec.task = task.to_owned();
            rec.task_page = rec.target_node_id;
        }
        true
    }

    /// Demote agents whose newest evidence is older than `ttl_ms` at `now_ms`
    /// (ADR-2034). A live status (`WORKING`/`BLOCKED`) is only ever *derived*
    /// from evidence that has since gone stale, so holding it indefinitely
    /// renders a disconnected agent as permanently busy with a beam into a node
    /// it may have long since left. Demoted agents become `AGENT_IDLE` with no
    /// target, which removes the beam and stops the hover glide.
    ///
    /// Terminal `AGENT_DONE` is left alone: it is a reported outcome, not a live
    /// claim, so it does not decay. Returns the number of records demoted.
    pub fn expire_stale_agents(&mut self, now_ms: u32, ttl_ms: u32) -> usize {
        let mut demoted = 0usize;
        for rec in self.agent_registry.values_mut() {
            if rec.status != AGENT_WORKING && rec.status != AGENT_BLOCKED {
                continue;
            }
            let age = now_ms.wrapping_sub(rec.evidence_ts());
            // Guard against a clock that has not reached the evidence yet (a
            // future-stamped action): `age` would wrap to a huge value.
            if (age as i32) > 0 && age > ttl_ms {
                rec.status = AGENT_IDLE;
                rec.target_node_id = 0;
                rec.expired = true;
                demoted += 1;
            }
        }
        self.agent_expiries_total = self.agent_expiries_total.saturating_add(demoted as u64);
        demoted
    }

    /// Remove the agents no frame has named for [`AGENT_SILENCE_TTL_MS`], whatever their status,
    /// and return their ids (ADR-2266). It goes by the local store clock and not by the frames'
    /// timestamps, so one producer with a fast clock cannot make the others' agents vanish.
    pub fn retire_silent_agents(&mut self) -> Vec<u32> {
        let now = self.clock_ms;
        let silent: Vec<u32> = self
            .agent_registry
            .iter()
            .filter(|(_, rec)| now - rec.heard_ms > AGENT_SILENCE_TTL_MS)
            .map(|(&id, _)| id)
            .collect();
        if !silent.is_empty() {
            self.retire_agents(&silent);
        }
        silent
    }

    /// Total actions dropped as out of order since construction (ADR-2034 probe).
    pub fn agent_actions_stale(&self) -> u64 {
        self.agent_actions_stale
    }

    /// Total state updates dropped as out of order since construction.
    pub fn agent_states_stale(&self) -> u64 {
        self.agent_states_stale
    }

    /// Total agent records demoted by [`expire_stale_agents`](Self::expire_stale_agents).
    pub fn agent_expiries_total(&self) -> u64 {
        self.agent_expiries_total
    }

    /// Number of live agents in the registry (Agents roster size / diagnostics).
    pub fn agent_count(&self) -> usize {
        self.agent_registry.len()
    }

    /// Monotonic total of agent actions ever ingested — data-plane liveness counter.
    pub fn agent_actions_total(&self) -> u64 {
        self.agent_actions_total
    }

    /// Sorted list of live agent ids (stable roster order for the Agents place / tests).
    /// ADR-2135: an applied `0x23` action credits the vertex of its target's
    /// population (the node's wire-flag class: knowledge or ontology) to the
    /// acting agent's drift. Agent or unknown targets credit nothing.
    /// `now_s` is any monotonic clock in seconds.
    pub fn record_agent_drift(&mut self, source_agent_id: u32, target_node_id: u32, now_s: f64) {
        use visionclaw_tri_layout::Vertex;
        let vertex = match self.node_kind.get(&(target_node_id & NODE_ID_MASK)) {
            Some(&KIND_KNOWLEDGE) => Vertex::Knowledge,
            Some(&KIND_ONTOLOGY) => Vertex::Ontology,
            _ => return,
        };
        self.agent_drift
            .record_action(source_agent_id & NODE_ID_MASK, vertex, now_s);
    }

    /// ADR-2135: a `memory_flash` credits the memory vertex — to the named
    /// agent, or shared equally by every agent in the registry.
    pub fn record_memory_drift(&mut self, agent_id: Option<u32>, now_s: f64) {
        let all = self.agent_ids();
        self.agent_drift
            .record_memory(agent_id.map(|a| a & NODE_ID_MASK), &all, now_s);
    }

    /// Ease every agent's drift to `now_s`, dropping agents that are home.
    pub fn step_agent_drift(&mut self, now_s: f64) {
        self.agent_drift.step(now_s);
    }

    /// An agent's drift offset from the triangle centroid (server space);
    /// zero when idle. The layout is always separated (ADR-2135).
    pub fn agent_drift_offset(&self, agent_id: u32) -> [f32; 3] {
        let frame = visionclaw_tri_layout::TriangleFrame::separated();
        self.agent_drift.offset(agent_id & NODE_ID_MASK, &frame)
    }

    pub fn agent_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.agent_registry.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Read-only view of one agent's record (None if unknown).
    pub fn agent_rec(&self, agent_id: u32) -> Option<&AgentRec> {
        self.agent_registry.get(&(agent_id & NODE_ID_MASK))
    }

    /// Publish embodiment anchors (server space) for the given agents. Each
    /// `ids[i]` pairs with `positions[i]`; extra entries on either side are
    /// ignored. Ids may carry the agent flag bit. An anchor only matters for the
    /// beam origin — it never touches node positions or physics.
    pub fn set_agent_anchors(&mut self, ids: &[u32], positions: &[[f32; 3]]) {
        for (&id, &pos) in ids.iter().zip(positions.iter()) {
            if pos.iter().all(|c| c.is_finite()) {
                self.agent_anchors.insert(id & NODE_ID_MASK, pos);
            }
        }
    }

    /// Drop the embodiment anchor for one agent; its beam disappears (the anchor is the only
    /// beam source).
    pub fn clear_agent_anchor(&mut self, agent_id: u32) {
        self.agent_anchors.remove(&(agent_id & NODE_ID_MASK));
    }

    /// Anchor for an agent, if the scene has published one.
    pub fn agent_anchor(&self, agent_id: u32) -> Option<[f32; 3]> {
        self.agent_anchors.get(&(agent_id & NODE_ID_MASK)).copied()
    }

    /// Apply a `0x23` **state frame** (ADR-2142 amendment 2026-11-01): presence and state
    /// of a registry agent, from the server's real-agent producer. Unlike
    /// [`record_agent_action`](Self::record_agent_action) it is not work evidence: it adds
    /// no heat and no drift credit. `working`/`done` go through the timestamped state
    /// channel ([`set_agent_state_at`](Self::set_agent_state_at)); a non-zero target
    /// becomes the agent's work node; `name` labels it; `retired` removes it outright.
    /// Returns whether anything was applied.
    pub fn apply_agent_state_frame(
        &mut self,
        agent_id: u32,
        target_node_id: u32,
        state: &str,
        task: &str,
        name: &str,
        timestamp: u32,
    ) -> bool {
        if state == "retired" {
            return self.retire_agents(&[agent_id]) > 0;
        }
        if !self.set_agent_state_at(agent_id, state, task, timestamp) {
            return false;
        }
        let rec = self
            .agent_registry
            .entry(agent_id & NODE_ID_MASK)
            .or_default();
        if target_node_id != 0 {
            rec.target_node_id = target_node_id & NODE_ID_MASK;
            if !task.is_empty() {
                rec.task_page = rec.target_node_id;
            }
        }
        if !name.is_empty() {
            rec.name = name.to_owned();
        }
        true
    }

    /// After an applied `working` state frame that says the agent's last action was `quiet_s`
    /// seconds ago: nobody knows that it works, so it is shown as silent and not as at work.
    /// Any later action or state frame without that word ends it.
    pub fn set_agent_silent(&mut self, agent_id: u32, quiet_s: u32) {
        if quiet_s == 0 {
            return; // it has just acted
        }
        let now = self.clock_ms;
        if let Some(rec) = self.agent_registry.get_mut(&(agent_id & NODE_ID_MASK)) {
            if rec.status == AGENT_WORKING {
                rec.status = AGENT_NO_WORD;
                let since = now - f64::from(quiet_s) * 1_000.0;
                // A frame that was longer under way must not turn the minutes back.
                if (since - rec.silent_since_ms).abs() > 5_000.0 {
                    rec.silent_since_ms = since;
                }
            }
        }
    }

    /// Drops what an agent last said.
    pub fn forget_agent_task(&mut self, agent_id: u32) {
        if let Some(rec) = self.agent_registry.get_mut(&(agent_id & NODE_ID_MASK)) {
            rec.task.clear();
        }
    }

    /// After an applied `working` state frame that says the agent is blocked. Any later action or
    /// state frame without that word ends it.
    pub fn set_agent_blocked(&mut self, agent_id: u32) {
        if let Some(rec) = self.agent_registry.get_mut(&(agent_id & NODE_ID_MASK)) {
            if rec.status == AGENT_WORKING {
                rec.status = AGENT_BLOCKED;
                rec.waits = true;
            }
        }
    }

    /// What an agent's badge and roster row say it is doing: its task, or how long nothing has
    /// been heard from it.
    pub fn agent_line(&self, agent_id: u32) -> String {
        match self.agent_rec(agent_id) {
            Some(rec) if rec.status == AGENT_NO_WORD => {
                let minutes = ((self.clock_ms - rec.silent_since_ms) / 60_000.0).floor();
                if minutes >= 60.0 {
                    return "no word for over an hour".to_owned();
                }
                format!("no word for {} min", minutes.max(1.0))
            }
            // Nobody has told this headset what the agent needs: it joined later, or the agent's
            // roster said it. A keep-alive's name is no answer.
            Some(rec)
                if rec.status == AGENT_BLOCKED && (rec.task.is_empty() || rec.task == rec.name) =>
            {
                "blocked".to_owned()
            }
            Some(rec) => rec.task.clone(),
            None => String::new(),
        }
    }

    /// Remove agents from the registry outright (record + anchor). This is the
    /// lifecycle end for agents that will not come back: a `retired` frame, a stopped
    /// demo, or a long silence ([`retire_silent_agents`](Self::retire_silent_agents)).
    /// [`expire_stale_agents`](Self::expire_stale_agents) only demotes a live status.
    /// Returns how many records were actually removed.
    pub fn retire_agents(&mut self, ids: &[u32]) -> usize {
        let mut removed = 0usize;
        for &id in ids {
            let key = id & NODE_ID_MASK;
            if self.agent_registry.remove(&key).is_some() {
                removed += 1;
            }
            self.agent_anchors.remove(&key);
        }
        removed
    }

    /// Show or hide a whole node class (Wave 2, Feature 3). Out-of-range codes are
    /// ignored. Hidden-class nodes drop from `build_node_buffer`; their edges then
    /// fail the both-endpoints-drawn test in `build_edge_buffer` and disappear too.
    /// This is population scoping (Layers › Populations), the ADR-2179 P3 exception
    /// that ADR-2189 §5 keeps as removal; only the received nodeFilter greys out.
    pub fn set_type_visible(&mut self, class_code: u8, visible: bool) {
        self.touch();
        if let Some(slot) = self.type_hidden.get_mut(class_code as usize) {
            *slot = !visible;
        }
    }

    /// Whether a node class is currently visible (unknown/out-of-range ⇒ visible).
    pub fn is_type_visible(&self, class_code: u8) -> bool {
        match self.type_hidden.get(class_code as usize) {
            Some(&hidden) => !hidden,
            None => true,
        }
    }

    /// Whether the type show/hide filter (population scoping) removes this node. A
    /// node with no recorded kind is never removed (fail-open).
    fn type_excluded(&self, id: u32) -> bool {
        match self.node_kind.get(&id) {
            Some(&c) => !self.is_type_visible(c),
            None => false,
        }
    }

    /// Whether an interactive filter greys this node out (as of the last node pack).
    pub fn is_filtered_out(&self, id: u32) -> bool {
        self.id_index
            .get(&id)
            .is_some_and(|&slot| self.highlight.get(slot) & crate::highlight::FILTERED_OUT != 0)
    }

    /// Replace the per-edge style map from parallel `pairs`/`codes` (Feature 4).
    pub fn set_edge_styles(&mut self, pairs: &[i32], codes: &[u8]) {
        self.edge_styles.clear();
        self.merge_edge_styles(pairs, codes);
    }

    /// Additively register per-edge styles (used after an expansion merge) without
    /// dropping the existing map. `codes[i]` styles pair `(pairs[2i],pairs[2i+1])`.
    pub fn merge_edge_styles(&mut self, pairs: &[i32], codes: &[u8]) {
        self.touch();
        let n = (pairs.len() / 2).min(codes.len());
        for i in 0..n {
            let s = pairs[i * 2] as u32;
            let t = pairs[i * 2 + 1] as u32;
            self.edge_styles.insert((s, t), codes[i]);
        }
    }

    /// Style code for the edge between `s` and `t` (direction-insensitive lookup;
    /// 0 = untyped when unknown).
    fn edge_style_of(&self, s: u32, t: u32) -> u8 {
        self.edge_styles
            .get(&(s, t))
            .or_else(|| self.edge_styles.get(&(t, s)))
            .copied()
            .unwrap_or(0)
    }

    /// Mark a node as query variable `palette_idx` (recoloured + rim-flagged on the
    /// next `build_node_buffer`). Re-marking updates the palette slot.
    pub fn set_query_var(&mut self, node_id: u32, palette_idx: u8) {
        self.touch();
        self.query_vars.insert(node_id, palette_idx);
        self.recompute_effective_fold(); // marking lifts the node out of any fold
    }

    /// Unmark a node (restores its community colour on the next build). No-op when
    /// the node was not marked.
    pub fn clear_query_var(&mut self, node_id: u32) {
        self.touch();
        self.query_vars.remove(&node_id);
        self.recompute_effective_fold(); // unmarking re-folds it if the raw plan had it
    }

    /// Clear every query-variable mark (Clear Query).
    pub fn clear_query_vars(&mut self) {
        self.touch();
        self.query_vars.clear();
        self.recompute_effective_fold(); // all previously-lifted nodes re-fold
    }

    /// Whether a node is currently marked as a query variable.
    pub fn is_query_var(&self, node_id: u32) -> bool {
        self.query_vars.contains_key(&node_id)
    }

    /// Turn the directed-cycle overlay on for `ids` (the server's cyclic node ids).
    /// An empty slice still turns it on: every node dims, which is the honest
    /// picture of "no cycles".
    pub fn set_cycle_overlay(&mut self, ids: &[u32]) {
        self.touch();
        self.cycle_nodes = Some(ids.iter().copied().collect());
    }

    /// Turn the directed-cycle overlay off, restoring every node's own colour.
    pub fn clear_cycle_overlay(&mut self) {
        self.touch();
        self.cycle_nodes = None;
    }

    /// Whether the directed-cycle overlay is on.
    pub fn cycle_overlay_active(&self) -> bool {
        self.cycle_nodes.is_some()
    }

    /// Replace the set of nodes whose label overlay is showing (proximity or
    /// grab). A newly labelled node starts fading to [`LABEL_FADE_ALPHA`] on the
    /// next build; a node dropped from the set fades back and rejoins the opaque
    /// buffer once it reaches 1.0. Pass empty to fade everything back.
    pub fn set_labelled(&mut self, ids: &[u32]) {
        self.labelled.clear();
        self.labelled.extend(ids.iter().copied());
        let before = self.label_alpha.len();
        for &id in ids {
            self.label_alpha.entry(id).or_insert(1.0);
        }
        if self.label_alpha.len() != before {
            self.fade_epoch = self.fade_epoch.wrapping_add(1);
        }
    }

    /// Current label-fade alpha of a node: 1.0 unless it is labelled or still
    /// fading back.
    pub fn label_alpha_of(&self, node_id: u32) -> f32 {
        self.label_alpha.get(&node_id).copied().unwrap_or(1.0)
    }

    /// The transparent-pass node buffer packed by the last `build_node_buffer`:
    /// every labelled / fading node, same [`NODE_STRIDE`] layout, COLOR.a = alpha.
    pub fn faded_node_buffer(&self) -> &[f32] {
        &self.faded_buf
    }

    /// Advance every label fade one step (once per `build_node_buffer`).
    fn step_label_fades(&mut self) {
        let before = self.label_alpha.len();
        self.step_label_fades_inner();
        if self.label_alpha.len() != before {
            self.fade_epoch = self.fade_epoch.wrapping_add(1);
        }
    }

    fn step_label_fades_inner(&mut self) {
        let labelled = &self.labelled;
        self.label_alpha.retain(|id, a| {
            if labelled.contains(id) {
                *a = (*a - LABEL_FADE_STEP).max(LABEL_FADE_ALPHA);
                true
            } else {
                *a = (*a + LABEL_FADE_STEP).min(1.0);
                *a < 1.0
            }
        });
    }

    /// Apply a server fold plan. `hidden` are ids to suppress (L1); `members[i]`
    /// folds into `reps[i]` (L2/L3). The per-representative badge count is derived
    /// from the remap. Mismatched-length inputs are zipped to the shorter. Passing
    /// all-empty is equivalent to [`clear_fold_plan`](Self::clear_fold_plan).
    pub fn set_fold_plan(&mut self, hidden: &[u32], members: &[u32], reps: &[u32]) {
        // Retain the raw plan verbatim, then derive the effective state. Keeping the
        // raw plan lets a later query-var change re-derive without a refetch.
        self.raw_fold_hidden = hidden.to_vec();
        self.raw_fold_members = members.to_vec();
        self.raw_fold_reps = reps.to_vec();
        self.recompute_effective_fold();
    }

    /// Rebuild the effective fold state (`fold_hidden`/`fold_remap`/`fold_badge`)
    /// from the raw plan, applying the query-var lift-out: a query-marked node must
    /// never be folded away. The server's `?pinned=` promotion can't see the
    /// client-only `query_vars` marking, so reconcile it here. Idempotent and cheap
    /// (O(plan)); called on every fold-plan set AND every query-var change so
    /// clearing a mark re-folds its node with no server round-trip.
    fn recompute_effective_fold(&mut self) {
        self.touch();
        // Snapshot the previous effective remap to diff for animation transitions.
        let old_remap = std::mem::take(&mut self.fold_remap);

        self.fold_hidden.clear();
        for i in 0..self.raw_fold_hidden.len() {
            let id = self.raw_fold_hidden[i];
            if !self.query_vars.contains_key(&id) {
                self.fold_hidden.insert(id);
            }
        }
        self.fold_badge.clear();
        let n = self.raw_fold_members.len().min(self.raw_fold_reps.len());
        for i in 0..n {
            let m = self.raw_fold_members[i];
            let r = self.raw_fold_reps[i];
            // A representative must never be its own member (defensive: skip); a
            // query-marked member is lifted out of the fold, not collapsed.
            if m == r || self.query_vars.contains_key(&m) {
                continue;
            }
            self.fold_remap.insert(m, r);
            *self.fold_badge.entry(r).or_insert(0) += 1;
        }

        // --- Phase 3 animation transitions ---
        // Newly folded members (present now, absent before) lerp INTO their rep.
        for (&m, &r) in self.fold_remap.iter() {
            if !old_remap.contains_key(&m) {
                self.folding.insert(m, r);
                self.unfolding.remove(&m);
            }
        }
        // Newly unfolded members (present before, absent now) grow OUT of their old
        // representative: seed them at the rep's current position and let the hunt
        // ease them to their real target. Collect first (position mutation below
        // can't borrow `self` while iterating `old_remap`).
        let mut to_unfold: Vec<(u32, u32)> = Vec::new();
        for (&m, &old_r) in old_remap.iter() {
            if !self.fold_remap.contains_key(&m) {
                to_unfold.push((m, old_r));
            }
        }
        for (m, old_r) in to_unfold {
            let rp = self.raw_position_of(old_r);
            if let Some(&slot) = self.id_index.get(&m) {
                self.positions[slot] = rp;
            }
            self.folding.remove(&m);
            self.unfolding.insert(m);
        }
    }

    /// Fold badge count for a node — the number of members collapsed into it as a
    /// representative (0 for a plain node or when no fold is active). Drives the
    /// "(+N)" proximity-label suffix.
    pub fn badge_of(&self, node_id: u32) -> u32 {
        self.fold_badge.get(&node_id).copied().unwrap_or(0)
    }

    /// Clear any active fold plan (return to full density ∅), raw plan included.
    /// Routed through `recompute_effective_fold` so the members currently folded
    /// animate OUT (grow from their representative) rather than snapping back.
    pub fn clear_fold_plan(&mut self) {
        self.touch();
        self.raw_fold_hidden.clear();
        self.raw_fold_members.clear();
        self.raw_fold_reps.clear();
        self.recompute_effective_fold();
    }

    /// Representative a node id renders as under the active fold plan — itself when
    /// not a folded member.
    #[inline]
    fn fold_target(&self, id: u32) -> u32 {
        self.fold_remap.get(&id).copied().unwrap_or(id)
    }

    /// Edge-endpoint resolution under the fold plan: a member animating IN or OUT
    /// is drawn as itself, so its edges attach to the live member (they visibly
    /// shrink/grow through the transition); a fully-folded member reroutes to its
    /// representative. Steady-state ⇒ identical to [`fold_target`](Self::fold_target).
    #[inline]
    fn edge_endpoint(&self, id: u32) -> u32 {
        if self.folding.contains_key(&id) || self.unfolding.contains(&id) {
            id
        } else {
            self.fold_target(id)
        }
    }

    /// Map a ranked id list to its visible representatives under the active fold
    /// plan: drop L1-hidden ids, replace a folded member with its representative,
    /// and dedup while preserving order. Identity (and allocation-free clone of
    /// order) when no fold is active. Used by `nodes_near` so a
    /// folded member can never be a proximity-label target at an
    /// invisible position — the caller lands on the visible representative instead.
    fn canonical_visible(&self, ids: Vec<u32>) -> Vec<u32> {
        if self.fold_hidden.is_empty() && self.fold_remap.is_empty() {
            return ids;
        }
        let mut out = Vec::with_capacity(ids.len());
        let mut seen: HashSet<u32> = HashSet::new();
        for id in ids {
            if self.fold_hidden.contains(&id) {
                continue;
            }
            let rep = self.fold_target(id);
            if self.fold_hidden.contains(&rep) {
                continue;
            }
            if seen.insert(rep) {
                out.push(rep);
            }
        }
        out
    }

    /// Top `max` nodes by centrality (highest first), resolved to visible
    /// representatives under the active fold plan and deduped. Only nodes that
    /// carry a non-empty label are eligible — this drives the wand search-teleport
    /// "top labels" radial (Wave 2, Feature 2), which needs something to show.
    /// Stable id order breaks centrality ties.
    /// Order label candidates by priority (ADR-2186 D2, ADR-2188 D5): wire
    /// centrality first, then degree, then the smaller id. Drops unknown ids, nodes
    /// with no label and greyed-out nodes (ADR-2183 D3: greyed nodes get no label).
    /// The scene pins selected / hovered / held nodes ahead of this order itself.
    pub fn rank_label_candidates(&self, ids: &[u32]) -> Vec<u32> {
        let mut ranked: Vec<(f32, u32, u32)> = Vec::with_capacity(ids.len());
        let mut seen: HashSet<u32> = HashSet::with_capacity(ids.len());
        for &id in ids {
            let Some(&slot) = self.id_index.get(&id) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            if self.meta.get(&id).is_none_or(|m| m.label.is_empty()) {
                continue;
            }
            if self.highlight.level_of(slot) == crate::highlight::LEVEL_GREY {
                continue;
            }
            ranked.push((self.centrality[slot], self.degree_of(id), id));
        }
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(Ordering::Equal)
                .then(b.1.cmp(&a.1))
                .then(a.2.cmp(&b.2))
        });
        ranked.into_iter().map(|r| r.2).collect()
    }

    pub fn top_by_centrality(&self, max: usize) -> Vec<u32> {
        if max == 0 {
            return Vec::new();
        }
        let mut ranked: Vec<(f32, u32)> = Vec::with_capacity(self.ids.len());
        for slot in 0..self.ids.len() {
            let id = self.ids[slot];
            let has_label = self
                .meta
                .get(&id)
                .map(|m| !m.label.is_empty())
                .unwrap_or(false);
            if !has_label {
                continue;
            }
            ranked.push((self.centrality[slot], id));
        }
        // Highest centrality first; larger id first on a tie (stable, deterministic).
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.1.cmp(&a.1))
        });
        let ids: Vec<u32> = ranked.into_iter().map(|(_, id)| id).collect();
        let mut vis = self.canonical_visible(ids);
        vis.truncate(max);
        vis
    }

    /// Store a node's label metadata (from initialGraphLoad).
    pub fn set_meta(
        &mut self,
        node_id: u32,
        meta_id: String,
        label: String,
        node_type: String,
        detail: String,
    ) {
        self.touch();
        self.pages_epoch += 1;
        // Preserve any file_size already recorded (set_file_size can land before or
        // after the label metadata) so re-setting the label doesn't zero it.
        let file_size = self.meta.get(&node_id).map(|m| m.file_size).unwrap_or(0);
        self.meta.insert(
            node_id,
            NodeMeta {
                meta_id,
                label,
                node_type,
                detail,
                file_size,
            },
        );
    }

    /// Primary label for a node (empty string if unknown). An agent with no graph node
    /// (every swarm agent, ADR-2142) answers with the name its state frames carry.
    /// Forget the names of all nodes but `ids`: what a new topology leaves out is gone, or
    /// no longer for this user.
    pub fn keep_meta(&mut self, ids: &HashSet<u32>) {
        self.touch();
        self.pages_epoch += 1;
        self.meta.retain(|id, _| ids.contains(id));
    }

    pub fn label_of(&self, node_id: u32) -> String {
        if let Some(m) = self.meta.get(&node_id) {
            return m.label.clone();
        }
        self.agent_registry
            .get(&(node_id & NODE_ID_MASK))
            .map(|r| r.name.clone())
            .unwrap_or_default()
    }

    /// Slug source (metadata_id) for a node (empty if unknown); the double-click
    /// document view slugifies this, falling back to the label.
    pub fn meta_id_of(&self, node_id: u32) -> String {
        self.meta
            .get(&node_id)
            .map(|m| m.meta_id.clone())
            .unwrap_or_default()
    }

    /// The node that stands for the page `meta_id`, if the graph has it.
    pub fn node_of_page(&self, meta_id: &str) -> Option<u32> {
        (!meta_id.is_empty())
            .then(|| self.meta.iter().find(|(_, m)| m.meta_id == meta_id))
            .flatten()
            .map(|(&id, _)| id)
    }

    /// Unchanged for as long as [`nodes_of_pages`](Self::nodes_of_pages) would answer the same.
    pub fn pages_epoch(&self) -> u64 {
        self.pages_epoch
    }

    /// The nodes that stand for each of `pages`, by id. Several may: a page and what the ontology
    /// has of it. One pass over all names, so ask only when [`pages_epoch`](Self::pages_epoch) moved.
    pub fn nodes_of_pages(&self, pages: &[String]) -> Vec<Vec<u32>> {
        let mut found = vec![Vec::new(); pages.len()];
        for (&id, meta) in &self.meta {
            for (page, nodes) in pages.iter().zip(&mut found) {
                if meta.meta_id == *page {
                    nodes.push(id);
                }
            }
        }
        found.iter_mut().for_each(|nodes| nodes.sort_unstable());
        found
    }

    /// Whether `node_id` itself is drawn in pack slot `slot`, and not another node it is folded into.
    pub fn is_itself_drawn(&self, slot: i64, node_id: u32) -> bool {
        self.edge_endpoint(node_id) == node_id && self.is_drawn_in_slot(slot, node_id)
    }

    /// Secondary detail line: node type and one metadata value, joined by " · ".
    /// Empty when neither is known.
    pub fn detail_of(&self, node_id: u32) -> String {
        match self.meta.get(&node_id) {
            None => String::new(),
            Some(m) => {
                let mut parts: Vec<&str> = Vec::new();
                if !m.node_type.is_empty() {
                    parts.push(&m.node_type);
                }
                if !m.detail.is_empty() {
                    parts.push(&m.detail);
                }
                parts.join(" · ")
            }
        }
    }

    /// Centrality for a node id (0.0 if unknown) — used to rank the nodes a spoken name matches.
    fn centrality_of(&self, node_id: u32) -> f32 {
        self.id_index
            .get(&node_id)
            .map(|&s| self.centrality[s])
            .unwrap_or(0.0)
    }

    /// Whether the node has a place and no fold, type switch or filter hides it.
    pub fn on_screen(&self, id: u32) -> bool {
        self.id_index.contains_key(&id)
            && !self.fold_hidden.contains(&id)
            && self.fold_target(id) == id
            && !self.type_excluded(id)
            && !self.is_filtered_out(id)
    }

    /// The nodes of `classes` (a class bit mask, as the volumes use) that a spoken name
    /// means (ADR-2262). It looks through what is on screen: labels this client was sent,
    /// of nodes that have a place and that no fold, type switch or filter hides.
    pub fn find_named(
        &self,
        name: &str,
        class_of: impl Fn(u32) -> bool,
    ) -> crate::voice_command::Found {
        let labels = self
            .meta
            .iter()
            .filter(|(&id, _)| class_of(id) && self.on_screen(id));
        crate::voice_command::find(
            name,
            labels.map(|(&id, m)| (id, m.label.as_str(), self.centrality_of(id))),
        )
    }

    /// Ids of nodes within `radius` (server space) of `center`, nearest first,
    /// capped at `max`. A plain O(N) scan — fine at 13k for a few-Hz query.
    pub fn nodes_near(&self, center: [f32; 3], radius: f32, max: usize) -> Vec<u32> {
        self.nodes_near_where(center, radius, max, |_| true)
    }

    /// [`Self::nodes_near`] over the nodes `keep` accepts. The filter runs before the
    /// cap, so a crowd of rejected nodes near `center` cannot starve the others.
    pub fn nodes_near_where(
        &self,
        center: [f32; 3],
        radius: f32,
        max: usize,
        keep: impl Fn(u32) -> bool,
    ) -> Vec<u32> {
        let r2 = radius * radius;
        let mut hits: Vec<(f32, u32)> = Vec::new();
        for slot in 0..self.ids.len() {
            let p = self.positions[slot];
            let dx = p[0] - center[0];
            let dy = p[1] - center[1];
            let dz = p[2] - center[2];
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 <= r2 {
                hits.push((d2, self.ids[slot]));
            }
        }
        hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        // Canonicalise through the fold plan (member → visible representative,
        // hidden dropped, deduped) BEFORE the cap, so a folded cluster contributes
        // its representative once and the cap isn't spent on invisible members.
        let ranked: Vec<u32> = hits.into_iter().map(|(_, id)| id).collect();
        let mut vis = self.canonical_visible(ranked);
        vis.retain(|&id| keep(id));
        vis.truncate(max);
        vis
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Insert or update a node from a decoded frame. New ids seed their render
    /// position at the target (no ease-in from origin); existing ids only move
    /// their target — the hunt eases the render position toward it.
    pub fn upsert(
        &mut self,
        node_id: u32,
        position: [f32; 3],
        community_id: u32,
        anomaly: f32,
        centrality: f32,
    ) {
        match self.id_index.get(&node_id).copied() {
            Some(slot) => {
                self.targets[slot] = position;
                // Analytics repeat on every broadcast: only a real change recolours
                // or invalidates the pack plans (position-only frames stay cheap).
                if self.community[slot] != community_id
                    || self.anomaly[slot] != anomaly
                    || self.centrality[slot] != centrality
                {
                    self.centrality[slot] = centrality;
                    self.color[slot] = community_color(community_id, anomaly);
                    self.anomaly[slot] = anomaly;
                    self.community[slot] = community_id;
                    self.touch();
                }
            }
            None => {
                let slot = self.ids.len();
                self.id_index.insert(node_id, slot);
                self.ids.push(node_id);
                self.targets.push(position);
                self.positions.push(position);
                self.centrality.push(centrality);
                self.color.push(community_color(community_id, anomaly));
                self.anomaly.push(anomaly);
                self.cluster.push(0);
                self.community.push(community_id);
                self.filter_dirty |= self.node_filter.is_some();
                self.touch();
            }
        }
        if centrality > self.centrality_max {
            self.centrality_max = centrality;
            self.touch();
        }
    }

    /// Ease every render position toward its target. The grabbed node (if any) is
    /// pinned to `grab_pos` (server space) so it tracks the hand exactly.
    pub fn hunt(&mut self, ease: f32, grab_id: Option<u32>, grab_pos: [f32; 3]) {
        match grab_id {
            Some(id) => self.hunt_grabs(ease, &[(id, grab_pos)]),
            None => self.hunt_grabs(ease, &[]),
        }
    }

    /// `hunt` for any number of held nodes (one per hand): each `(id, pos)` in
    /// `grabs` is pinned to its server-space `pos`, every other node eases. An id
    /// the store does not hold is ignored.
    pub fn hunt_grabs(&mut self, ease: f32, grabs: &[(u32, [f32; 3])]) {
        // Fold-in members ease toward their representative's CURRENT position, not
        // their own server target. Snapshot rep positions first so the per-slot
        // mutation below doesn't clash with reading another slot.
        let rep_pos: HashMap<u32, [f32; 3]> = if self.folding.is_empty() {
            HashMap::new()
        } else {
            let reps: HashSet<u32> = self.folding.values().copied().collect();
            reps.into_iter()
                .map(|r| (r, self.raw_position_of(r)))
                .collect()
        };
        // Embodiment (Pillar 1): an active agent NODE eases toward a HOVER point near
        // the node it is working on, instead of its server layout target — so the
        // agent visibly glides to inhabit its work (and the beam origin follows it
        // home). Idle/done agents, and agents whose target position is unknown, keep
        // their server target (the proxemics/layout fallback). Snapshot the hover
        // points first (reads other slots) to avoid clashing with the per-slot write.
        let hover: HashMap<u32, [f32; 3]> =
            if self.agent_registry.is_empty() || self.agent_offsets_off {
                HashMap::new()
            } else {
                let mut m = HashMap::new();
                for (&aid, rec) in &self.agent_registry {
                    if !Self::beam_active(rec.status) || rec.target_node_id == 0 {
                        continue;
                    }
                    if !self.id_index.contains_key(&aid) {
                        continue; // agent has no node in the store — nothing to move
                    }
                    let target = self.edge_endpoint(rec.target_node_id);
                    if let Some(&ts) = self.id_index.get(&target) {
                        m.insert(
                            aid,
                            agent_hover_offset(self.positions[ts], aid, HOVER_RADIUS),
                        );
                    }
                }
                m
            };
        for slot in 0..self.ids.len() {
            let id = self.ids[slot];
            if let Some(&(_, grab_pos)) = grabs.iter().find(|(gid, _)| *gid == id) {
                self.positions[slot] = grab_pos;
                self.targets[slot] = grab_pos;
                continue;
            }
            let p = self.positions[slot];
            // Priority: a grabbed node is pinned (above); an active agent hovers at
            // its target; a member folding IN chases its representative; everything
            // else (incl. members folding OUT, seeded at the rep) eases to its target.
            let t = if let Some(&hp) = hover.get(&id) {
                hp
            } else {
                match self.folding.get(&id) {
                    Some(rep) => rep_pos.get(rep).copied().unwrap_or(p),
                    None => self.targets[slot],
                }
            };
            self.positions[slot] = [
                p[0] + (t[0] - p[0]) * ease,
                p[1] + (t[1] - p[1]) * ease,
                p[2] + (t[2] - p[2]) * ease,
            ];
        }
        // Prune arrived fold-in members (reached the rep → fully folded/hidden).
        if !self.folding.is_empty() {
            let arrived: Vec<u32> = self
                .folding
                .iter()
                .filter(|(&m, &r)| {
                    dist2(self.raw_position_of(m), self.raw_position_of(r)) < FOLD_ARRIVE_EPS2
                })
                .map(|(&m, _)| m)
                .collect();
            for m in arrived {
                self.folding.remove(&m);
            }
        }
        // Prune arrived fold-out members (reached their real target → plain node).
        if !self.unfolding.is_empty() {
            let done: Vec<u32> = self
                .unfolding
                .iter()
                .copied()
                .filter(|&m| match self.id_index.get(&m) {
                    Some(&slot) => {
                        dist2(self.positions[slot], self.targets[slot]) < FOLD_ARRIVE_EPS2
                    }
                    None => true, // unknown node — stop tracking
                })
                .collect();
            for m in done {
                self.unfolding.remove(&m);
            }
        }
    }

    /// Pack the node MultiMesh buffer for the drawn `ids` (in order). Records the
    /// drawn set + render positions for the edge builder and the interaction ray.
    /// Ids not present in the store are skipped (buffer shrinks accordingly).
    pub fn build_node_buffer(
        &mut self,
        ids: &[i32],
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> Vec<f32> {
        self.pack_nodes(ids, scale_comp, size_lo, size_hi);
        self.scratch.node_buf.clone()
    }

    /// The full node pack: every drawn id through `emit_node`. The pack plan
    /// (`render_store_pack.rs`) is derived from its output and replays it while
    /// nothing but positions changes. Label fades and the filter are stepped by
    /// the caller (`pack_nodes`).
    fn full_node_pack(
        &mut self,
        ids: &[i32],
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> Vec<f32> {
        self.drawn.clear();
        self.render_ids.clear();
        self.render_positions.clear();
        let mut faded = std::mem::take(&mut self.faded_buf);
        faded.clear();
        let mut buf = Vec::with_capacity(ids.len() * NODE_STRIDE);
        for &raw in ids {
            let id0 = raw as u32;
            // L1-hidden ids never draw. Otherwise resolve the fold state:
            //  * a member folding IN draws IN TRANSIT (as itself) alongside its
            //    representative destination;
            //  * a fully-folded member is replaced by its representative (promotion
            //    — this injects the rep even when the budget picked only members);
            //  * everything else (plain nodes, and members folding OUT which are no
            //    longer remapped) draws as itself.
            // `emit_node` dedups via the drawn set and applies the type filter.
            if self.fold_hidden.contains(&id0) {
                continue;
            }
            if let Some(&rep) = self.folding.get(&id0) {
                self.emit_node(rep, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
                self.emit_node(id0, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
            } else if let Some(&rep) = self.fold_remap.get(&id0) {
                self.emit_node(rep, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
            } else {
                self.emit_node(id0, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
            }
        }
        // Guarantee in-transit fold animations stay visible even if the LOD budget
        // dropped the member and/or its representative from `ids` this frame.
        if !self.folding.is_empty() || !self.unfolding.is_empty() {
            let folding: Vec<(u32, u32)> = self.folding.iter().map(|(&m, &r)| (m, r)).collect();
            for (m, r) in folding {
                self.emit_node(r, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
                self.emit_node(m, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
            }
            let unfolding: Vec<u32> = self.unfolding.iter().copied().collect();
            for m in unfolding {
                self.emit_node(m, &mut buf, &mut faded, scale_comp, size_lo, size_hi);
            }
        }
        self.faded_buf = faded;
        buf
    }

    /// Append one node instance for `id` to `buf`, updating the drawn set + render
    /// arrays. No-op if the id is L1-hidden, type-scoped out, already drawn this build,
    /// or absent from the store. A node the received filter excludes IS packed; the
    /// highlight mask greys it (ADR-2188 D4). Shared by the fold-aware draw path so a
    /// representative and its in-transit members are packed uniformly. A node with
    /// a live label fade is packed into `faded` (transparent pass, COLOR.a = its
    /// alpha) instead of `buf`; it still enters the drawn set and render arrays so
    /// edges attach and the interaction ray can hit it.
    fn emit_node(
        &mut self,
        id: u32,
        buf: &mut Vec<f32>,
        faded: &mut Vec<f32>,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) {
        if self.fold_hidden.contains(&id) || self.type_excluded(id) || self.drawn.contains(&id) {
            return;
        }
        let Some(&slot) = self.id_index.get(&id) else {
            return;
        };
        let pos = self.positions[slot];
        let cen_norm = if self.centrality_max > 0.0 {
            (self.centrality[slot] / self.centrality_max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Desktop-parity size from this node's OWN degree + file_size, with the
        // centrality band retained as a multiplier (centrality also rides the halo
        // custom.r channel below). `id` is already the fold representative here, so
        // a rep sizes by its own metadata, not the collapsed group's.
        let size = self.node_size(id, cen_norm, scale_comp, size_lo, size_hi);
        // INSTANCE_CUSTOM: r = centrality halo tell, g = fold badge count
        // ("N collapsed" on a representative; 0 for a plain node), b = query flag.
        let badge = self.fold_badge.get(&id).copied().unwrap_or(0) as f32;
        let (mut col, query_flag) = match self.query_vars.get(&id) {
            Some(&palette_idx) => (query_var_color(palette_idx), 1.0),
            None => (self.base_color(slot, id), 0.0),
        };
        // Status halo (Pillar 3): an agent node is coloured by its derived status
        // (working/blocked/done/idle) with a floored halo so it always reads as a
        // deliberate, glowing inhabitant — unless it is query-marked, which wins
        // (an explicit user selection outranks the ambient status tint).
        let mut halo = cen_norm;
        if query_flag == 0.0 {
            if let Some(rec) = self.agent_registry.get(&id) {
                col = agent_status_color(rec.status);
                halo = halo.max(AGENT_HALO_MIN);
            }
        }
        // Directed-cycle overlay: cycle members glow, everything else dims. Applied
        // after the agent tint so the overlay reads uniformly, but never over a
        // query-marked node (an explicit user selection outranks an ambient overlay).
        if let Some(cycles) = &self.cycle_nodes {
            if query_flag == 0.0 {
                if cycles.contains(&id) {
                    col = CYCLE_NODE_COLOR;
                    halo = halo.max(AGENT_HALO_MIN);
                } else {
                    col = [
                        col[0] * CYCLE_DIM,
                        col[1] * CYCLE_DIM,
                        col[2] * CYCLE_DIM,
                        col[3],
                    ];
                }
            }
        }
        // Attention heat is applied per frame in `live_tint` (render_store_pack.rs),
        // after this colour is cached by the pack plan: it decays with the clock
        // alone, so baking it here would freeze it while the plan is replayed.
        let target: &mut Vec<f32> = match self.label_alpha.get(&id) {
            Some(&a) => {
                col[3] = a;
                faded
            }
            None => buf,
        };
        target.extend_from_slice(&node_transform12(size, pos));
        target.extend_from_slice(&col);
        target.extend_from_slice(&[halo, badge, query_flag, 1.0]);
        self.drawn.insert(id);
        self.render_ids.push(id);
        self.render_positions.push(pos);
    }

    /// Pack the edge MultiMesh buffer for the ranked `pairs`. An edge is emitted
    /// only when both endpoints are in the drawn set and non-degenerate.
    pub fn build_edge_buffer(&self, pairs: &[i32], radius_comp: f32) -> Vec<f32> {
        self.pack_edges(pairs, radius_comp, None)
    }

    /// `build_edge_buffer` body; when `keys` is given, pushes one
    /// `(min(s,t) << 32 | max(s,t))` per emitted instance (edge-LOD hysteresis).
    fn pack_edges(
        &self,
        pairs: &[i32],
        radius_comp: f32,
        mut keys: Option<&mut Vec<u64>>,
    ) -> Vec<f32> {
        let mut buf = Vec::new();
        let n = pairs.len() / 2;
        // Fold plan: many member→member edges collapse onto the same
        // representative→representative pair. Dedup so a folded group draws one
        // cylinder per distinct representative pair, not one per hidden member edge.
        let has_fold =
            !self.fold_remap.is_empty() || !self.folding.is_empty() || !self.unfolding.is_empty();
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        for i in 0..n {
            // Style is keyed by the ORIGINAL (pre-remap) endpoints so a folded
            // rep→rep edge inherits the style of the member edge it stands in for.
            let os = pairs[i * 2] as u32;
            let ot = pairs[i * 2 + 1] as u32;
            // Re-route each endpoint through the fold remap BEFORE the drawn test,
            // so edges of hidden members attach to their representative instead of
            // vanishing. A member currently animating IN/OUT is drawn as itself, so
            // its edges follow the live member (they visibly shrink/grow) rather
            // than snapping to the representative.
            let s = self.edge_endpoint(os);
            let t = self.edge_endpoint(ot);
            // Intra-group edge (both endpoints fold to the same representative)
            // has no length — drop it.
            if s == t {
                continue;
            }
            if has_fold {
                let key = if s < t { (s, t) } else { (t, s) };
                if !seen.insert(key) {
                    continue;
                }
            }
            if !self.is_drawn(s) || !self.is_drawn(t) {
                continue;
            }
            let (Some(&ss), Some(&ts)) = (self.id_index.get(&s), self.id_index.get(&t)) else {
                continue;
            };
            if let Some(tf) = edge_transform12(self.positions[ss], self.positions[ts], radius_comp)
            {
                // 12 transform + 4 INSTANCE_CUSTOM: r = greyed (ADR-2188 D4: an
                // endpoint is filtered out), g/b reserved (0), a = relation style code
                // (0 untyped / 1 typed / 2 subclass) for the edge shader.
                let style = self.edge_style_of(os, ot) as f32;
                buf.extend_from_slice(&tf);
                buf.extend_from_slice(&[
                    crate::highlight::edge_grey(&self.highlight, ss, ts),
                    0.0,
                    0.0,
                    style,
                ]);
                if let Some(k) = keys.as_deref_mut() {
                    let (a, b) = if s < t { (s, t) } else { (t, s) };
                    k.push(((a as u64) << 32) | b as u64);
                }
            }
        }
        buf
    }

    /// Whether an agent's status warrants a live work beam. A beam is the visible
    /// "this agent is acting on that node" affordance (Pillar 2), so it renders
    /// while the agent is `WORKING` or `BLOCKED` (stalled but still owning a
    /// target); `IDLE`/`DONE` agents draw no beam.
    fn beam_active(status: u8) -> bool {
        status == AGENT_WORKING || status == AGENT_BLOCKED
    }

    /// Pack the **work-beam** MultiMesh buffer (Pillar 2, P3): one cylinder per
    /// active agent→target-node link, ready for the restyled `edge_flow`
    /// (`agent_beam`) material on the reserved `AgentMulti` MultiMesh. Stride 16
    /// (12 transform + 4 INSTANCE_CUSTOM: **r = AgentActionType code, g/b = beam
    /// taper at the target/agent end** — the desktop's `semanticEncoding.ts`
    /// colour and shape — and **a = agent status code** so the beam shader
    /// slows and dims a blocked agent's stream).
    ///
    /// The beam's source is the agent's embodiment anchor, published by the scene
    /// ([`set_agent_anchors`](Self::set_agent_anchors)), and nothing else. An agent is not a
    /// graph node, so its id is never looked up in `id_index`: a registry id that happens to
    /// equal a node id must not start a beam on that node. An agent with no anchor yet has no
    /// beam. `target_node_id` is a plain graph node, so `id_index` resolves it. The
    /// cylinder's local Y runs agent→target, so the shader's pulse flows from the agent toward
    /// the node it is working on. Agents whose source or target is not yet known, or whose
    /// endpoints coincide, are skipped. Pure/per-frame — GDScript does one buffer assignment.
    pub fn build_beam_buffer(&self, radius_comp: f32) -> Vec<f32> {
        let mut buf = Vec::new();
        for (&agent_id, rec) in &self.agent_registry {
            if !Self::beam_active(rec.status) || rec.target_node_id == 0 {
                continue;
            }
            // Resolve the target through the fold plan (a folded member's beam must
            // land on its representative, not a hidden member) and require the
            // resolved target to be actually DRAWN — `drawn` already encodes the
            // fold plan, the type-visibility filter, and the LOD budget, exactly as
            // build_edge_buffer's gate. This stops a hidden/folded/culled target
            // from receiving a beam into empty space.
            let target = self.edge_endpoint(rec.target_node_id);
            if !self.is_drawn(target) {
                continue;
            }
            let Some(&ts) = self.id_index.get(&target) else {
                continue;
            };
            let Some(&source) = self.agent_anchors.get(&agent_id) else {
                continue;
            };
            if let Some(tf) = edge_transform12(source, self.positions[ts], radius_comp) {
                buf.extend_from_slice(&tf);
                // r = action code, g/b = target/agent taper (desktop semantic
                // encoding); a = status. Still 16 floats per instance.
                let [code, top, bottom] = crate::semantic::beam_custom_rgb(rec.action_type as u32);
                buf.extend_from_slice(&[code, top, bottom, rec.status as f32]);
            }
        }
        buf
    }

    /// Pack a **semantic-plane** node buffer: the given `ids` at their stored
    /// positions lifted by `y_offset` (server space). Unlike `build_node_buffer`
    /// this is a clean, ephemeral copy for a query result subgraph — it applies
    /// NEITHER the fold plan NOR the query-variable overlay, does not touch the
    /// drawn set, and colours by community only. Ids absent from the store are
    /// skipped. INSTANCE_CUSTOM is `[cen_norm, 0, 0, 1]`.
    pub fn build_plane_node_buffer(
        &self,
        ids: &[i32],
        y_offset: f32,
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
    ) -> Vec<f32> {
        let mut buf = Vec::with_capacity(ids.len() * NODE_STRIDE);
        for &raw in ids {
            let id = raw as u32;
            let Some(&slot) = self.id_index.get(&id) else {
                continue;
            };
            let mut pos = self.positions[slot];
            pos[1] += y_offset;
            let cen_norm = if self.centrality_max > 0.0 {
                (self.centrality[slot] / self.centrality_max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let size = scale_comp * (size_lo + (size_hi - size_lo) * cen_norm.sqrt());
            buf.extend_from_slice(&node_transform12(size, pos));
            buf.extend_from_slice(&self.color[slot]);
            buf.extend_from_slice(&[cen_norm, 0.0, 0.0, 1.0]);
        }
        buf
    }

    /// Pack a **semantic-plane** edge buffer: the given directed `pairs` at their
    /// stored endpoint positions lifted by `y_offset`. No fold remap, no drawn
    /// filter (a result subgraph draws its own edges regardless of the main LOD);
    /// degenerate/unknown edges are skipped.
    pub fn build_plane_edge_buffer(
        &self,
        pairs: &[i32],
        y_offset: f32,
        radius_comp: f32,
    ) -> Vec<f32> {
        let mut buf = Vec::new();
        let n = pairs.len() / 2;
        for i in 0..n {
            let s = pairs[i * 2] as u32;
            let t = pairs[i * 2 + 1] as u32;
            let (Some(&ss), Some(&ts)) = (self.id_index.get(&s), self.id_index.get(&t)) else {
                continue;
            };
            let mut a = self.positions[ss];
            let mut b = self.positions[ts];
            a[1] += y_offset;
            b[1] += y_offset;
            if let Some(tf) = edge_transform12(a, b, radius_comp) {
                buf.extend_from_slice(&tf);
            }
        }
        buf
    }

    /// Ids drawn by the last `build_node_buffer`, for the interaction ray.
    pub fn render_ids(&self) -> &[u32] {
        &self.render_ids
    }

    /// Render (server-space) positions parallel to [`render_ids`](Self::render_ids).
    pub fn render_positions(&self) -> &[[f32; 3]] {
        &self.render_positions
    }

    /// Box `[min, max]` of the nodes the last pack of the active slot drew, from the positions it
    /// has just written: no look-up per node, unlike `full_aabb_of`. `None` when it drew none.
    pub fn drawn_aabb(&self) -> Option<[f32; 6]> {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.render_positions {
            if !p.iter().all(|c| c.is_finite()) {
                continue;
            }
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        (lo[0] <= hi[0]).then_some([lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
    }

    /// Ids drawn by the last node pack into pack slot `slot`, read without selecting it (the
    /// per-volume interaction ray, ADR-2159 D4). The active slot reads the live fields; a
    /// parked slot reads its parked copy; a slot never packed, or dropped, reads empty.
    pub fn render_ids_for_slot(&self, slot: i64) -> &[u32] {
        if slot == self.active_slot {
            return &self.render_ids;
        }
        self.parked_slots
            .get(&slot)
            .map(|s| s.render_ids.as_slice())
            .unwrap_or(&[])
    }

    /// Render (server-space) positions parallel to
    /// [`render_ids_for_slot`](Self::render_ids_for_slot), read without selecting the slot.
    pub fn render_positions_for_slot(&self, slot: i64) -> &[[f32; 3]] {
        if slot == self.active_slot {
            return &self.render_positions;
        }
        self.parked_slots
            .get(&slot)
            .map(|s| s.render_positions.as_slice())
            .unwrap_or(&[])
    }

    /// Robust bounds of every node position (the desktop's `robustBounds`
    /// of the live buffer) with the separated layout folded out (ADR-2135,
    /// `cloud_frame::graph_bounds_for`): one graph's extent.
    pub fn graph_robust_bounds(&self) -> Option<crate::cloud_frame::RobustBounds> {
        crate::cloud_frame::graph_bounds_for(self.positions[..self.ids.len()].iter().copied())
    }

    /// All node ids currently in the store (slot order), for the LOD selection.
    pub fn all_ids(&self) -> &[u32] {
        &self.ids
    }

    /// Whether a node is DRAWN: the slot its edges attach to ([`edge_endpoint`](Self::edge_endpoint))
    /// is in the `drawn` set, which encodes the fold plan, the type-visibility filter and the
    /// LOD budget. The one drawn/visibility test: the edge pack, the edge plan, the beam pack
    /// and the link pack all ask it, so a hidden or culled end hides everything that ends on it.
    pub fn is_drawn(&self, node_id: u32) -> bool {
        self.is_drawn_in_slot(self.active_slot, node_id)
    }

    /// [`is_drawn`](Self::is_drawn) against the drawn set of pack slot `slot`: the active slot's
    /// set when it is the active one, else the parked one (an unknown slot has drawn nothing).
    /// The volumes of one connection pack into different slots of one store, so a link end asks
    /// its own volume's slot and not whichever slot packed last.
    pub fn is_drawn_in_slot(&self, slot: i64, node_id: u32) -> bool {
        let drawn = if slot == self.active_slot {
            Some(&self.drawn)
        } else {
            self.parked_slots.get(&slot).map(|p| &p.drawn)
        };
        drawn.is_some_and(|d| d.contains(&self.edge_endpoint(node_id)))
    }

    /// Where a node is DRAWN: the position of the slot its edges attach to
    /// ([`edge_endpoint`](Self::edge_endpoint)), so a fully folded member answers with
    /// its representative's position and a member animating in or out with its own.
    /// `None` when the store holds neither. This is the one answer to "where is this
    /// node drawn" for an edge end, a link end or a grab: the edge pack, the link pack
    /// and [`position_of`](Self::position_of) all read it.
    pub fn drawn_position_of(&self, node_id: u32) -> Option<[f32; 3]> {
        self.id_index
            .get(&self.edge_endpoint(node_id))
            .map(|&s| self.positions[s])
    }

    /// Current drawn position of a node (zeros if unknown) — used at grab start. Goes
    /// through the fold-aware resolver ([`drawn_position_of`](Self::drawn_position_of)).
    pub fn position_of(&self, node_id: u32) -> [f32; 3] {
        self.drawn_position_of(node_id).unwrap_or([0.0, 0.0, 0.0])
    }

    /// The node's own slot position, ignoring the fold plan. Only the fold animation
    /// itself needs this (it moves members toward their representative's slot); every
    /// reader of "where is it drawn" uses [`drawn_position_of`](Self::drawn_position_of).
    fn raw_position_of(&self, node_id: u32) -> [f32; 3] {
        self.id_index
            .get(&node_id)
            .map(|&s| self.positions[s])
            .unwrap_or([0.0, 0.0, 0.0])
    }
}

// --- Node-mesh LOD -----------------------------------------------------------
impl RenderStore {
    /// `build_node_buffer` split into LOD tiers (see `lod::split_node_tiers`):
    /// returns the gem-tier buffer and keeps the impostor tier for
    /// [`impostor_node_buffer`](Self::impostor_node_buffer). Labelled nodes stay
    /// in the faded full-mesh pass and count against `near_cap`. `cam` and
    /// `near_max_dist` are in server units (GraphRoot space). Every drawn node
    /// keeps its render position, so ray picking ignores the tier.
    #[allow(clippy::too_many_arguments)]
    pub fn build_node_buffer_lod(
        &mut self,
        ids: &[i32],
        scale_comp: f32,
        size_lo: f32,
        size_hi: f32,
        cam: [f32; 3],
        near_cap: usize,
        near_max_dist: f32,
    ) -> &[f32] {
        self.pack_nodes_lod(
            ids,
            scale_comp,
            size_lo,
            size_hi,
            cam,
            near_cap,
            near_max_dist,
        );
        &self.scratch.near_buf
    }

    /// Impostor-tier instances from the last `build_node_buffer_lod` (same
    /// 20-float layout as the node buffer).
    pub fn impostor_node_buffer(&self) -> &[f32] {
        &self.impostor_buf
    }

    /// `build_edge_buffer` split into LOD tiers: returns the cylinder tier (the
    /// `near_cap` edges whose midpoint is nearest `cam` within `near_max_dist`,
    /// server units) and keeps every other drawn edge for
    /// [`ribbon_edge_buffer`](Self::ribbon_edge_buffer). Both stay 16 floats per
    /// instance with the style code in custom `.a` (Invariant 3).
    pub fn build_edge_buffer_lod(
        &mut self,
        pairs: &[i32],
        radius_comp: f32,
        cam: [f32; 3],
        near_cap: usize,
        near_max_dist: f32,
    ) -> &[f32] {
        self.pack_edges_lod(pairs, radius_comp, cam, near_cap, near_max_dist);
        &self.scratch.edge_near_buf
    }

    /// Ribbon-tier edges from the last `build_edge_buffer_lod` (16-float stride).
    pub fn ribbon_edge_buffer(&self) -> &[f32] {
        &self.ribbon_buf
    }
}

// --- WP1 domain palette / WP2 received node filter / WP4 cluster hulls -------
//
// Kept in one block so the XR-parity work stays a hook-sized diff against the
// rest of the store. Colour precedence in `emit_node` is unchanged: query mark,
// then agent status, then this base colour (with the anomaly blend in both modes).
impl RenderStore {
    /// Select the node colour scheme (desktop default: domain).
    pub fn set_color_mode(&mut self, mode: crate::domain_palette::ColorMode) {
        self.touch();
        self.color_mode = mode;
    }

    pub fn color_mode(&self) -> crate::domain_palette::ColorMode {
        self.color_mode
    }

    /// Record a node's corpus domain (from `initialGraphLoad`). Order-independent
    /// with `upsert`: the colour resolves at pack time.
    pub fn set_node_domain(&mut self, node_id: u32, domain: &str) {
        self.touch();
        let hex = crate::domain_palette::domain_hex(Some(domain));
        self.domain_hex.insert(node_id, hex);
        self.domain_rgb_cache.remove(&node_id);
    }

    /// Whether any node carries a community id above 0. False before a run, and also
    /// after a run that found one community, whose id is 0.
    pub fn has_communities(&self) -> bool {
        self.community.iter().any(|&c| c != 0)
    }

    /// Server cluster id (V3 record offset 36) for the hull grouping.
    pub fn set_cluster(&mut self, node_id: u32, cluster_id: u32) {
        if let Some(&slot) = self.id_index.get(&node_id) {
            self.cluster[slot] = cluster_id;
        }
    }

    fn base_color(&mut self, slot: usize, id: u32) -> [f32; 4] {
        use crate::domain_palette::ColorMode;
        match self.color_mode {
            ColorMode::Community => self.color[slot],
            ColorMode::Codescape => {
                codescape_community_color(self.community[slot], self.anomaly[slot])
            }
            ColorMode::Domain => {
                let rgba = match self.domain_rgb_cache.get(&id) {
                    Some(&c) => c,
                    None => {
                        let degree = self.degree_of(id);
                        let hex = self
                            .domain_hex
                            .get(&id)
                            .copied()
                            .unwrap_or(crate::domain_palette::DEFAULT_DOMAIN_COLOR);
                        let c = crate::domain_palette::hex_node_color(hex, degree);
                        self.domain_rgb_cache.insert(id, c);
                        c
                    }
                };
                anomaly_blend(rgba, self.anomaly[slot])
            }
        }
    }

    /// Per-node filter inputs (quality / authority / linked_page) from topology.
    pub fn set_filter_inputs(&mut self, node_id: u32, inputs: crate::settings_sync::FilterInputs) {
        self.touch();
        self.filter_inputs.insert(node_id, inputs);
        self.filter_dirty |= self.node_filter.is_some();
    }

    /// Apply (or with `None`, clear) the received `nodeFilter`. Takes effect on
    /// the next `build_node_buffer`; agents are never filtered (the desktop and
    /// server filter graph nodes only).
    /// The filter received from the server (`settingsUpdated{nodeFilter}`). While the
    /// headset's quality toggle is on it stays underneath and takes over again when
    /// the toggle goes off.
    pub fn set_node_filter(&mut self, filter: Option<crate::settings_sync::NodeFilter>) {
        self.received_filter = filter;
        self.apply_effective_filter();
    }

    /// The headset's own quality toggle (audit A4, ADR-2183: predicates grey, removal
    /// is a separate opt-in). `Some` greys on the next node pack without waiting for
    /// the server; `None` restores the received filter, or no filter. Survives
    /// [`Self::clear`]: it is the operator's view state, not graph state.
    pub fn set_local_quality_filter(&mut self, filter: Option<crate::settings_sync::NodeFilter>) {
        self.local_quality = filter;
        self.apply_effective_filter();
    }

    /// The headset's quality toggle filter, when on.
    pub fn local_quality_filter(&self) -> Option<crate::settings_sync::NodeFilter> {
        self.local_quality
    }

    fn apply_effective_filter(&mut self) {
        let effective = self.local_quality.or(self.received_filter);
        if effective != self.node_filter {
            self.touch();
            self.node_filter = effective;
            self.filter_dirty = true;
        }
    }

    pub fn node_filter(&self) -> Option<crate::settings_sync::NodeFilter> {
        self.node_filter
    }

    /// Nodes the current filter hides (as of the last buffer build).
    pub fn filter_hidden_count(&self) -> usize {
        self.filter_hidden.len()
    }

    /// Recompute FILTERED_OUT for every node from the received filter (ADR-2188 D4).
    /// The type filter is scoping and removes instead (ADR-2189 §5). Event-driven:
    /// runs only when an input changed.
    pub(crate) fn refresh_filter(&mut self) {
        if !self.filter_dirty {
            return;
        }
        self.filter_dirty = false;
        self.filter_hidden.clear();
        let f = self.node_filter;
        for i in 0..self.ids.len() {
            let id = self.ids[i];
            let Some(&slot) = self.id_index.get(&id) else {
                continue;
            };
            // Agents are never filtered (desktop and server filter graph nodes only).
            let by_filter = match f {
                Some(f) if self.node_kind.get(&id) != Some(&KIND_AGENT) => {
                    let inp = self.filter_inputs.get(&id).copied().unwrap_or_default();
                    !f.passes(&inp)
                }
                _ => false,
            };
            if by_filter {
                self.filter_hidden.insert(id);
            }
            self.highlight
                .set_bit(slot, crate::highlight::FILTERED_OUT, by_filter);
        }
    }

    /// Replace `bit` (SELECTED, HOVERED, SEARCH_HIT or FOCUS_NEIGHBOUR) with exactly
    /// `ids`. FILTERED_OUT is owned by the filters and cannot be written here.
    /// Takes effect on the next pack without invalidating the pack plans: the mask
    /// is applied on the per-frame path (`highlight::apply`). Returns whether any
    /// byte changed.
    pub fn set_highlight_ids(&mut self, bit: u8, ids: &[u32]) -> bool {
        let bit = bit & crate::highlight::ALL & !crate::highlight::FILTERED_OUT;
        if bit == 0 {
            return false;
        }
        let before = self.highlight.version();
        // Clear only the slots that lose the bit, so an unchanged set is a no-op.
        let keep: HashSet<usize> = ids
            .iter()
            .filter_map(|id| self.id_index.get(id).copied())
            .collect();
        for slot in 0..self.positions.len() {
            let on = keep.contains(&slot);
            self.highlight.set_bit(slot, bit, on);
        }
        self.highlight.version() != before
    }

    /// Flag byte of a node (0 if unknown).
    pub fn highlight_flags_of(&self, id: u32) -> u8 {
        self.id_index
            .get(&id)
            .map_or(0, |&slot| self.highlight.get(slot))
    }

    /// ADR-2183 level of a node (normal if unknown).
    pub fn highlight_level_of(&self, id: u32) -> u8 {
        crate::highlight::level(self.highlight_flags_of(id))
    }

    /// Nodes an interactive filter currently greys out.
    pub fn filtered_out_count(&self) -> usize {
        self.highlight.count(crate::highlight::FILTERED_OUT)
    }

    /// Changes whenever any highlight byte changes.
    pub fn highlight_version(&self) -> u64 {
        self.highlight.version()
    }

    fn hull_points(&self) -> Vec<crate::hulls::HullPoint> {
        self.render_ids
            .iter()
            .zip(self.render_positions.iter())
            .filter_map(|(id, &pos)| {
                let slot = *self.id_index.get(id)?;
                // A greyed-out node is not part of the view's structure (ADR-2183).
                if self.highlight.level_of(slot) == crate::highlight::LEVEL_GREY {
                    return None;
                }
                Some(crate::hulls::HullPoint {
                    cluster_id: self.cluster[slot],
                    community_id: self.community[slot],
                    pos,
                })
            })
            .collect()
    }

    /// Hulls over the nodes drawn by the last `build_node_buffer`, so a hull never
    /// wraps nodes the user cannot see (LOD-, type- or filter-hidden).
    pub fn hull_mesh(
        &self,
        source: crate::hulls::HullSource,
        params: crate::hulls::HullParams,
    ) -> crate::hulls::HullMesh {
        if source == crate::hulls::HullSource::Off {
            return crate::hulls::HullMesh::default();
        }
        crate::hulls::build_hull_mesh(&self.hull_points(), source, params)
    }

    /// Fingerprint of the hull input at 1-server-unit resolution: the scene
    /// rebuilds the mesh only when this changes (positions settle → no rebuilds).
    pub fn hull_signature(
        &self,
        source: crate::hulls::HullSource,
        params: crate::hulls::HullParams,
    ) -> u64 {
        crate::hulls::input_signature(&self.hull_points(), source, params, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two volumes on one connection: alternating slots must produce exactly what two stores,
    /// each packing only its own volume, produce (ADR-2159 D4).
    #[test]
    fn pack_slots_alternate_without_disturbing_each_other() {
        use crate::perf_fixture::production_store;
        let mut shared = production_store(2_000, 3_000, 11);
        let mut only_a = production_store(2_000, 3_000, 11);
        let mut only_b = production_store(2_000, 3_000, 11);
        let half = shared.ids.len() / 2;
        let a: Vec<i32> = shared.ids[..half].to_vec();
        let b: Vec<i32> = shared.ids[half..].to_vec();
        let pairs = shared.pairs.clone();
        let cam = [0.0f32; 3];
        for frame in 0..6 {
            shared.advance(frame);
            only_a.advance(frame);
            only_b.advance(frame);
            for (slot, ids, solo) in [(1i64, &a, &mut only_a), (2i64, &b, &mut only_b)] {
                shared.store.select_pack_slot(slot);
                assert_eq!(shared.store.active_pack_slot(), slot);
                let n = shared
                    .store
                    .build_node_buffer_lod(ids, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY)
                    .to_vec();
                let e = shared
                    .store
                    .build_edge_buffer_lod(&pairs, 1.0, cam, 48, f32::INFINITY)
                    .to_vec();
                let n_solo = solo
                    .store
                    .build_node_buffer_lod(ids, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY)
                    .to_vec();
                let e_solo = solo
                    .store
                    .build_edge_buffer_lod(&pairs, 1.0, cam, 48, f32::INFINITY)
                    .to_vec();
                assert_eq!(n, n_solo, "slot {slot} frame {frame}: gem tier");
                assert_eq!(e, e_solo, "slot {slot} frame {frame}: cylinder tier");
                assert_eq!(
                    shared.store.impostor_node_buffer(),
                    solo.store.impostor_node_buffer()
                );
                assert_eq!(
                    shared.store.ribbon_edge_buffer(),
                    solo.store.ribbon_edge_buffer()
                );
                assert_eq!(
                    shared.store.render_ids(),
                    solo.store.render_ids(),
                    "ray ids per slot"
                );
            }
        }
        // Slot 0 (existing callers) is untouched by the others and clear() drops parked slots.
        shared.store.select_pack_slot(0);
        assert!(shared.store.render_ids().is_empty(), "slot 0 never packed");
        shared.store.clear();
        shared.store.select_pack_slot(1);
        assert!(
            shared.store.render_ids().is_empty(),
            "clear() dropped the parked slot"
        );
    }

    /// The per-slot readers return each slot's own last pack without selecting it, so the ray
    /// can read every volume after all of them packed (ADR-2159 D4).
    #[test]
    fn render_ids_for_slot_reads_parked_and_active_slots_without_switching() {
        use crate::perf_fixture::production_store;
        let mut shared = production_store(2_000, 3_000, 7);
        let mut only_a = production_store(2_000, 3_000, 7);
        let mut only_b = production_store(2_000, 3_000, 7);
        let half = shared.ids.len() / 2;
        let a: Vec<i32> = shared.ids[..half].to_vec();
        let b: Vec<i32> = shared.ids[half..].to_vec();
        let cam = [0.0f32; 3];
        for frame in 0..4 {
            shared.advance(frame);
            only_a.advance(frame);
            only_b.advance(frame);
            shared.store.select_pack_slot(1);
            shared
                .store
                .build_node_buffer_lod(&a, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY);
            shared.store.select_pack_slot(2);
            shared
                .store
                .build_node_buffer_lod(&b, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY);
            only_a
                .store
                .build_node_buffer_lod(&a, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY);
            only_b
                .store
                .build_node_buffer_lod(&b, 1.0, 0.7, 1.9, cam, 40, f32::INFINITY);
            // Slot 2 is active, slot 1 parked: both read as their solo stores.
            assert_eq!(shared.store.active_pack_slot(), 2);
            assert_eq!(
                shared.store.render_ids_for_slot(1),
                only_a.store.render_ids(),
                "frame {frame}: parked ids"
            );
            assert_eq!(
                shared.store.render_positions_for_slot(1),
                only_a.store.render_positions(),
                "frame {frame}: parked positions"
            );
            assert_eq!(
                shared.store.render_ids_for_slot(2),
                only_b.store.render_ids(),
                "frame {frame}: active ids"
            );
            assert_eq!(
                shared.store.render_positions_for_slot(2),
                only_b.store.render_positions(),
                "frame {frame}: active positions"
            );
            for slot in [1i64, 2] {
                assert_eq!(
                    shared.store.render_ids_for_slot(slot).len(),
                    shared.store.render_positions_for_slot(slot).len(),
                    "frame {frame} slot {slot}: ids and positions stay parallel on the plan path"
                );
                assert!(!shared.store.render_ids_for_slot(slot).is_empty());
            }
            // Reading never switches the slot.
            assert_eq!(shared.store.active_pack_slot(), 2);
        }
        assert!(
            shared.store.render_ids_for_slot(9).is_empty(),
            "unknown slot reads empty"
        );
        assert!(shared.store.render_positions_for_slot(9).is_empty());
        shared.store.drop_pack_slot(1);
        assert!(
            shared.store.render_ids_for_slot(1).is_empty(),
            "dropped slot reads empty"
        );
        assert!(shared.store.render_positions_for_slot(1).is_empty());
        shared.store.drop_pack_slot(2);
        assert!(
            shared.store.render_ids_for_slot(2).is_empty(),
            "dropped active slot reads empty"
        );
        assert_eq!(shared.store.active_pack_slot(), 2);
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn beam_buffer_emits_active_agents_only_with_status_in_custom_a() {
        let mut s = RenderStore::new();
        // Agent node 5 and its target node 20 both have positions on the wire.
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        // Agent 6 works on a target (30) whose position has NOT arrived yet.
        s.upsert(6, [1.0, 0.0, 0.0], 0, 0.0, 0.0);
        // A 0x23 action makes agent 5 WORKING on node 20, agent 6 on the unknown 30.
        s.record_agent_action(5, 20, 0, 100, "reading");
        s.record_agent_action(6, 30, 0, 100, "");
        // The scene publishes an embodiment anchor for each agent: the only beam source.
        s.set_agent_anchors(&[5, 6], &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        // Beams gate on the target being DRAWN; draw agent+target (30 is unknown so
        // it never enters the drawn set even if listed).
        s.build_node_buffer(&[5, 6, 20, 30], 1.0, 0.7, 1.9);

        let buf = s.build_beam_buffer(1.0);
        // Only agent 5 draws: agent 6's target (30) has no position / is not drawn.
        assert_eq!(buf.len(), EDGE_STRIDE_TYPED, "one beam, stride 16");
        // INSTANCE_CUSTOM.a (index 15) carries the status code = WORKING.
        assert!(approx(buf[15], AGENT_WORKING as f32));
        // INSTANCE_CUSTOM.rgb carries the desktop semantic encoding: action code 0
        // (Query) and its thin-probe taper (semanticEncoding.ts AGENT_ACTION_SHAPES).
        assert_eq!(
            &buf[12..15],
            &[0.0, 0.5, 0.5],
            "Query: code 0, 0.5/0.5 taper"
        );
        // A Create action widens into the node; a Delete narrows into it.
        s.record_agent_action(5, 20, 2, 200, "");
        assert_eq!(
            &s.build_beam_buffer(1.0)[12..15],
            &[2.0, 1.8, 0.4],
            "Create taper"
        );
        s.record_agent_action(5, 20, 3, 300, "");
        assert_eq!(
            &s.build_beam_buffer(1.0)[12..15],
            &[3.0, 0.3, 1.6],
            "Delete taper"
        );
        s.record_agent_action(5, 20, 0, 400, "");

        // DONE / IDLE agents draw no beam; BLOCKED still does (stalled but owning).
        s.set_agent_state(5, "done", "");
        assert!(s.build_beam_buffer(1.0).is_empty(), "done agent: no beam");
        s.set_agent_state(5, "blocked", "");
        let blocked = s.build_beam_buffer(1.0);
        assert_eq!(
            blocked.len(),
            EDGE_STRIDE_TYPED,
            "blocked agent still beams"
        );
        assert!(approx(blocked[15], AGENT_BLOCKED as f32));
    }

    #[test]
    fn attention_heat_brightens_touched_nodes_and_cools_with_the_half_life() {
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0); // agent
        s.upsert(20, [0.0, 4.0, 0.0], 3, 0.0, 0.0); // target
        s.upsert(21, [1.0, 4.0, 0.0], 3, 0.0, 0.0); // same community, untouched
        s.set_clock_ms(1_000.0);
        let base = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        let col = |buf: &[f32], i: usize| buf[i * NODE_STRIDE + 12..i * NODE_STRIDE + 15].to_vec();
        assert_eq!(
            col(&base, 0),
            col(&base, 1),
            "same community, same colour before any touch"
        );
        let edges_before = s.build_edge_buffer(&[20, 21], 1.0);

        // A 0x23 action on node 20 (KNOWLEDGE flag on the wire) heats it.
        assert!(s.record_agent_action(5, 0x4000_0000 | 20, 1, 100, ""));
        let hot = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        let (h, c) = (col(&hot, 0), col(&hot, 1));
        assert!(
            h[0] > c[0] || h[1] > c[1] || h[2] > c[2],
            "touched node is brighter: {h:?} vs {c:?}"
        );
        let ratio = |v: &[f32]| v[0] / v.iter().cloned().fold(f32::MIN, f32::max);
        assert!((ratio(&h) - ratio(&c)).abs() < 1e-4, "hue preserved");
        assert!(
            h.iter().all(|&x| x <= 1.0 + 1e-6),
            "never past full brightness"
        );
        assert_eq!(
            s.build_edge_buffer(&[20, 21], 1.0),
            edges_before,
            "edge buffer untouched (Invariant 3)"
        );
        assert!(s.heat_of(20) > 0.4);

        // A replayed (stale) action is dropped and adds no heat.
        let before = s.heat_of(20);
        assert!(!s.record_agent_action(5, 20, 1, 100, ""));
        assert_eq!(s.heat_of(20), before);

        // Five half-lives later it has nearly cooled; disabled heat reads nothing.
        s.set_clock_ms(1_000.0 + 5.0 * crate::attention::DEFAULT_HEAT_HALF_LIFE_MS);
        assert!(s.heat_of(20) < 0.03);
        s.set_heat_enabled(false);
        s.set_clock_ms(1_000.0);
        let off = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        assert_eq!(col(&off, 0), col(&off, 1), "heat off: no tint");
    }

    #[test]
    fn attention_heat_keeps_cooling_while_the_pack_plan_is_replayed() {
        // xr-graph's pack plan caches each drawn node's colour while only
        // positions change, so heat (which decays with the clock alone) must be
        // applied per frame on the plan path, not baked into the cached colour.
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [0.0, 4.0, 0.0], 3, 0.0, 0.0);
        s.upsert(21, [1.0, 4.0, 0.0], 3, 0.0, 0.0);
        s.set_clock_ms(1_000.0);
        assert!(s.record_agent_action(5, 0x4000_0000 | 20, 1, 100, ""));
        let col = |buf: &[f32], i: usize| buf[i * NODE_STRIDE + 12..i * NODE_STRIDE + 15].to_vec();
        let lum = |v: &[f32]| v.iter().sum::<f32>();
        let half = crate::attention::DEFAULT_HEAT_HALF_LIFE_MS;

        // Full-mesh path: hot, then (clock only) cooler, then back to base.
        let hot = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        s.set_clock_ms(1_000.0 + half);
        let warm = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        s.set_clock_ms(1_000.0 + 20.0 * half);
        let cold = s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9);
        assert!(
            lum(&col(&hot, 0)) > lum(&col(&warm, 0)) + 1e-4,
            "cools on a replayed plan: {:?} -> {:?}",
            col(&hot, 0),
            col(&warm, 0)
        );
        assert!(lum(&col(&warm, 0)) > lum(&col(&cold, 0)) + 1e-4);
        let (c0, c1) = (col(&cold, 0), col(&cold, 1));
        assert!(
            c0.iter().zip(&c1).all(|(a, b)| (a - b).abs() < 1e-3),
            "fully cooled = base colour: {c0:?} vs {c1:?}"
        );

        // LOD path (what the scene draws): same behaviour, and a re-touch
        // re-heats without any other change.
        s.set_clock_ms(2_000.0 + 20.0 * half);
        assert!(s.record_agent_action(5, 0x4000_0000 | 20, 1, 101, ""));
        let lod_hot = s
            .build_node_buffer_lod(&[20, 21], 1.0, 0.7, 1.9, [0.0; 3], 10, f32::INFINITY)
            .to_vec();
        s.set_clock_ms(2_000.0 + 21.0 * half);
        let lod_warm = s
            .build_node_buffer_lod(&[20, 21], 1.0, 0.7, 1.9, [0.0; 3], 10, f32::INFINITY)
            .to_vec();
        assert!(
            lum(&col(&lod_hot, 0)) > lum(&col(&lod_hot, 1)) + 1e-4,
            "re-touch heats on the LOD path"
        );
        assert!(
            lum(&col(&lod_hot, 0)) > lum(&col(&lod_warm, 0)) + 1e-4,
            "LOD path cools with the clock alone"
        );
    }

    #[test]
    fn attention_heat_is_applied_exactly_once_per_pack() {
        // Two branches moved the brighten from emit_node to live_tint in
        // parallel; a merge that kept both would double it. The drawn colour of
        // a heated node must equal its unheated base brightened ONCE.
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [0.0, 4.0, 0.0], 3, 0.0, 0.0);
        s.upsert(21, [1.0, 4.0, 0.0], 3, 0.0, 0.0); // same community = same base colour
        s.set_clock_ms(1_000.0);
        assert!(s.record_agent_action(5, 0x4000_0000 | 20, 1, 100, ""));
        let col = |buf: &[f32], i: usize| {
            [
                buf[i * NODE_STRIDE + 12],
                buf[i * NODE_STRIDE + 13],
                buf[i * NODE_STRIDE + 14],
            ]
        };
        for lod in [false, true] {
            let buf = if lod {
                s.build_node_buffer_lod(&[20, 21], 1.0, 0.7, 1.9, [0.0; 3], 10, f32::INFINITY)
                    .to_vec()
            } else {
                s.build_node_buffer(&[20, 21], 1.0, 0.7, 1.9)
            };
            let mut once = col(&buf, 1);
            s.heat.brighten(20, s.clock_ms, &mut once);
            let drawn = col(&buf, 0);
            assert_ne!(drawn, col(&buf, 1), "heat is applied at all (lod={lod})");
            for k in 0..3 {
                assert!(
                    (drawn[k] - once[k]).abs() < 1e-6,
                    "heat applied once (lod={lod}): drawn {drawn:?}, once {once:?}"
                );
            }
        }
    }

    #[test]
    fn beam_starts_at_the_embodiment_anchor_when_one_is_published() {
        let mut s = RenderStore::new();
        // Target node 20 is on the wire and drawn; agent 0xD001 is a synthetic
        // (demo) agent with NO streamed node position.
        s.upsert(20, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        s.record_agent_action(0x8000_D001, 20, 0, 100, "Reviewing: X");
        s.build_node_buffer(&[20], 1.0, 0.7, 1.9);
        assert!(
            s.build_beam_buffer(1.0).is_empty(),
            "no anchor, no node ⇒ no beam"
        );

        // Publishing an anchor (flag bit tolerated) gives the beam its origin.
        s.set_agent_anchors(&[0x8000_D001], &[[2.0, 4.0, 0.0]]);
        let buf = s.build_beam_buffer(1.0);
        assert_eq!(
            buf.len(),
            EDGE_STRIDE_TYPED,
            "anchored synthetic agent beams"
        );
        // Translation column of the 3x4 transform (indices 3,7,11) is the segment
        // midpoint: anchor (2,4,0) → target (0,4,0) ⇒ (1,4,0).
        assert!(approx(buf[3], 1.0) && approx(buf[7], 4.0) && approx(buf[11], 0.0));

        // A second embodied agent beams too, from its own anchor.
        s.record_agent_action(5, 20, 0, 100, "");
        s.build_node_buffer(&[20], 1.0, 0.7, 1.9);
        s.set_agent_anchors(&[5], &[[0.0, 2.0, 0.0]]);
        let buf = s.build_beam_buffer(1.0);
        let n = buf.len() / EDGE_STRIDE_TYPED;
        assert_eq!(n, 2, "both agents beam");
        // Non-finite anchors are ignored; clearing the anchor removes that agent's beam.
        s.set_agent_anchors(&[5], &[[f32::NAN, 0.0, 0.0]]);
        assert_eq!(s.agent_anchor(5), Some([0.0, 2.0, 0.0]));
        s.clear_agent_anchor(5);
        assert_eq!(s.agent_anchor(5), None);
        assert_eq!(s.build_beam_buffer(1.0).len() / EDGE_STRIDE_TYPED, 1);
    }

    #[test]
    fn a_beam_never_starts_on_a_graph_node_that_shares_the_agents_id() {
        // Hub-counter agent ids are small numbers that collide with compact graph ids. The beam
        // source is the agent registry's anchor only; an anchorless agent has no beam.
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0); // a knowledge node that happens to be id 5
        s.upsert(20, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        s.record_agent_action(5, 20, 0, 100, "reading"); // an agent whose id is also 5
        s.build_node_buffer(&[5, 20], 1.0, 0.7, 1.9);
        assert!(
            s.build_beam_buffer(1.0).is_empty(),
            "no anchor ⇒ no beam, whatever node shares the id"
        );
        s.set_agent_anchors(&[5], &[[2.0, 4.0, 0.0]]);
        let buf = s.build_beam_buffer(1.0);
        assert_eq!(buf.len(), EDGE_STRIDE_TYPED);
        // Midpoint of anchor (2,4,0) and target (0,4,0): the beam starts at the anchor, not node 5.
        assert!(approx(buf[3], 1.0) && approx(buf[7], 4.0));
    }

    #[test]
    fn retire_agents_removes_records_and_anchors_outright() {
        let mut s = RenderStore::new();
        s.record_agent_action(0x8000_D001, 20, 0, 100, "");
        s.record_agent_action(0x8000_D002, 21, 0, 100, "");
        s.record_agent_action(7, 22, 0, 100, "");
        s.set_agent_anchors(&[0x8000_D001, 7], &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]]);
        assert_eq!(s.agent_count(), 3);
        // Retire the two synthetic ids (flag bit on one, masked on the other).
        assert_eq!(s.retire_agents(&[0x8000_D001, 0xD002, 0xD0FF]), 2);
        assert_eq!(s.agent_ids(), vec![7], "only the live agent remains");
        assert_eq!(s.agent_anchor(0xD001), None, "anchor goes with the record");
        assert_eq!(
            s.agent_anchor(7),
            Some([2.0, 2.0, 2.0]),
            "live anchor untouched"
        );
        // Retiring is idempotent and a later action can re-create the record.
        assert_eq!(s.retire_agents(&[0xD001]), 0);
        assert!(s.record_agent_action(0x8000_D001, 20, 0, 200, ""));
        assert_eq!(s.agent_count(), 2);
    }

    #[test]
    fn active_agent_hovers_toward_its_target_not_its_server_position() {
        let mut s = RenderStore::new();
        // Agent 5 sits at the origin (server target = origin); target node 20 far away.
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [10.0, 0.0, 0.0], 0, 0.0, 0.0);
        // Idle agent: hunt keeps it at its server target (origin).
        s.record_agent_action(5, 20, 0, 100, "");
        s.set_agent_state(5, "idle", "");
        for _ in 0..32 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
        let idle_pos = s.position_of(5);
        assert!(
            approx(idle_pos[0], 0.0),
            "idle agent stays at its server position"
        );

        // Now WORKING: it must glide toward the hover ring around node 20 (x≫0).
        s.set_agent_state(5, "busy", "");
        for _ in 0..64 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
        let work_pos = s.position_of(5);
        let expected = agent_hover_offset([10.0, 0.0, 0.0], 5, HOVER_RADIUS);
        assert!(
            work_pos[0] > 5.0,
            "working agent glided toward its target node"
        );
        assert!(
            approx(work_pos[0], expected[0]),
            "settled on the hover ring x"
        );
        assert!(
            approx(work_pos[1], expected[1]),
            "hover lifts above the node"
        );
    }

    #[test]
    fn agent_offsets_off_keeps_the_agent_at_its_server_position() {
        let mut s = RenderStore::new();
        assert!(
            s.agent_offsets(),
            "offsets default to on, like the web client"
        );
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [10.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.record_agent_action(5, 20, 0, 100, "");
        s.set_agent_state(5, "busy", "");
        s.set_agent_offsets(false);
        for _ in 0..64 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
        let p = s.position_of(5);
        assert!(
            approx(p[0], 0.0) && approx(p[1], 0.0) && approx(p[2], 0.0),
            "offsets off: a working agent stays at its server position, got {p:?}"
        );
        // Switching back on resumes the glide toward the hover ring.
        s.set_agent_offsets(true);
        for _ in 0..64 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
        assert!(
            s.position_of(5)[0] > 5.0,
            "offsets on again: the agent glides to its target"
        );
    }

    #[test]
    fn agent_node_is_coloured_and_haloed_by_status() {
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 7, 0.0, 0.0); // community 7 → some community colour
        s.record_agent_action(5, 20, 0, 100, "");
        s.set_agent_state(5, "blocked", "");
        let buf = s.build_node_buffer(&[5], 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), NODE_STRIDE);
        // Colour (floats 12..16) is the BLOCKED status colour, not the community hue.
        let blocked = agent_status_color(AGENT_BLOCKED);
        assert!(approx(buf[12], blocked[0]) && approx(buf[13], blocked[1]));
        // INSTANCE_CUSTOM.r (float 16) is floored to the agent halo minimum.
        assert!(
            buf[16] >= AGENT_HALO_MIN - 1e-6,
            "agent node forced to glow its status"
        );
    }

    #[test]
    fn beam_requires_drawn_target_and_follows_fold() {
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0); // agent
        s.upsert(20, [0.0, 4.0, 0.0], 0, 0.0, 0.0); // target member
        s.upsert(21, [3.0, 4.0, 0.0], 0, 0.0, 0.0); // fold representative
        s.record_agent_action(5, 20, 0, 100, "working");
        s.set_agent_anchors(&[5], &[[0.0, 0.0, 0.0]]);

        // (a) Target known but NOT drawn yet ⇒ no beam (no beam into an unrendered node).
        assert!(
            s.build_beam_buffer(1.0).is_empty(),
            "target not drawn ⇒ no beam"
        );

        // (b) Draw agent + target ⇒ beam appears, landing on node 20.
        s.build_node_buffer(&[5, 20], 1.0, 0.7, 1.9);
        assert_eq!(s.build_beam_buffer(1.0).len(), EDGE_STRIDE_TYPED);

        // (c) Fold node 20 (member) into representative 21, then SETTLE the fold-in
        // animation (mid-transition the member is still drawn in transit, so the beam
        // correctly follows the live member; only once settled does 20 hide and its
        // edges/beam re-route to the representative). After settling: 20 hidden, 21
        // draws, and the beam must land on the representative.
        s.set_fold_plan(&[], &[20], &[21]);
        settle(&mut s);
        let buf = s.build_node_buffer(&[5, 21], 1.0, 0.7, 1.9); // 20 hidden, 21 the rep
        assert!(!buf.is_empty());
        let beam = s.build_beam_buffer(1.0);
        assert_eq!(
            beam.len(),
            EDGE_STRIDE_TYPED,
            "beam re-routes to the fold rep"
        );
        // Reconstruct the beam's TARGET endpoint (independent of where the P2 hover
        // has moved the agent end): row-major 3x4 ⇒ translation o = midpoint at
        // (buf[3],buf[7],buf[11]); column c1 = dir*len at (buf[1],buf[5],buf[9]); so
        // target b = o + 0.5*c1. It must land on the representative (21) at (3,4,0),
        // NOT the hidden member (20) at (0,4,0).
        let bx = beam[3] + 0.5 * beam[1];
        let by = beam[7] + 0.5 * beam[5];
        let rep = s.position_of(21);
        assert!(
            approx(bx, rep[0]) && approx(by, rep[1]),
            "beam target end is the fold rep"
        );
        assert!(
            approx(rep[0], 3.0),
            "sanity: rep sits at x=3, member was at x=0"
        );

        // (d) Re-fold 20 onto a representative that is NOT drawn ⇒ no beam (20 stays
        // hidden and resolves to the undrawn rep 99).
        s.set_fold_plan(&[], &[20], &[99]); // 99 has no position and isn't drawn
        settle(&mut s);
        s.build_node_buffer(&[5], 1.0, 0.7, 1.9);
        assert!(
            s.build_beam_buffer(1.0).is_empty(),
            "folded onto an undrawn rep ⇒ no beam into empty space"
        );
    }

    /// Drive the hunt to convergence so fold-in/out transitions settle to their end
    /// state (in-transit members reach their representative / target and leave the
    /// animation sets). Ease 0.5 over 64 ticks converges well within FOLD_ARRIVE_EPS2.
    fn settle(s: &mut RenderStore) {
        for _ in 0..64 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn node_transform_places_scale_and_origin() {
        let t = node_transform12(2.0, [5.0, 6.0, 7.0]);
        // row-major 3x4: diag scale, origin in the 4th column of each row.
        assert_eq!(
            t,
            [2.0, 0.0, 0.0, 5.0, 0.0, 2.0, 0.0, 6.0, 0.0, 0.0, 2.0, 7.0]
        );
    }

    #[test]
    fn edge_transform_vertical_is_identity_rotation() {
        // a→b straight up: dir == UP, rotation identity, Y scaled to length 4.
        let tf = edge_transform12([0.0, 0.0, 0.0], [0.0, 4.0, 0.0], 0.1).unwrap();
        // origin = midpoint (0,2,0)
        assert!(approx(tf[3], 0.0) && approx(tf[7], 2.0) && approx(tf[11], 0.0));
        // c1 (local Y column) = (0, length, 0) → row1col1 == 4
        assert!(approx(tf[5], 4.0));
        // c0,c2 scaled by radius on the diagonal
        assert!(approx(tf[0], 0.1) && approx(tf[10], 0.1));
    }

    #[test]
    fn edge_transform_maps_local_y_onto_direction() {
        // For any direction, column 1 (local Y) must equal dir*length.
        let a = [1.0, 2.0, 3.0];
        let b = [4.0, 2.0, 3.0]; // +X direction, length 3
        let tf = edge_transform12(a, b, 0.5).unwrap();
        // c1 = (row0col1,row1col1,row2col1) = tf[1],tf[5],tf[9]
        let c1 = [tf[1], tf[5], tf[9]];
        assert!(approx(c1[0], 3.0) && approx(c1[1], 0.0) && approx(c1[2], 0.0));
        // origin = midpoint
        assert!(approx(tf[3], 2.5) && approx(tf[7], 2.0) && approx(tf[11], 3.0));
    }

    #[test]
    fn edge_transform_antiparallel_flips_y() {
        let tf = edge_transform12([0.0, 0.0, 0.0], [0.0, -2.0, 0.0], 0.1).unwrap();
        // c1 = (0,-length,0) → tf[5] == -2
        assert!(approx(tf[5], -2.0));
    }

    #[test]
    fn degenerate_edge_is_none() {
        assert!(edge_transform12([1.0, 1.0, 1.0], [1.0, 1.0, 1.0], 0.1).is_none());
    }

    #[test]
    fn hunt_converges_toward_target() {
        let mut s = RenderStore::new();
        s.upsert(7, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        // Move the target; render position should ease toward it, not jump.
        s.upsert(7, [10.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        assert!(approx(s.position_of(7)[0], 5.0));
        for _ in 0..40 {
            s.hunt(0.5, None, [0.0, 0.0, 0.0]);
        }
        assert!(approx(s.position_of(7)[0], 10.0));
    }

    #[test]
    fn hunt_pins_grabbed_node() {
        let mut s = RenderStore::new();
        s.upsert(3, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [100.0, 0.0, 0.0], 0, 0.0, 0.0); // target far away
        s.hunt(0.1, Some(3), [1.0, 2.0, 3.0]);
        // Grabbed → pinned exactly at grab position, ignoring the target.
        assert_eq!(s.position_of(3), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn hunt_grabs_pins_every_held_node_and_eases_the_rest() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(1, [100.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 100.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [10.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.hunt_grabs(
            0.5,
            &[(1, [1.0, 2.0, 3.0]), (2, [4.0, 5.0, 6.0]), (99, [9.0; 3])],
        );
        assert_eq!(s.position_of(1), [1.0, 2.0, 3.0]);
        assert_eq!(s.position_of(2), [4.0, 5.0, 6.0]);
        assert!(
            approx(s.position_of(3)[0], 5.0),
            "an un-held node still eases"
        );
        // Releasing one keeps the other pinned: the freed node eases from the
        // hand's last position toward its own (now hand-set) target.
        s.hunt_grabs(0.5, &[(2, [7.0, 8.0, 9.0])]);
        assert_eq!(s.position_of(2), [7.0, 8.0, 9.0]);
        assert_eq!(
            s.position_of(1),
            [1.0, 2.0, 3.0],
            "released node stays where the hand left it"
        );
    }

    #[test]
    fn hunt_single_grab_is_hunt_grabs_with_one_entry() {
        let mut a = RenderStore::new();
        let mut b = RenderStore::new();
        for s in [&mut a, &mut b] {
            s.upsert(3, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
            s.upsert(3, [100.0, 0.0, 0.0], 0, 0.0, 0.0);
        }
        a.hunt(0.1, Some(3), [1.0, 2.0, 3.0]);
        b.hunt_grabs(0.1, &[(3, [1.0, 2.0, 3.0])]);
        assert_eq!(a.position_of(3), b.position_of(3));
    }

    #[test]
    fn node_buffer_layout_and_size_from_centrality() {
        let mut s = RenderStore::new();
        s.upsert(1, [1.0, 2.0, 3.0], 0, 0.0, 1.0); // max centrality
        s.upsert(2, [4.0, 5.0, 6.0], 0, 0.0, 0.0); // zero centrality
        let buf = s.build_node_buffer(&[1, 2], 2.0, 0.7, 1.9);
        assert_eq!(buf.len(), 2 * NODE_STRIDE);
        // Node 1: cen_norm=1 → size = 2.0*lerp(0.7,1.9,1)=3.8; origin (1,2,3).
        assert!(
            approx(buf[0], 3.8)
                && approx(buf[3], 1.0)
                && approx(buf[7], 2.0)
                && approx(buf[11], 3.0)
        );
        // custom.r == cen_norm == 1 (index 16..20 block, r at 16).
        assert!(approx(buf[16], 1.0));
        // Node 2: cen_norm=0 → size = 2.0*0.7 = 1.4; custom.r == 0.
        assert!(approx(buf[NODE_STRIDE], 1.4));
        assert!(approx(buf[NODE_STRIDE + 16], 0.0));
    }

    #[test]
    fn edge_buffer_filters_undrawn_endpoints() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 2.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        // Draw only 1 and 2.
        let _ = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        // Edge (1,2) both drawn → kept; edge (2,3) has undrawn endpoint → dropped.
        let buf = s.build_edge_buffer(&[1, 2, 2, 3], 0.1);
        assert_eq!(
            buf.len(),
            EDGE_STRIDE_TYPED,
            "only the fully-drawn edge is emitted"
        );
    }

    #[test]
    fn drawn_scale_matches_the_packed_instance() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0; 3], 0, 0.0, 0.9);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.2);
        for id in [1u32, 2] {
            let buf = s.build_node_buffer(&[id as i32], 2.0, 0.7, 1.9);
            assert!((buf[0] - 2.0 * s.drawn_scale_of(id, 0.7, 1.9)).abs() < 1e-5);
        }
        assert!(s.drawn_scale_of(1, 0.7, 1.9) > s.drawn_scale_of(2, 0.7, 1.9));
    }

    #[test]
    fn nodes_near_orders_by_distance_and_caps() {
        let mut s = RenderStore::new();
        // Nodes strung along +X at 1,2,3,4,5 m.
        for i in 1..=5u32 {
            s.upsert(i, [i as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        // From the origin, radius 3.5 covers ids 1,2,3; cap to 2 → nearest two.
        let near = s.nodes_near([0.0, 0.0, 0.0], 3.5, 2);
        assert_eq!(near, vec![1, 2], "nearest-first, capped at max");
        // Radius 3.5, no cap pressure → 1,2,3 in order.
        let near_all = s.nodes_near([0.0, 0.0, 0.0], 3.5, 10);
        assert_eq!(near_all, vec![1, 2, 3]);
        // Empty when nothing is in range.
        assert!(s.nodes_near([100.0, 0.0, 0.0], 0.5, 10).is_empty());
    }

    #[test]
    fn meta_label_and_detail() {
        let mut s = RenderStore::new();
        s.set_meta(
            1,
            "alpha-page".into(),
            "Alpha".into(),
            "page".into(),
            "knowledge".into(),
        );
        assert_eq!(s.meta_id_of(1), "alpha-page");
        assert_eq!(s.label_of(1), "Alpha");
        assert_eq!(s.detail_of(1), "page · knowledge");
        // Unknown node → empty, not a panic.
        assert_eq!(s.meta_id_of(99), "");
        assert_eq!(s.label_of(99), "");
        assert_eq!(s.detail_of(99), "");
        // Only node_type present.
        s.set_meta(2, "".into(), "Beta".into(), "agent".into(), "".into());
        assert_eq!(s.detail_of(2), "agent");
    }

    #[test]
    fn fold_plan_hides_members_and_badges_representative() {
        let mut s = RenderStore::new();
        for i in 1..=4u32 {
            s.upsert(i, [i as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        // Fold 2,3 into representative 1; hide node 4 (L1 low-signal).
        s.set_fold_plan(&[4], &[2, 3], &[1, 1]);
        settle(&mut s); // let the fold-in animation reach its end state
        let buf = s.build_node_buffer(&[1, 2, 3, 4], 1.0, 0.7, 1.9);
        // Only the representative (1) draws: members 2,3 folded, 4 hidden.
        assert_eq!(buf.len(), NODE_STRIDE, "only the representative renders");
        // Its custom.g (index 17) carries the badge count = 2 folded members.
        assert!(approx(buf[17], 2.0), "badge count in custom.g");
        // Drawn set reflects the fold — the interaction ray only sees the rep.
        assert_eq!(s.render_ids(), &[1]);
    }

    #[test]
    fn fold_in_keeps_members_visible_until_they_reach_the_representative() {
        // Phase 3: members lerp INTO the rep and stay drawn in transit, then leave
        // the draw set once they arrive — not an instant snap.
        let mut s = RenderStore::new();
        for id in [1u32, 2, 3] {
            s.upsert(id, [id as f32 * 10.0, 0.0, 0.0], 0, 0.0, 0.0); // spread apart
        }
        s.set_fold_plan(&[], &[2, 3], &[1, 1]); // 2,3 → rep 1
                                                // Immediately after the plan (no hunt yet) the members are IN TRANSIT and
                                                // still drawn alongside their representative.
        let mid = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(mid.len(), 3 * NODE_STRIDE, "members visible mid-fold-in");
        // One hunt tick eases them toward the rep but they haven't arrived yet.
        s.hunt(0.06, None, [0.0, 0.0, 0.0]);
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            3 * NODE_STRIDE,
            "still in transit after one tick"
        );
        // After settling they collapse into the representative.
        settle(&mut s);
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            NODE_STRIDE,
            "folded away once arrived"
        );
    }

    #[test]
    fn unfold_seeds_members_at_representative_then_grows_them_out() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0); // rep
        s.upsert(2, [50.0, 0.0, 0.0], 0, 0.0, 0.0); // member's real home, far away
        s.set_fold_plan(&[], &[2], &[1]);
        settle(&mut s); // fully folded: member 2 hidden at rep
                        // Unfold: member 2 is seeded at the representative's position (near origin),
                        // NOT snapped to its far home — it grows out from there.
        s.clear_fold_plan();
        let seeded = s.position_of(2);
        assert!(
            seeded[0].abs() < 1.0,
            "member seeded at the representative on unfold"
        );
        // It is drawn immediately (in transit) even though the budget list omits it.
        assert_eq!(
            s.build_node_buffer(&[1], 1.0, 0.7, 1.9).len(),
            2 * NODE_STRIDE,
            "unfolding member injected into the draw"
        );
        // After settling it reaches its real home and leaves the animation set.
        settle(&mut s);
        assert!(
            s.position_of(2)[0] > 40.0,
            "member grew out to its real position"
        );
    }

    #[test]
    fn fold_plan_reroutes_edges_to_representative() {
        let mut s = RenderStore::new();
        // 1 = rep; 2,3 fold into 1; 5 is an outside node.
        for id in [1u32, 2, 3, 5] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        s.set_fold_plan(&[], &[2, 3], &[1, 1]);
        settle(&mut s); // members fold fully into the representative
        let _ = s.build_node_buffer(&[1, 2, 3, 5], 1.0, 0.7, 1.9); // drawn = {1,5}
                                                                   // Edges: (5→2) outside→member should re-route to (5→1); (2→3) intra-group
                                                                   // collapses to self and drops; a second outside edge (5→3) also maps to
                                                                   // (5→1) and must dedup against the first.
        let buf = s.build_edge_buffer(&[5, 2, 2, 3, 5, 3], 0.1);
        assert_eq!(
            buf.len(),
            EDGE_STRIDE_TYPED,
            "one representative edge after remap+dedup, intra-group dropped"
        );
    }

    #[test]
    fn clear_fold_plan_restores_full_density() {
        let mut s = RenderStore::new();
        for i in 1..=3u32 {
            s.upsert(i, [i as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        s.set_fold_plan(&[3], &[2], &[1]);
        settle(&mut s); // fold-in completes
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            NODE_STRIDE
        );
        s.clear_fold_plan();
        settle(&mut s); // fold-out (grow from rep) completes
                        // All three draw again; badge channel back to 0.
        let buf = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), 3 * NODE_STRIDE);
        assert!(approx(buf[17], 0.0), "no badge after clear");
    }

    #[test]
    fn fold_promotes_representative_into_drawn_set_when_budget_picks_only_members() {
        // Regression: a budgeted draw list containing only folded MEMBERS must
        // still draw their representative (promotion) — otherwise both the node
        // and its remapped edges vanish.
        let mut s = RenderStore::new();
        for id in [1u32, 2, 3, 5] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        s.set_fold_plan(&[], &[2, 3], &[1, 1]); // 2,3 → rep 1
        settle(&mut s); // fold-in completes so members are fully folded
                        // Budget selected only the members (rep 1 absent from the list).
        let buf = s.build_node_buffer(&[2, 3], 1.0, 0.7, 1.9);
        assert_eq!(
            buf.len(),
            NODE_STRIDE,
            "rep drawn once (promoted + deduped)"
        );
        assert_eq!(
            s.render_ids(),
            &[1],
            "representative injected into drawn set"
        );
        // And an edge from an outside node to a member now finds the rep on-screen.
        let ebuf = s.build_edge_buffer(&[5, 2], 0.1);
        // 5 wasn't drawn (not in the node list), so this still filters — but the
        // rep IS drawn, proving the endpoint remap resolves to a drawn node.
        let _ = ebuf; // (edge needs both endpoints drawn; asserted separately below)
        let buf2 = s.build_node_buffer(&[2, 3, 5], 1.0, 0.7, 1.9); // now 5 drawn too
        assert_eq!(buf2.len(), 2 * NODE_STRIDE, "rep(1) + outside(5)");
        let ebuf2 = s.build_edge_buffer(&[5, 2], 0.1);
        assert_eq!(
            ebuf2.len(),
            EDGE_STRIDE_TYPED,
            "edge 5→member reroutes to drawn rep"
        );
    }

    #[test]
    fn names_and_nodes_near_canonicalise_through_fold() {
        let mut s = RenderStore::new();
        for (id, name) in [(1u32, "Alder"), (2, "Birch"), (3, "Cedar")] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
            s.set_meta(id, "".into(), name.into(), "page".into(), "".into());
        }
        // Fold 2 → rep 1; hide 3.
        s.set_fold_plan(&[3], &[2], &[1]);
        // A spoken name means a node that is on screen as itself.
        assert_eq!(s.find_named("alder", |_| true).ids, [1]);
        assert!(s.find_named("birch", |_| true).ids.is_empty(), "folded");
        assert!(s.find_named("cedar", |_| true).ids.is_empty(), "hidden");
        // nodes_near: a query at the member's position
        // returns the representative, and the hidden node never appears.
        let near = s.nodes_near([2.0, 0.0, 0.0], 5.0, 10);
        assert!(near.contains(&1), "member's neighbourhood resolves to rep");
        assert!(!near.contains(&2), "folded member not returned directly");
        assert!(!near.contains(&3), "hidden node excluded from proximity");
    }

    #[test]
    fn query_var_member_is_never_folded_away() {
        let mut s = RenderStore::new();
        for id in [1u32, 2, 3] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        // Mark node 2 as a query variable, THEN apply a plan that would fold 2,3→1.
        s.set_query_var(2, 0);
        s.set_fold_plan(&[2], &[2, 3], &[1, 1]); // 2 also (wrongly) listed as hidden
        settle(&mut s); // member 3 folds fully; query-var 2 never enters the fold
                        // Node 2 must be lifted out of both hide and fold — it draws as itself, so
                        // build draws rep 1 (folding only member 3) plus the lifted query var 2.
        let buf = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), 2 * NODE_STRIDE, "rep + lifted query var draw");
        assert_eq!(
            s.render_ids(),
            &[1, 2],
            "query var 2 not hidden, not folded"
        );
        assert_eq!(s.badge_of(1), 1, "only member 3 folded into rep 1");
    }

    #[test]
    fn clearing_query_var_refolds_without_refetch() {
        // Regression: the raw plan is retained, so a query-var lift-out is reversible
        // — clearing the mark re-folds the node with no server refetch.
        let mut s = RenderStore::new();
        for id in [1u32, 2, 3] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        s.set_fold_plan(&[], &[2, 3], &[1, 1]); // 2,3 → rep 1
        settle(&mut s); // fold-in completes
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            NODE_STRIDE
        );
        assert_eq!(s.badge_of(1), 2);
        // Mark node 2 → lifted out (grows back out): rep 1 (folding only 3) + node 2.
        s.set_query_var(2, 0);
        settle(&mut s); // node 2 unfolds back to its position
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            2 * NODE_STRIDE
        );
        assert_eq!(s.badge_of(1), 1);
        // Clear the mark → node 2 RE-FOLDS from the retained raw plan, no refetch.
        s.clear_query_var(2);
        settle(&mut s); // node 2 folds back in
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            NODE_STRIDE
        );
        assert_eq!(s.badge_of(1), 2, "cleared query var re-folds into rep");
    }

    #[test]
    fn a_silent_agent_says_for_how_long_and_an_action_ends_it() {
        let mut s = RenderStore::new();
        s.set_clock_ms(5_000_000.0);
        s.record_agent_action(7, 42, 0, 1_000, "Which gate?");
        assert_eq!(s.agent_line(7), "Which gate?");
        assert!(s.apply_agent_state_frame(7, 42, "working", "Which gate?", "coder", 2_000));
        s.set_agent_silent(7, 60);
        assert_eq!(s.agent_rec(7).unwrap().status, AGENT_NO_WORD);
        assert_eq!(s.agent_rec(7).unwrap().target_node_id, 42, "on its node");
        assert_eq!(s.agent_line(7), "no word for 1 min");
        assert!(!RenderStore::beam_active(AGENT_NO_WORD));
        // The minutes run on between the frames, and the next one agrees with them.
        s.set_clock_ms(5_000_000.0 + 11.0 * 60_000.0);
        assert_eq!(s.agent_line(7), "no word for 12 min");
        s.apply_agent_state_frame(7, 42, "working", "Which gate?", "coder", 3_000);
        s.set_agent_silent(7, 12 * 60);
        assert_eq!(s.agent_line(7), "no word for 12 min");
        s.record_agent_action(7, 43, 0, 4_000, "Gate 3");
        assert_eq!(s.agent_rec(7).unwrap().status, AGENT_WORKING);
        assert_eq!(s.agent_line(7), "Gate 3");
        // A finished agent is finished, whatever else the frame says.
        s.apply_agent_state_frame(7, 43, "done", "", "", 5_000);
        s.set_agent_silent(7, 600);
        assert_eq!(s.agent_rec(7).unwrap().status, AGENT_DONE);
        assert_eq!(s.agent_line(99), "");
    }

    #[test]
    fn any_community_number_has_a_colour_of_its_own() {
        let colours: Vec<_> = [1, 7, 90_001, u32::MAX - 1, u32::MAX]
            .map(|id| community_color(id, 0.0))
            .to_vec();
        for (i, c) in colours.iter().enumerate() {
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)));
            assert_ne!(c[..3], NO_COMMUNITY_RGB);
            assert!(colours[..i].iter().all(|other| other != c));
        }
    }

    #[test]
    fn nodes_in_no_community_share_one_neutral_grey() {
        let mut s = RenderStore::new();
        s.set_color_mode(crate::domain_palette::ColorMode::Community);
        s.upsert(1, [0.0; 3], 0, 0.0, 0.0);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.0);
        assert!(!s.has_communities());
        let buf = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        for at in [12, NODE_STRIDE + 12] {
            for k in 0..3 {
                assert!(
                    approx(buf[at + k], NO_COMMUNITY_RGB[k]),
                    "grey, whatever the id"
                );
            }
        }
        s.upsert(2, [1.0, 0.0, 0.0], 5, 0.0, 0.0);
        assert!(s.has_communities());
    }

    #[test]
    fn community_color_is_deterministic_and_opaque() {
        let a = community_color(5, 0.0);
        let b = community_color(5, 0.0);
        assert_eq!(a, b);
        assert_eq!(a[3], 1.0);
        // Anomaly pushes toward warning red.
        let warn = community_color(5, 1.0);
        assert!(warn[0] > a[0], "anomalous node reddens");
    }

    #[test]
    fn codescape_palette_matches_the_web_client() {
        // Expected triples are client/src/graph.ts communityRgb(c) =
        // hslToRgb((c * 83) % 360, 0.68, 0.56), evaluated in double precision.
        let cases: [(u32, [f32; 3]); 4] = [
            (0, [0.8592, 0.2608, 0.2608]),  // hue 0
            (1, [0.6298, 0.8592, 0.2608]),  // hue 83
            (44, [0.8592, 0.7794, 0.2608]), // hue 52
            (93, [0.2608, 0.8592, 0.6498]), // hue 159
        ];
        for (c, want) in cases {
            let got = codescape_community_color(c, 0.0);
            for ch in 0..3 {
                assert!(
                    (got[ch] - want[ch]).abs() < 1e-3,
                    "community {c} ch{ch}: {got:?}"
                );
            }
            assert_eq!(got[3], 1.0, "opaque");
        }
        // The hue walk wraps modulo 360 exactly as the web client's does.
        assert_eq!(
            codescape_community_color(360, 0.0),
            codescape_community_color(0, 0.0)
        );
        // Activity heat keeps the warm tell.
        let cool = codescape_community_color(93, 0.0);
        let hot = codescape_community_color(93, 1.0);
        assert!(hot[0] > cool[0] && hot[1] < cool[1], "heat reddens {hot:?}");
    }

    #[test]
    fn codescape_mode_colours_by_wire_community_not_the_golden_walk() {
        let mut s = RenderStore::new();
        s.set_color_mode(crate::domain_palette::ColorMode::Codescape);
        s.upsert(1, [0.0, 0.0, 0.0], 44, 0.0, 1.0);
        s.upsert(2, [1.0, 0.0, 0.0], 44, 0.0, 1.0);
        s.upsert(3, [2.0, 0.0, 0.0], 93, 0.0, 1.0);
        let buf = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        let want44 = codescape_community_color(44, 0.0);
        let want93 = codescape_community_color(93, 0.0);
        // Same community, same swatch regardless of node id (no per-node fallback).
        let col = |i: usize| &buf[i * NODE_STRIDE + 12..i * NODE_STRIDE + 15];
        assert!(
            approx(col(0)[0], want44[0])
                && approx(col(0)[1], want44[1])
                && approx(col(0)[2], want44[2])
        );
        assert!(approx(col(1)[0], want44[0]) && approx(col(1)[1], want44[1]));
        assert!(approx(col(2)[0], want93[0]) && approx(col(2)[1], want93[1]));
        // Switching back to the golden walk changes the swatch for the same node.
        s.set_color_mode(crate::domain_palette::ColorMode::Community);
        let golden = s.build_node_buffer(&[1], 1.0, 0.7, 1.9);
        let g = community_color(44, 0.0);
        assert!(approx(golden[12], g[0]) && approx(golden[13], g[1]));
    }

    #[test]
    fn query_var_overlay_recolours_and_flags_then_restores() {
        let mut s = RenderStore::new();
        // This test pins the community path; domain is the default since WP1.
        s.set_color_mode(crate::domain_palette::ColorMode::Community);
        s.upsert(1, [0.0, 0.0, 0.0], 3, 0.0, 1.0); // community colour, max centrality
        s.upsert(2, [1.0, 0.0, 0.0], 3, 0.0, 1.0);
        let base = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        // Unmarked: colour == community colour, query flag (custom.b, offset 18) == 0.
        let community = community_color(3, 0.0);
        assert!(approx(base[12], community[0]) && approx(base[13], community[1]));
        assert!(approx(base[18], 0.0), "unmarked node has no query flag");

        // Mark node 1 as palette 0.
        s.set_query_var(1, 0);
        assert!(s.is_query_var(1) && !s.is_query_var(2));
        let marked = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        let qv = query_var_color(0);
        // Node 1 now the query colour with custom.b flagged; node 2 untouched.
        assert!(
            approx(marked[12], qv[0]) && approx(marked[13], qv[1]) && approx(marked[14], qv[2])
        );
        assert!(approx(marked[18], 1.0), "marked node sets query flag");
        assert!(
            approx(marked[NODE_STRIDE + 18], 0.0),
            "other node unflagged"
        );
        // Fold badge channel (custom.g, offset 17) is untouched by the overlay.
        assert!(approx(marked[17], 0.0));

        // Unmark restores the community colour and clears the flag.
        s.clear_query_var(1);
        let restored = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert!(approx(restored[12], community[0]) && approx(restored[18], 0.0));
    }

    #[test]
    fn cycle_overlay_lights_members_dims_the_rest_and_restores() {
        let mut s = RenderStore::new();
        s.set_color_mode(crate::domain_palette::ColorMode::Community);
        s.upsert(1, [0.0, 0.0, 0.0], 3, 0.0, 1.0);
        s.upsert(2, [1.0, 0.0, 0.0], 3, 0.0, 1.0);
        let base = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);

        s.set_cycle_overlay(&[1]);
        assert!(s.cycle_overlay_active());
        let on = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        // Node 1 (on a cycle) takes the cycle colour; node 2 is its own colour dimmed.
        assert!(approx(on[12], CYCLE_NODE_COLOR[0]) && approx(on[13], CYCLE_NODE_COLOR[1]));
        let o2 = NODE_STRIDE;
        assert!(approx(on[o2 + 12], base[o2 + 12] * CYCLE_DIM));
        assert!(approx(on[o2 + 13], base[o2 + 13] * CYCLE_DIM));

        // A query mark outranks the overlay.
        s.set_query_var(2, 0);
        let marked = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert!(approx(marked[o2 + 12], query_var_color(0)[0]));

        // Off restores the original colours.
        s.clear_query_var(2);
        s.clear_cycle_overlay();
        assert!(!s.cycle_overlay_active());
        let off = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert!(approx(off[12], base[12]) && approx(off[o2 + 12], base[o2 + 12]));
    }

    #[test]
    fn query_var_color_cycles_and_is_opaque() {
        // Palette index wraps at QUERY_PALETTE_LEN and is always opaque.
        assert_eq!(query_var_color(0), query_var_color(QUERY_PALETTE_LEN));
        assert_eq!(query_var_color(3)[3], 1.0);
        assert_ne!(query_var_color(0), query_var_color(1));
    }

    #[test]
    fn clear_query_vars_unmarks_all() {
        let mut s = RenderStore::new();
        s.set_query_var(1, 0);
        s.set_query_var(2, 1);
        assert!(s.is_query_var(1) && s.is_query_var(2));
        s.clear_query_vars();
        assert!(!s.is_query_var(1) && !s.is_query_var(2));
    }

    // Co-proximate label fade: a labelled node leaves the opaque buffer for the
    // transparent one and eases to LABEL_FADE_ALPHA; COLOR.a is float 15.
    #[test]
    fn labelled_node_moves_to_faded_buffer_and_eases_to_label_alpha() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.set_labelled(&[1]);
        let main = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert_eq!(main.len(), NODE_STRIDE, "node 1 leaves the opaque buffer");
        assert!(approx(main[15], 1.0), "opaque node keeps alpha 1");
        let faded = s.faded_node_buffer().to_vec();
        assert_eq!(faded.len(), NODE_STRIDE, "node 1 is in the faded buffer");
        assert!(
            approx(faded[15], 1.0 - LABEL_FADE_STEP),
            "first build steps once"
        );
        for _ in 0..20 {
            s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        }
        assert!(
            approx(s.faded_node_buffer()[15], LABEL_FADE_ALPHA),
            "settles at 30 %"
        );
        assert!(approx(s.label_alpha_of(1), LABEL_FADE_ALPHA));
        assert!(approx(s.label_alpha_of(2), 1.0));
        // Both endpoints still count as drawn, so the edge between them survives.
        assert_eq!(s.build_edge_buffer(&[1, 2], 1.0).len(), EDGE_STRIDE_TYPED);
        assert_eq!(s.render_ids().len(), 2, "faded node stays hittable");
    }

    #[test]
    fn unlabelled_node_fades_back_then_returns_to_opaque_buffer() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.set_labelled(&[1]);
        for _ in 0..20 {
            s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        }
        s.set_labelled(&[]);
        let main = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert_eq!(
            main.len(),
            NODE_STRIDE,
            "still fading: stays in the faded pass"
        );
        assert!(approx(
            s.faded_node_buffer()[15],
            LABEL_FADE_ALPHA + LABEL_FADE_STEP
        ));
        for _ in 0..20 {
            s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        }
        let main = s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9);
        assert_eq!(
            main.len(),
            2 * NODE_STRIDE,
            "fully opaque again: back in main"
        );
        assert!(s.faded_node_buffer().is_empty());
        assert!(approx(s.label_alpha_of(1), 1.0));
    }

    /// Eight nodes, two of them agents.
    fn store_with_agents() -> RenderStore {
        let mut s = RenderStore::new();
        for i in 1..=8u32 {
            s.upsert(i, [i as f32, 0.0, 0.0], i, 0.2, 0.0);
        }
        s.set_agent_state_at(7, "working", "", 10);
        s.set_agent_state_at(8, "working", "", 10);
        s
    }

    const EIGHT: [i32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    const PAIRS: [i32; 6] = [1, 2, 3, 4, 7, 8];

    /// Both tiers and the faded pass, then the edges.
    fn packed(s: &mut RenderStore) -> [Vec<f32>; 4] {
        let cam = [0.0, 0.0, 5.0];
        let near = s
            .build_node_buffer_lod(&EIGHT, 1.0, 0.7, 1.9, cam, 4, 100.0)
            .to_vec();
        [
            near,
            s.impostor_node_buffer().to_vec(),
            s.faded_node_buffer().to_vec(),
            s.build_edge_buffer(&PAIRS, 1.0),
        ]
    }

    // A title that comes or goes near the wearer must not cost a full pack, and what the kept
    // plan draws must be what a full pack would have drawn.
    #[test]
    fn a_fade_is_followed_without_packing_anew_and_draws_the_same() {
        let (mut kept, mut anew) = (store_with_agents(), store_with_agents());
        packed(&mut kept);
        packed(&mut anew);
        let epoch = kept.visual_epoch;
        for labelled in [&[2u32, 7][..], &[2, 5], &[2, 5], &[]] {
            for _ in 0..12 {
                kept.set_labelled(labelled);
                anew.set_labelled(labelled);
                anew.touch();
                assert_eq!(
                    packed(&mut kept),
                    packed(&mut anew),
                    "labelled {labelled:?}"
                );
            }
        }
        assert_eq!(kept.visual_epoch, epoch, "no full pack was asked for");
        assert!(kept.faded_node_buffer().is_empty(), "all are solid again");
    }

    #[test]
    fn a_fade_reaches_the_plan_of_every_pack_slot() {
        let mut s = store_with_agents();
        for slot in [0, 1] {
            s.select_pack_slot(slot);
            packed(&mut s);
        }
        s.set_labelled(&[3]);
        for slot in [0, 1] {
            s.select_pack_slot(slot);
            assert_eq!(packed(&mut s)[2].len(), NODE_STRIDE, "slot {slot}");
        }
    }

    // State frames repeat every few seconds; only one that changes how an agent is doing may
    // cost a full pack, and that one must.
    #[test]
    fn an_agents_state_frame_packs_anew_only_when_its_look_changes() {
        let mut s = store_with_agents();
        packed(&mut s);
        let made = s.node_plan_generation();
        s.set_agent_state_at(7, "working", "another task", 11);
        s.record_agent_action(8, 3, 1, 12, "");
        packed(&mut s);
        assert_eq!(s.node_plan_generation(), made, "nothing to see is new");
        let mut before = packed(&mut s);
        let change: [fn(&mut RenderStore); 5] = [
            |s| {
                s.set_agent_state_at(7, "done", "", 13);
            },
            |s| s.set_agent_blocked(8),
            |s| {
                s.set_agent_state_at(8, "working", "", 14);
                s.set_agent_silent(8, 60);
            },
            |s| {
                s.set_agent_state_at(5, "working", "", 14);
            },
            |s| {
                s.retire_agents(&[7]);
            },
        ];
        for (i, c) in change.iter().enumerate() {
            c(&mut s);
            let now = packed(&mut s);
            assert_ne!(now[0..2], before[0..2], "change {i} shows");
            let made = s.node_plan_generation();
            s.touch();
            assert_eq!(packed(&mut s)[0..2], now[0..2], "change {i} is whole");
            assert_ne!(s.node_plan_generation(), made);
            before = now;
        }
    }

    #[test]
    fn set_labelled_replaces_the_set_and_clear_resets_fades() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.set_labelled(&[1]);
        for _ in 0..3 {
            s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9); // 1 → 0.7
        }
        s.set_labelled(&[2]); // 1 drops out (fades back), 2 comes in
        s.build_node_buffer(&[1, 2], 1.0, 0.7, 1.9); // 1 → 0.8, 2 → 0.9
        assert!(approx(s.label_alpha_of(1), 0.8) && approx(s.label_alpha_of(2), 0.9));
        assert_eq!(
            s.faded_node_buffer().len(),
            2 * NODE_STRIDE,
            "both mid-fade"
        );
        s.clear();
        assert!(approx(s.label_alpha_of(1), 1.0) && approx(s.label_alpha_of(2), 1.0));
        assert!(s.faded_node_buffer().is_empty());
    }

    #[test]
    fn plane_node_buffer_offsets_y_and_ignores_overlays() {
        let mut s = RenderStore::new();
        s.upsert(1, [1.0, 2.0, 3.0], 4, 0.0, 1.0);
        // A query mark + fold badge must NOT affect the clean plane copy.
        s.set_query_var(1, 0);
        s.set_fold_plan(&[], &[], &[]);
        let buf = s.build_plane_node_buffer(&[1], 10.0, 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), NODE_STRIDE);
        // Origin y lifted by the offset (transform row1 col3 = index 7).
        assert!(approx(buf[3], 1.0) && approx(buf[7], 12.0) && approx(buf[11], 3.0));
        // Colour is the community colour, NOT the query palette; custom.b flag clear.
        let community = community_color(4, 0.0);
        assert!(approx(buf[12], community[0]) && approx(buf[13], community[1]));
        assert!(approx(buf[18], 0.0), "plane copy carries no query flag");
        // Unknown ids are skipped, not faked.
        assert!(s
            .build_plane_node_buffer(&[999], 0.0, 1.0, 0.7, 1.9)
            .is_empty());
    }

    #[test]
    fn plane_edge_buffer_offsets_y_and_skips_unknown() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        // Both endpoints known → one edge (12 floats); lifted by y_offset.
        let buf = s.build_plane_edge_buffer(&[1, 2], 5.0, 0.1);
        assert_eq!(buf.len(), EDGE_STRIDE);
        // Midpoint y = (0+4)/2 + 5 = 7 (origin y at index 7).
        assert!(approx(buf[7], 7.0));
        // Unknown endpoint → skipped (no drawn-set requirement, just presence).
        assert!(s.build_plane_edge_buffer(&[1, 999], 0.0, 0.1).is_empty());
    }

    // --- Wave 2 Feature 4: relation-type edge grammar -----------------------

    #[test]
    fn edge_style_code_classifies_predicates() {
        // Subclass/taxonomy family → 2 (dashed + dimmer), bare and IRI-qualified.
        assert_eq!(edge_style_code("subclass_of"), 2);
        assert_eq!(edge_style_code("subClassOf"), 2);
        assert_eq!(edge_style_code("rdfs:subClassOf"), 2);
        assert_eq!(
            edge_style_code("http://www.w3.org/2000/01/rdf-schema#subClassOf"),
            2
        );
        assert_eq!(edge_style_code("is_a"), 2);
        // Any other named predicate → 1 (typed, solid).
        assert_eq!(edge_style_code("references"), 1);
        assert_eq!(edge_style_code("relatedTo"), 1);
        // Empty/whitespace → 0 (untyped, faint).
        assert_eq!(edge_style_code(""), 0);
        assert_eq!(edge_style_code("   "), 0);
    }

    #[test]
    fn edge_style_code_prov_overrides_with_inferred() {
        // Asserted edges keep their predicate-derived code.
        assert_eq!(edge_style_code_prov("subclass_of", false), 2);
        assert_eq!(edge_style_code_prov("references", false), 1);
        assert_eq!(edge_style_code_prov("", false), 0);
        // Inferred edges are code 3 (amber-dashed) regardless of predicate —
        // epistemic status is the dominant visual channel.
        assert_eq!(edge_style_code_prov("subclass_of", true), STYLE_INFERRED);
        assert_eq!(edge_style_code_prov("references", true), STYLE_INFERRED);
        assert_eq!(edge_style_code_prov("", true), STYLE_INFERRED);
        assert_eq!(STYLE_INFERRED, 3);
    }

    #[test]
    fn edge_buffer_carries_style_in_custom_a() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 2.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        s.set_edge_styles(&[1, 2, 2, 3], &[2, 1]); // (1,2)=subclass, (2,3)=typed
        let _ = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        let buf = s.build_edge_buffer(&[1, 2, 2, 3], 0.1);
        assert_eq!(buf.len(), 2 * EDGE_STRIDE_TYPED);
        // custom.a is the 16th float of each 16-float instance (index 15).
        assert!(approx(buf[15], 2.0), "subclass edge → style 2 in custom.a");
        assert!(
            approx(buf[EDGE_STRIDE_TYPED + 15], 1.0),
            "typed edge → style 1"
        );
        // Direction-insensitive lookup: reversed pair resolves the same style.
        let buf_rev = s.build_edge_buffer(&[2, 1], 0.1);
        assert!(
            approx(buf_rev[15], 2.0),
            "style lookup ignores edge direction"
        );
        // Unknown edge → untyped (0).
        s.upsert(4, [0.0, 6.0, 0.0], 0, 0.0, 0.0);
        let _ = s.build_node_buffer(&[3, 4], 1.0, 0.7, 1.9);
        let buf_unknown = s.build_edge_buffer(&[3, 4], 0.1);
        assert!(approx(buf_unknown[15], 0.0), "unregistered edge → untyped");
    }

    // --- Wave 2 Feature 3: type show/hide filter ----------------------------

    #[test]
    fn type_filter_hides_class_and_its_edges() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 2.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        s.set_node_kind(1, KIND_KNOWLEDGE);
        s.set_node_kind(2, KIND_ONTOLOGY);
        s.set_node_kind(3, KIND_KNOWLEDGE);
        // All visible initially.
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            3 * NODE_STRIDE
        );
        // Hide ontology → node 2 drops; nodes 1,3 remain.
        s.set_type_visible(KIND_ONTOLOGY, false);
        assert!(!s.is_type_visible(KIND_ONTOLOGY));
        let buf = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), 2 * NODE_STRIDE, "hidden-class node dropped");
        assert_eq!(s.render_ids(), &[1, 3]);
        // Edge 1→2 loses an endpoint (2 hidden) → dropped; edge 1→3 survives.
        let ebuf = s.build_edge_buffer(&[1, 2, 1, 3], 0.1);
        assert_eq!(ebuf.len(), EDGE_STRIDE_TYPED, "edge to hidden node removed");
        // Re-show restores it.
        s.set_type_visible(KIND_ONTOLOGY, true);
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            3 * NODE_STRIDE
        );
    }

    /// A spoken name finds only what is on screen (ADR-2262).
    #[test]
    fn a_folded_hidden_type_or_filtered_node_is_not_found_by_name() {
        let mut s = RenderStore::new();
        for id in 1..=4 {
            s.upsert(id, [0.0, id as f32, 0.0], 0, 0.0, 0.0);
            s.set_node_kind(id, KIND_KNOWLEDGE);
            let label = format!("Violet Gate {id}");
            s.set_meta(id, String::new(), label, String::new(), String::new());
        }
        s.set_node_kind(2, KIND_ONTOLOGY);
        let found = |s: &RenderStore| {
            let mut ids = s.find_named("violet gate", |_| true).ids;
            ids.sort_unstable();
            ids
        };
        assert_eq!(found(&s), [1, 2, 3, 4]);
        s.set_type_visible(KIND_ONTOLOGY, false);
        assert_eq!(found(&s), [1, 3, 4]);
        filter_out(&mut s, &[1, 2, 3, 4], &[3]);
        s.build_node_buffer(&[1, 2, 3, 4], 1.0, 0.7, 1.9);
        assert_eq!(found(&s), [1, 4]);
        s.set_fold_plan(&[4], &[], &[]);
        assert_eq!(found(&s), [1]);
    }

    /// Grey `out` with the received filter (ADR-2188 D4): every id in `all` gets
    /// filter inputs, `out` below the quality threshold, the rest above it.
    fn filter_out(s: &mut RenderStore, all: &[u32], out: &[u32]) {
        use crate::settings_sync::{FilterInputs, NodeFilter};
        for &id in all {
            let q = if out.contains(&id) { 0.1 } else { 0.9 };
            s.set_filter_inputs(
                id,
                FilterInputs {
                    quality: Some(q),
                    ..Default::default()
                },
            );
        }
        s.set_node_filter(Some(NodeFilter {
            enabled: true,
            mode_and: true,
            ..NodeFilter::default()
        }));
    }

    /// Three nodes: 1 scored high, 2 scored low, 3 a linked page scored high.
    fn fill_quality(s: &mut RenderStore) {
        use crate::settings_sync::FilterInputs;
        for (id, q, linked) in [(1u32, 0.9f32, false), (2, 0.1, false), (3, 0.9, true)] {
            s.upsert(id, [0.0, id as f32, 0.0], 0, 0.0, 0.0);
            s.set_filter_inputs(
                id,
                FilterInputs {
                    quality: Some(q),
                    linked_page: linked,
                    ..Default::default()
                },
            );
        }
    }

    fn quality_store() -> RenderStore {
        let mut s = RenderStore::new();
        fill_quality(&mut s);
        s
    }

    fn levels(s: &mut RenderStore) -> Vec<u8> {
        let _ = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        (1..=3).map(|id| s.highlight_level_of(id)).collect()
    }

    #[test]
    fn the_quality_toggle_greys_low_quality_nodes_locally_and_off_restores() {
        // Audit A4: the headset's own quality toggle used to send filter_update and
        // grey nothing. It now greys on the next pack, with no server round trip.
        use crate::highlight::{LEVEL_GREY, LEVEL_NORMAL};
        use crate::settings_sync::NodeFilter;
        let mut s = quality_store();
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL; 3]);
        s.set_local_quality_filter(Some(NodeFilter::headset_quality(0.4)));
        assert_eq!(
            levels(&mut s),
            vec![LEVEL_NORMAL, LEVEL_GREY, LEVEL_GREY],
            "low quality greys; a linked page greys as the sent filter_update asks"
        );
        assert_eq!(s.filtered_out_count(), 2);
        assert!(s.node_filter().is_some());
        s.set_local_quality_filter(None);
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL; 3], "off restores");
        assert!(s.node_filter().is_none());
    }

    #[test]
    fn off_restores_the_received_filter_not_a_disabled_one() {
        // A received nodeFilter (web broadcast) stays the fallback underneath the
        // toggle, and arriving while the toggle is on does not override it.
        use crate::highlight::{LEVEL_GREY, LEVEL_NORMAL};
        use crate::settings_sync::NodeFilter;
        let mut s = quality_store();
        let received = NodeFilter {
            enabled: false,
            include_linked_pages: true,
            ..NodeFilter::default()
        };
        s.set_node_filter(Some(received));
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL; 3]);
        s.set_local_quality_filter(Some(NodeFilter::headset_quality(0.4)));
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL, LEVEL_GREY, LEVEL_GREY]);
        // A peer re-broadcasts while the toggle is on: the toggle still governs.
        s.set_node_filter(Some(received));
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL, LEVEL_GREY, LEVEL_GREY]);
        s.set_local_quality_filter(None);
        assert_eq!(
            levels(&mut s),
            vec![LEVEL_NORMAL; 3],
            "back to the received filter"
        );
        assert_eq!(s.node_filter(), Some(received));
    }

    #[test]
    fn the_local_quality_filter_survives_a_store_clear() {
        // A reconnect clears the store; the operator's toggle is view state and stays
        // on, so the fresh snapshot greys as soon as its filter inputs land.
        use crate::highlight::{LEVEL_GREY, LEVEL_NORMAL};
        use crate::settings_sync::NodeFilter;
        let mut s = quality_store();
        s.set_local_quality_filter(Some(NodeFilter::headset_quality(0.4)));
        s.clear();
        assert!(
            s.local_quality_filter().is_some(),
            "clear() keeps the toggle"
        );
        fill_quality(&mut s);
        assert_eq!(levels(&mut s), vec![LEVEL_NORMAL, LEVEL_GREY, LEVEL_GREY]);
    }

    #[test]
    fn node_filter_greys_without_removing_and_type_scoping_still_removes() {
        // ADR-2188 D4 + ADR-2189 §5: the received filter greys out; the type filter
        // (Layers › Populations) is scoping and still removes.
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(2, [0.0, 2.0, 0.0], 0, 0.0, 0.0);
        s.upsert(3, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        let before = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        filter_out(&mut s, &[1, 2, 3], &[2]);
        let buf = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(buf.len(), 3 * NODE_STRIDE, "a filtered node is still drawn");
        assert_eq!(s.highlight_level_of(2), crate::highlight::LEVEL_GREY);
        assert_eq!(s.filtered_out_count(), 1);
        let n2 = &buf[NODE_STRIDE..2 * NODE_STRIDE];
        assert_eq!(n2[19], 0.0, "custom.a carries the grey level");
        assert_eq!(n2[16], 0.0, "no centrality halo on a greyed node");
        assert!(
            (n2[12] - n2[13]).abs() < 0.05 && (n2[13] - n2[14]).abs() < 0.05,
            "desaturated"
        );
        assert_eq!(buf[19], 1.0, "node 1 normal");
        let ebuf = s.build_edge_buffer(&[1, 2, 1, 3], 0.1);
        assert_eq!(
            ebuf.len(),
            2 * EDGE_STRIDE_TYPED,
            "the edge to a greyed node stays"
        );
        assert_eq!(ebuf[12], 1.0, "1-2 greyed (custom.r)");
        assert_eq!(ebuf[EDGE_STRIDE_TYPED + 12], 0.0, "1-3 normal");
        s.set_node_filter(None);
        let after = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(s.filtered_out_count(), 0);
        assert_eq!(&after[12..16], &before[12..16], "colour restored");
        // Type scoping removes.
        s.set_node_kind(2, KIND_ONTOLOGY);
        s.set_type_visible(KIND_ONTOLOGY, false);
        assert_eq!(
            s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9).len(),
            2 * NODE_STRIDE
        );
        assert_eq!(s.filtered_out_count(), 0, "scoping is not a grey");
    }

    #[test]
    fn mask_is_applied_on_the_plan_path_without_invalidating_the_plan() {
        // A hover or selection write must reach the headset's LOD path, which replays
        // the pack plan while visual_epoch is unchanged, and must not force a repack.
        let mut s = RenderStore::new();
        for i in 0..4u32 {
            s.upsert(i + 1, [i as f32 * 3.0, 0.0, 0.0], 0, 0.5, 0.0);
        }
        let ids = [1, 2, 3, 4];
        let cam = [100.0, 0.0, 0.0];
        s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
        s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
        let epoch = s.visual_epoch;
        let plain = s.impostor_node_buffer().to_vec();
        assert_eq!(plain.len(), 4 * NODE_STRIDE);
        assert!(s.set_highlight_ids(crate::highlight::HOVERED, &[3]));
        assert!(
            !s.set_highlight_ids(crate::highlight::HOVERED, &[3]),
            "unchanged set is a no-op"
        );
        s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
        assert_eq!(s.visual_epoch, epoch, "a mask write never bumps the epoch");
        let lit = s.impostor_node_buffer().to_vec();
        let k = lit
            .chunks(NODE_STRIDE)
            .position(|c| (c[11] - 0.0).abs() < 1e-6 && (c[3] - 6.0).abs() < 1e-6)
            .expect("node 3 present");
        let c = &lit[k * NODE_STRIDE..(k + 1) * NODE_STRIDE];
        let p = &plain[k * NODE_STRIDE..(k + 1) * NODE_STRIDE];
        assert_eq!(c[19], 2.0, "emphasis level in custom.a");
        assert!(
            (c[0] / p[0] - crate::highlight::EMPHASIS_SIZE).abs() < 1e-4,
            "larger"
        );
        assert!(
            c[12] > p[12] - 1e-6 && c[13] >= p[13] && c[14] >= p[14],
            "lifted colour"
        );
        // A filtered-out node that is hovered is emphasised, not greyed.
        filter_out(&mut s, &[1, 2, 3, 4], &[1, 2, 3, 4]);
        s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
        assert_eq!(s.highlight_level_of(3), crate::highlight::LEVEL_EMPHASIS);
        assert_eq!(s.highlight_level_of(1), crate::highlight::LEVEL_GREY);
        assert!(s.set_highlight_ids(crate::highlight::HOVERED, &[]));
        assert_eq!(s.highlight_level_of(3), crate::highlight::LEVEL_GREY);
    }

    #[test]
    fn the_far_ribbons_pick_up_a_mask_change_on_the_plan_path() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.5, 0.0);
        s.upsert(2, [5.0, 0.0, 0.0], 0, 0.5, 0.0);
        s.upsert(3, [0.0, 5.0, 0.0], 0, 0.5, 0.0);
        let ids = [1, 2, 3];
        let pairs = [1, 2, 1, 3];
        let cam = [100.0, 100.0, 100.0];
        for _ in 0..2 {
            s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
            s.build_edge_buffer_lod(&pairs, 0.1, cam, 0, 1.0);
        }
        assert!(s
            .ribbon_edge_buffer()
            .chunks(EDGE_STRIDE_TYPED)
            .all(|e| e[12] == 0.0));
        filter_out(&mut s, &[1, 2, 3], &[2]);
        s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, 1.0);
        s.build_edge_buffer_lod(&pairs, 0.1, cam, 0, 1.0);
        let greyed = s
            .ribbon_edge_buffer()
            .chunks(EDGE_STRIDE_TYPED)
            .filter(|e| e[12] == 1.0)
            .count();
        assert_eq!(greyed, 1, "exactly the edge touching the greyed node");
        assert_eq!(
            s.ribbon_edge_buffer().len(),
            2 * EDGE_STRIDE_TYPED,
            "nothing removed"
        );
    }

    #[test]
    fn greyed_nodes_get_no_hull_and_no_label_rank() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.9, 0.0);
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.5, 0.0);
        s.upsert(3, [2.0, 0.0, 0.0], 0, 0.1, 0.0);
        for id in 1..=3u32 {
            s.meta.insert(
                id,
                NodeMeta {
                    label: format!("n{id}"),
                    ..Default::default()
                },
            );
        }
        assert_eq!(
            s.rank_label_candidates(&[3, 1, 2, 1, 99]),
            vec![1, 2, 3],
            "centrality first, dedup, unknown dropped"
        );
        filter_out(&mut s, &[1, 2, 3], &[1]);
        let _ = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(
            s.rank_label_candidates(&[1, 2, 3]),
            vec![2, 3],
            "a greyed node gets no label"
        );
        assert_eq!(s.hull_points().len(), 2, "a greyed node is not hulled");
    }

    #[test]
    fn type_filter_unknown_kind_is_visible() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        // No kind recorded; hiding a class must not hide an un-kinded node.
        s.set_type_visible(KIND_AGENT, false);
        assert_eq!(s.build_node_buffer(&[1], 1.0, 0.7, 1.9).len(), NODE_STRIDE);
        // Out-of-range class code is a no-op, not a panic.
        s.set_type_visible(9, false);
        assert!(s.is_type_visible(9));
    }

    // --- Wave 2 Feature 1: additive expansion merge -------------------------

    #[test]
    fn append_new_edges_dedups_and_appends() {
        let mut flat = vec![1, 2, 2, 3];
        let mut weights = vec![1.0, 1.0];
        let mut types = vec!["references".to_string(), "".to_string()];
        // New: (2,3) already present (as-is), (3,2) present reversed, (3,4) fresh,
        // (5,5) self-loop dropped, (1,2) present.
        let added = append_new_edges(
            &mut flat,
            &mut weights,
            &mut types,
            &[2, 3, 3, 2, 3, 4, 5, 5, 1, 2],
            &[1.0, 1.0, 2.0, 1.0, 1.0],
            &[
                "x".into(),
                "x".into(),
                "subclass_of".into(),
                "x".into(),
                "x".into(),
            ],
        );
        assert_eq!(added, 1, "only (3,4) is genuinely new");
        assert_eq!(flat, vec![1, 2, 2, 3, 3, 4], "fresh edge appended once");
        assert_eq!(weights.len(), 3);
        assert_eq!(types[2], "subclass_of", "new edge's type carried through");
    }

    #[test]
    fn append_new_edges_registers_styles_on_the_tail() {
        // Simulates the client merge path: append, then register styles for the
        // appended tail so the new edge renders with its predicate style.
        let mut s = RenderStore::new();
        s.upsert(3, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(4, [0.0, 2.0, 0.0], 0, 0.0, 0.0);
        let mut flat: Vec<i32> = vec![];
        let mut weights: Vec<f32> = vec![];
        let mut types: Vec<String> = vec![];
        let before = flat.len();
        let added = append_new_edges(
            &mut flat,
            &mut weights,
            &mut types,
            &[3, 4],
            &[1.0],
            &["subclass_of".into()],
        );
        assert_eq!(added, 1);
        let tail_pairs = &flat[before..];
        let tail_codes: Vec<u8> = types[before / 2..]
            .iter()
            .map(|t| edge_style_code(t))
            .collect();
        s.merge_edge_styles(tail_pairs, &tail_codes);
        let _ = s.build_node_buffer(&[3, 4], 1.0, 0.7, 1.9);
        let buf = s.build_edge_buffer(&[3, 4], 0.1);
        assert!(
            approx(buf[15], 2.0),
            "merged subclass edge styled after append"
        );
    }

    // --- Wave 2 Feature 2: top-by-centrality for search-teleport -------------

    #[test]
    fn top_by_centrality_ranks_labelled_nodes() {
        let mut s = RenderStore::new();
        for (id, cen) in [(1u32, 0.2), (2, 0.9), (3, 0.5), (4, 0.7)] {
            s.upsert(id, [0.0; 3], 0, 0.0, cen);
            s.set_meta(
                id,
                "".into(),
                format!("Node {id}"),
                "page".into(),
                "".into(),
            );
        }
        // A node with NO label is ineligible even at high centrality.
        s.upsert(5, [0.0; 3], 0, 0.0, 1.0);
        let top = s.top_by_centrality(3);
        assert_eq!(
            top,
            vec![2, 4, 3],
            "highest-centrality labelled nodes, desc"
        );
        assert!(
            !s.top_by_centrality(10).contains(&5),
            "unlabelled node excluded"
        );
        assert!(s.top_by_centrality(0).is_empty(), "max 0 → empty");
    }

    #[test]
    fn top_by_centrality_resolves_through_fold() {
        let mut s = RenderStore::new();
        for (id, cen) in [(1u32, 0.3), (2, 0.9), (3, 0.6)] {
            s.upsert(id, [0.0; 3], 0, 0.0, cen);
            s.set_meta(
                id,
                "".into(),
                format!("Node {id}"),
                "page".into(),
                "".into(),
            );
        }
        s.set_fold_plan(&[], &[2], &[1]); // member 2 → rep 1
        let top = s.top_by_centrality(10);
        assert!(
            top.contains(&1),
            "folded member resolves to its representative"
        );
        assert!(!top.contains(&2), "member never returned directly");
        assert!(top.contains(&3));
    }

    // --- Per-node metadata sizing (desktop parity) --------------------------

    #[test]
    fn compute_degrees_counts_incident_edges() {
        let mut s = RenderStore::new();
        s.compute_degrees(&[1, 2, 1, 3, 2, 3]);
        assert_eq!(s.degree_of(1), 2);
        assert_eq!(s.degree_of(2), 2);
        assert_eq!(s.degree_of(3), 2);
        assert_eq!(s.degree_of(99), 0, "unknown node → degree 0");
        // Additive update (expansion merge path) bumps both endpoints.
        s.add_degrees(&[1, 4]);
        assert_eq!(s.degree_of(1), 3, "additive degree bump on merge");
        assert_eq!(s.degree_of(4), 1);
        // compute_degrees replaces (not accumulates).
        s.compute_degrees(&[1, 2]);
        assert_eq!(s.degree_of(1), 1, "compute_degrees resets before counting");
        assert_eq!(s.degree_of(3), 0);
    }

    #[test]
    fn set_file_size_merges_with_label_meta() {
        let mut s = RenderStore::new();
        s.set_meta(1, "".into(), "Page A".into(), "page".into(), "".into());
        s.set_file_size(1, 4096); // poll sets file_size AFTER set_meta
        assert_eq!(s.file_size_of(1), 4096);
        assert_eq!(
            s.label_of(1),
            "Page A",
            "label preserved alongside file_size"
        );
        // file_size can also arrive before label meta without being clobbered:
        // set_meta replaces the entry, so the poll order (meta then size) is the
        // contract — but an early file_size on a fresh node is retained until then.
        s.set_file_size(2, 128);
        assert_eq!(s.file_size_of(2), 128);
        assert_eq!(s.file_size_of(3), 0, "unknown node → 0");
    }

    #[test]
    fn node_size_zero_metadata_equals_base_band() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0, 0.0, 0.0], 0, 0.0, 1.0); // max centrality
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 0.0); // zero centrality
        let buf = s.build_node_buffer(&[1, 2], 2.0, 0.7, 1.9);
        // Zero-metadata node → multiplier 1.0 → exactly the previous size.
        assert!(
            approx(buf[0], 3.8),
            "zero-meta max-centrality node keeps base size"
        );
        assert!(
            approx(buf[NODE_STRIDE], 1.4),
            "zero-meta min-centrality node keeps base"
        );
    }

    #[test]
    fn node_size_grows_with_degree_and_filesize_then_caps() {
        let mut s = RenderStore::new();
        s.upsert(1, [0.0; 3], 0, 0.0, 0.0); // leaf, zero centrality
        s.upsert(2, [1.0, 0.0, 0.0], 0, 0.0, 1.0); // hub, max centrality
        s.set_file_size(2, 5_000_000);
        let mut edges: Vec<i32> = Vec::new();
        for other in 100..300i32 {
            edges.push(2);
            edges.push(other);
        }
        s.compute_degrees(&edges);
        let comp = 1.0_f32;
        let buf = s.build_node_buffer(&[1, 2], comp, 0.7, 1.9);
        let leaf = buf[0];
        let hub = buf[NODE_STRIDE];
        assert!(
            hub > leaf,
            "hub with degree+file is larger than a bare leaf"
        );
        let cap = comp * 1.9 * META_SIZE_CAP_FACTOR;
        assert!(approx(hub, cap), "giant hub clamps to the VR occlusion cap");
    }

    #[test]
    fn node_size_representative_sizes_by_own_metadata_not_group() {
        let mut s = RenderStore::new();
        for id in [1u32, 2, 3] {
            s.upsert(id, [id as f32, 0.0, 0.0], 0, 0.0, 0.0);
        }
        s.set_file_size(2, 9_000_000);
        s.set_file_size(3, 9_000_000);
        let mut edges: Vec<i32> = Vec::new();
        for other in 100..200i32 {
            edges.push(2);
            edges.push(other);
            edges.push(3);
            edges.push(other);
        }
        s.compute_degrees(&edges);
        // Rep 1 drawn with NO fold → its own (zero) metadata size.
        let bare = s.build_node_buffer(&[1], 1.0, 0.7, 1.9)[0];
        // Fold 2,3 → rep 1. The representative is emitted first (index 0); under the
        // animated-fold model members may also stay visible in-transit, but the rep's
        // OWN size must be unchanged — it never inflates to the heavy members' size.
        s.set_fold_plan(&[], &[2, 3], &[1, 1]);
        let folded = s.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        assert_eq!(s.render_ids()[0], 1, "representative drawn first");
        assert!(
            approx(folded[0], bare),
            "rep sizes by its own metadata, not the group's"
        );
    }

    // ── ADR-2034: action/state precedence and evidence expiry ──────────────

    #[test]
    fn a_reordered_old_action_cannot_resurrect_a_completed_agent() {
        // The closeout finding: every action set WORKING without checking the
        // timestamp, so a delayed action arriving after a completion flipped the
        // agent back to working and re-drew its beam.
        let mut s = RenderStore::new();
        assert!(s.record_agent_action(5, 20, 0, 1_000, "reading"));
        assert!(s.set_agent_state_at(5, "done", "", 2_000));
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_DONE);

        // An action stamped BEFORE the completion arrives late. It is dropped
        // whole: status, target and action type all stand.
        assert!(
            !s.record_agent_action(5, 99, 3, 1_500, "stale work"),
            "an action older than the newest evidence must be refused"
        );
        let rec = s.agent_rec(5).unwrap();
        assert_eq!(rec.status, AGENT_DONE, "completion still stands");
        assert_eq!(rec.target_node_id, 20, "stale action did not retarget");
        assert_eq!(rec.task, "reading", "stale action did not rewrite the task");
        assert_eq!(s.agent_actions_stale(), 1);
        // The dropped action is not counted as ingested activity either.
        assert_eq!(s.agent_actions_total(), 1);
    }

    #[test]
    fn a_genuinely_newer_action_still_supersedes_a_completion() {
        // Precedence is by timestamp, not by channel: the state channel does not
        // get to freeze an agent for ever.
        let mut s = RenderStore::new();
        assert!(s.record_agent_action(5, 20, 0, 1_000, ""));
        assert!(s.set_agent_state_at(5, "done", "", 2_000));
        assert!(s.record_agent_action(5, 21, 1, 3_000, "next job"));
        let rec = s.agent_rec(5).unwrap();
        assert_eq!(rec.status, AGENT_WORKING);
        assert_eq!(rec.target_node_id, 21);
        assert_eq!(rec.task, "next job");
    }

    #[test]
    fn an_out_of_order_state_update_is_refused() {
        let mut s = RenderStore::new();
        assert!(s.record_agent_action(5, 20, 0, 5_000, ""));
        // A completion report stamped before the action we already applied.
        assert!(!s.set_agent_state_at(5, "done", "", 4_000));
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_WORKING);
        assert_eq!(s.agent_states_stale(), 1);
    }

    #[test]
    fn an_untimestamped_state_update_is_treated_as_current() {
        // The JSON channel carries no timestamp; "now" is the only honest reading,
        // so it supersedes evidence already applied but not a later action.
        let mut s = RenderStore::new();
        s.record_agent_action(5, 20, 0, 1_000, "");
        assert!(s.set_agent_state(5, "done", ""));
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_DONE);
        // A later action still wins.
        assert!(s.record_agent_action(5, 20, 0, 1_001, ""));
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_WORKING);
    }

    #[test]
    fn timestamp_comparison_survives_the_u32_wrap() {
        // Action timestamps are server ms % u32::MAX and wrap every ~49.7 days.
        // A naive `a > b` would freeze every agent at the wrap point.
        assert!(ts_is_newer(5, u32::MAX - 5), "just after the wrap is newer");
        assert!(!ts_is_newer(u32::MAX - 5, 5), "and the reverse is older");
        assert!(ts_is_newer(1_001, 1_000));
        assert!(!ts_is_newer(1_000, 1_000), "equal is not strictly newer");

        let mut s = RenderStore::new();
        assert!(s.record_agent_action(5, 20, 0, u32::MAX - 5, ""));
        // The clock wraps; this action is genuinely newer and must be applied.
        assert!(s.record_agent_action(5, 21, 0, 5, ""));
        assert_eq!(s.agent_rec(5).unwrap().target_node_id, 21);
    }

    #[test]
    fn stale_evidence_expires_a_live_status_and_removes_its_beam() {
        let mut s = RenderStore::new();
        s.upsert(5, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
        s.upsert(20, [0.0, 4.0, 0.0], 0, 0.0, 0.0);
        s.record_agent_action(5, 20, 0, 1_000, "reading");
        s.set_agent_anchors(&[5], &[[0.0, 0.0, 0.0]]);
        s.build_node_buffer(&[5, 20], 1.0, 0.7, 1.9);
        assert_eq!(
            s.build_beam_buffer(1.0).len(),
            EDGE_STRIDE_TYPED,
            "beam while fresh"
        );

        // Well inside the TTL: nothing changes.
        assert_eq!(
            s.expire_stale_agents(1_000 + AGENT_EVIDENCE_TTL_MS, AGENT_EVIDENCE_TTL_MS),
            0
        );
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_WORKING);

        // Past the TTL: demoted to idle, target dropped, beam gone.
        assert_eq!(
            s.expire_stale_agents(1_001 + AGENT_EVIDENCE_TTL_MS, AGENT_EVIDENCE_TTL_MS),
            1
        );
        let rec = s.agent_rec(5).unwrap();
        assert_eq!(rec.status, AGENT_IDLE);
        assert_eq!(rec.target_node_id, 0);
        assert!(rec.expired);
        assert!(
            s.build_beam_buffer(1.0).is_empty(),
            "expired agent draws no beam"
        );
        assert_eq!(s.agent_expiries_total(), 1);
    }

    #[test]
    fn expiry_demotes_blocked_but_leaves_a_reported_completion_alone() {
        let mut s = RenderStore::new();
        s.record_agent_action(5, 20, 0, 1_000, "");
        s.set_agent_state_at(5, "blocked", "", 1_100);
        s.record_agent_action(6, 21, 0, 1_000, "");
        s.set_agent_state_at(6, "done", "", 1_100);

        assert_eq!(s.expire_stale_agents(100_000, AGENT_EVIDENCE_TTL_MS), 1);
        // BLOCKED is a live claim derived from stale evidence — it decays.
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_IDLE);
        // DONE is a reported outcome, not a live claim — it does not decay.
        assert_eq!(s.agent_rec(6).unwrap().status, AGENT_DONE);
    }

    #[test]
    fn a_future_stamped_action_is_not_expired_by_a_lagging_clock() {
        // If the render clock has not yet reached the action's timestamp the age
        // subtraction wraps; expiry must not read that as ancient.
        let mut s = RenderStore::new();
        s.record_agent_action(5, 20, 0, 50_000, "");
        assert_eq!(s.expire_stale_agents(1_000, AGENT_EVIDENCE_TTL_MS), 0);
        assert_eq!(s.agent_rec(5).unwrap().status, AGENT_WORKING);
    }

    #[test]
    fn refreshed_evidence_clears_the_expired_marker() {
        let mut s = RenderStore::new();
        s.record_agent_action(5, 20, 0, 1_000, "");
        s.expire_stale_agents(100_000, AGENT_EVIDENCE_TTL_MS);
        assert!(s.agent_rec(5).unwrap().expired);
        // The agent comes back: a fresh action re-arms it.
        assert!(s.record_agent_action(5, 22, 0, 100_001, ""));
        let rec = s.agent_rec(5).unwrap();
        assert!(!rec.expired);
        assert_eq!(rec.status, AGENT_WORKING);
        assert_eq!(rec.target_node_id, 22);
    }

    #[test]
    fn an_agent_nothing_names_any_more_leaves_the_headset() {
        let mut s = RenderStore::new();
        s.set_clock_ms(1_000.0);
        s.record_agent_action(5, 20, 0, 1_000, "");
        s.set_agent_state_at(6, "done", "", 1_000);
        s.set_agent_state_at(7, "working", "", 1_000);
        s.set_agent_anchors(&[5], &[[1.0, 0.0, 0.0]]);

        s.set_clock_ms(1_000.0 + AGENT_SILENCE_TTL_MS);
        assert!(s.retire_silent_agents().is_empty(), "not a moment early");
        // A repeat of old news is no evidence of work, but the agent is there.
        assert!(!s.set_agent_state_at(7, "working", "", 900));

        s.set_clock_ms(1_001.0 + AGENT_SILENCE_TTL_MS);
        let mut gone = s.retire_silent_agents();
        gone.sort_unstable();
        assert_eq!(gone, [5, 6], "at work or finished");
        assert_eq!(s.agent_ids(), [7]);
        assert_eq!(s.agent_anchor(5), None);
        // One that comes back is embodied again.
        assert!(s.record_agent_action(5, 20, 0, 2_000, ""));
        assert_eq!(s.agent_ids(), [5, 7]);
    }

    /// One producer's timestamps an hour ahead must not empty the room.
    #[test]
    fn a_fast_producer_clock_retires_nobody() {
        let mut s = RenderStore::new();
        s.set_clock_ms(1_000.0);
        s.record_agent_action(5, 20, 0, 1_000, "");
        s.record_agent_action(6, 20, 0, 3_601_000, "");
        s.expire_stale_agents(3_601_000, AGENT_EVIDENCE_TTL_MS);
        assert!(s.retire_silent_agents().is_empty());
        assert_eq!(s.agent_ids(), [5, 6]);
    }

    // --- ADR-2135 agent drift -------------------------------------------------

    #[test]
    fn agent_drift_follows_the_target_population_and_returns_home() {
        let mut s = RenderStore::new();
        s.set_node_kind(10, KIND_KNOWLEDGE);
        s.set_node_kind(11, KIND_ONTOLOGY);
        s.record_agent_action(0x8000_0005, 11, 0, 1000, "");
        s.record_agent_drift(0x8000_0005, 11, 0.0);
        s.step_agent_drift(0.0);
        assert_eq!(s.agent_drift_offset(5), [0.0; 3], "spawns at the centroid");
        for i in 1..=40 {
            s.step_agent_drift(i as f64 * 0.1);
        }
        let o = s.agent_drift_offset(0x8000_0005);
        assert!(o[0] > 10.0, "towards the ontology (front-right): {o:?}");
        for i in 0..400 {
            s.step_agent_drift(4.0 + i as f64 * 0.5);
        }
        assert_eq!(s.agent_drift_offset(5), [0.0; 3], "idle: back home");
    }

    #[test]
    fn agent_drift_ignores_agent_and_unknown_targets() {
        let mut s = RenderStore::new();
        s.set_node_kind(12, 2); // agent class
        s.record_agent_drift(5, 12, 0.0);
        s.record_agent_drift(5, 99, 0.0);
        for i in 0..20 {
            s.step_agent_drift(i as f64 * 0.1);
        }
        assert_eq!(s.agent_drift_offset(5), [0.0; 3]);
    }

    #[test]
    fn memory_drift_names_one_agent_or_shares_across_the_registry() {
        let mut s = RenderStore::new();
        s.record_agent_action(1, 50, 0, 10, "");
        s.record_agent_action(2, 50, 0, 10, "");
        s.step_agent_drift(0.0);
        s.record_memory_drift(Some(0x8000_0001), 0.0);
        s.record_memory_drift(None, 0.0);
        for i in 1..=40 {
            s.step_agent_drift(i as f64 * 0.1);
        }
        let a = s.agent_drift_offset(1);
        let b = s.agent_drift_offset(2);
        assert!(
            a[2] < b[2] && b[2] < -1.0,
            "both behind, the named one further: {a:?} {b:?}"
        );
        s.clear();
        assert_eq!(s.agent_drift_offset(1), [0.0; 3], "clear resets drift");
    }

    /// The headset and the desktop chase their server targets with the SAME time constant, so a
    /// node moves the same way on both and the effect of a force reads the same. The value is
    /// defined in two places only because they are two languages; this pins them together.
    #[test]
    fn xr_and_web_chase_with_the_same_time_constant() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let web =
            std::fs::read_to_string(root.join("client/src/features/graph/workers/graph.worker.ts"))
                .expect("web worker source");
        let xr = std::fs::read_to_string(root.join("xr-client/scripts/graph_scene.gd"))
            .expect("graph_scene.gd");
        let find = |src: &str, key: &str| -> f32 {
            let at = src.find(key).unwrap_or_else(|| panic!("{key} not found"));
            let tail = &src[at + key.len()..];
            let num: String = tail
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            num.parse()
                .unwrap_or_else(|_| panic!("no number after {key}"))
        };
        assert_eq!(
            find(&web, "responseMs:"),
            find(&xr, "const CHASE_MS"),
            "web responseMs vs XR CHASE_MS"
        );
    }

    // --- Edge/node coincidence (viz/edge-tracking) --------------------------------
    //
    // Invariant: every drawn edge endpoint equals its node's DRAWN (chased) position in
    // the same frame, never the raw server target. These use the real pack functions and
    // decode the 12-float transform back to endpoints, so a lagging path shows as a gap.

    /// Endpoints `(a, b)` of one packed edge instance (`edge_transform12` layout:
    /// origin = midpoint, local-Y column = span vector).
    fn edge_ends(inst: &[f32]) -> ([f32; 3], [f32; 3]) {
        let o = [inst[3], inst[7], inst[11]];
        let h = [inst[1] * 0.5, inst[5] * 0.5, inst[9] * 0.5];
        (
            [o[0] - h[0], o[1] - h[1], o[2] - h[2]],
            [o[0] + h[0], o[1] + h[1], o[2] + h[2]],
        )
    }

    fn v_eq(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
    }

    /// Whether the edge instance joins `p` and `q` (either direction).
    fn joins(inst: &[f32], p: [f32; 3], q: [f32; 3]) -> bool {
        let (a, b) = edge_ends(inst);
        (v_eq(a, p) && v_eq(b, q)) || (v_eq(a, q) && v_eq(b, p))
    }

    /// Whether any node instance in `bufs` is drawn at `p`.
    fn node_drawn_at(bufs: &[&[f32]], p: [f32; 3]) -> bool {
        bufs.iter().any(|b| {
            b.chunks_exact(NODE_STRIDE)
                .any(|n| v_eq([n[3], n[7], n[11]], p))
        })
    }

    /// Well-separated chain 1-2-3-4-5-6 along +X, edges between neighbours.
    fn chain_store() -> (RenderStore, Vec<i32>, Vec<i32>) {
        let mut s = RenderStore::new();
        for id in 1u32..=6 {
            s.upsert(id, [id as f32 * 10.0, 0.0, 0.0], 0, 0.0, 0.0);
        }
        let ids: Vec<i32> = (1..=6).collect();
        let pairs = vec![1, 2, 2, 3, 3, 4, 4, 5, 5, 6];
        (s, ids, pairs)
    }

    #[test]
    fn edge_follows_the_eased_position_not_the_server_target() {
        let (mut s, ids, pairs) = chain_store();
        s.upsert(3, [30.0, 50.0, 0.0], 0, 0.0, 0.0); // server moves node 3; it has not arrived
        s.hunt(0.3, None, [0.0; 3]);
        let drawn3 = s.position_of(3);
        assert!(
            drawn3[1] > 1.0 && drawn3[1] < 49.0,
            "node 3 is mid-ease: {drawn3:?}"
        );
        let nodes = s.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        assert!(node_drawn_at(&[&nodes], drawn3));
        let edges = s.build_edge_buffer(&pairs, 0.1);
        let (p2, p4) = (s.position_of(2), s.position_of(4));
        assert!(
            joins(&edges[16..32], p2, drawn3),
            "edge 2-3 ends at the eased node 3"
        );
        assert!(
            joins(&edges[32..48], drawn3, p4),
            "edge 3-4 ends at the eased node 3"
        );
    }

    #[test]
    fn edges_follow_two_held_nodes_in_the_same_frame() {
        let (mut s, ids, pairs) = chain_store();
        let hands = [(2u32, [20.0, 7.0, 3.0]), (5u32, [50.0, -9.0, 4.0])];
        s.hunt_grabs(0.3, &hands);
        let nodes = s.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        let edges = s.build_edge_buffer(&pairs, 0.1);
        for (id, p) in hands {
            assert!(
                node_drawn_at(&[&nodes], p),
                "held node {id} drawn at the hand"
            );
        }
        assert!(joins(&edges[0..16], s.position_of(1), hands[0].1));
        assert!(joins(&edges[16..32], hands[0].1, s.position_of(3)));
        assert!(joins(&edges[48..64], s.position_of(4), hands[1].1));
        assert!(joins(&edges[64..80], hands[1].1, s.position_of(6)));
    }

    #[test]
    fn edge_to_a_member_folding_in_ends_at_the_member_itself() {
        let (mut s, ids, pairs) = chain_store();
        s.set_fold_plan(&[], &[3], &[1]); // 3 folds into 1
        s.hunt(0.2, None, [0.0; 3]);
        let m = s.position_of(3);
        assert!(m[0] > 10.0 && m[0] < 30.0, "member is in transit: {m:?}");
        let nodes = s.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        assert!(
            node_drawn_at(&[&nodes], m),
            "member drawn at its eased position"
        );
        let edges = s.build_edge_buffer(&pairs, 0.1);
        let hit = edges
            .chunks_exact(16)
            .any(|e| joins(e, s.position_of(4), m));
        assert!(
            hit,
            "edge 3-4 ends at the in-transit member, not the representative"
        );
    }

    #[test]
    fn edge_to_a_fully_folded_member_ends_at_the_drawn_representative() {
        let (mut s, ids, pairs) = chain_store();
        s.set_fold_plan(&[], &[3], &[1]);
        for _ in 0..200 {
            s.hunt(0.5, None, [0.0; 3]);
        }
        let rep = s.position_of(1);
        let nodes = s.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        assert!(!node_drawn_at(&[&nodes], s.position_of(3)) || v_eq(s.position_of(3), rep));
        assert!(node_drawn_at(&[&nodes], rep));
        let edges = s.build_edge_buffer(&pairs, 0.1);
        assert!(
            edges
                .chunks_exact(16)
                .any(|e| joins(e, rep, s.position_of(4))),
            "3-4 remaps to 1-4"
        );
        // The LOD (fold-active) path agrees.
        let mut l = s;
        let _ = l.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, [0.0; 3], 100, f32::INFINITY);
        let lod = l
            .build_edge_buffer_lod(&pairs, 0.1, [0.0; 3], 100, f32::INFINITY)
            .to_vec();
        assert!(lod
            .chunks_exact(16)
            .any(|e| joins(e, rep, l.position_of(4))));
    }

    /// The box of a pack is that of what it drew: it follows moved nodes on a reused plan, and is
    /// the same as looking every node up.
    #[test]
    fn the_drawn_box_follows_the_nodes_of_the_last_pack() {
        let (mut s, ids, _) = chain_store();
        assert_eq!(s.drawn_aabb(), None, "nothing is packed yet");
        for frame in 0..3 {
            s.upsert(3, [30.0, 7.0 * frame as f32, -frame as f32], 0, 0.0, 0.0);
            let _ = s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, [0.0; 3], 2, f32::INFINITY);
            let looked_up =
                crate::binary_protocol::full_aabb_of(&ids, &[], |id| Some(s.position_of(id)));
            assert!(looked_up.is_some());
            assert_eq!(s.drawn_aabb(), looked_up, "frame {frame}");
        }
        let _ = s.build_node_buffer_lod(&[], 1.0, 0.7, 1.9, [0.0; 3], 2, f32::INFINITY);
        assert_eq!(s.drawn_aabb(), None, "an empty pack has no box");
    }

    /// Far-tier ribbons are re-transformed half per frame (`pack_edges_lod`), so after the
    /// nodes move with tiers unchanged some ribbons would still show last frame's endpoints.
    #[test]
    fn ribbons_track_moving_nodes_every_frame() {
        let (mut s, ids, pairs) = chain_store();
        let cam = [0.0; 3];
        let _ = s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, f32::INFINITY);
        let _ = s.build_edge_buffer_lod(&pairs, 0.1, cam, 0, f32::INFINITY);
        for frame in 0..6 {
            for id in 1u32..=6 {
                let y = (frame + 1) as f32 * 3.0 * if id % 2 == 0 { 1.0 } else { -1.0 };
                s.upsert(id, [id as f32 * 10.0, y, 0.0], 0, 0.0, 0.0);
            }
            s.hunt(0.5, None, [0.0; 3]);
            let _ = s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, f32::INFINITY);
            let near = s
                .build_edge_buffer_lod(&pairs, 0.1, cam, 0, f32::INFINITY)
                .len();
            assert_eq!(near, 0, "every edge is in the ribbon tier");
            let ribbons = s.ribbon_edge_buffer().to_vec();
            assert_eq!(ribbons.len(), 5 * 16);
            for (i, r) in ribbons.chunks_exact(16).enumerate() {
                let (a, b) = (s.position_of(i as u32 + 1), s.position_of(i as u32 + 2));
                assert!(joins(r, a, b), "frame {frame}: ribbon {i} lags its nodes");
            }
        }
    }

    /// Two volumes (pack slots) each keep their own ribbon refresh phase.
    #[test]
    fn ribbons_track_in_both_pack_slots() {
        let (mut s, ids, pairs) = chain_store();
        let cam = [0.0; 3];
        for slot in [1i64, 2] {
            s.select_pack_slot(slot);
            let _ = s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, f32::INFINITY);
            let _ = s.build_edge_buffer_lod(&pairs, 0.1, cam, 0, f32::INFINITY);
        }
        for frame in 0..5 {
            for id in 1u32..=6 {
                s.upsert(
                    id,
                    [id as f32 * 10.0, (frame + 1) as f32 * 2.0 * id as f32, 0.0],
                    0,
                    0.0,
                    0.0,
                );
            }
            s.hunt(0.5, None, [0.0; 3]);
            for slot in [1i64, 2] {
                s.select_pack_slot(slot);
                let _ = s.build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 0, f32::INFINITY);
                let _ = s.build_edge_buffer_lod(&pairs, 0.1, cam, 0, f32::INFINITY);
                for (i, r) in s.ribbon_edge_buffer().chunks_exact(16).enumerate() {
                    let (a, b) = (s.position_of(i as u32 + 1), s.position_of(i as u32 + 2));
                    assert!(joins(r, a, b), "slot {slot} frame {frame}: ribbon {i} lags");
                }
            }
        }
    }

    #[test]
    fn plane_edges_coincide_with_plane_nodes() {
        let (s, _ids, _pairs) = chain_store();
        let ids = [2, 3, 4];
        let nodes = s.build_plane_node_buffer(&ids, 100.0, 1.0, 0.7, 1.9);
        let edges = s.build_plane_edge_buffer(&[2, 3, 3, 4], 100.0, 0.1);
        let lift = |id: u32| {
            let mut p = s.position_of(id);
            p[1] += 100.0;
            p
        };
        assert!(node_drawn_at(&[&nodes], lift(3)));
        assert!(joins(&edges[0..12], lift(2), lift(3)));
        assert!(joins(&edges[12..24], lift(3), lift(4)));
    }

    /// Cost probe (not a gate): `cargo test --release -- --ignored --nocapture ribbon_refresh_cost`.
    #[test]
    #[ignore = "timing probe, run by hand"]
    fn ribbon_refresh_cost_at_production_density() {
        use crate::perf_fixture::production_store;
        let mut f = production_store(5_000, 20_000, 7);
        let ids = f.ids.clone();
        let pairs = f.pairs.clone();
        let cam = [0.0f32; 3];
        let mut ms = Vec::new();
        for frame in 0..130 {
            f.advance(frame);
            let _ = f
                .store
                .build_node_buffer_lod(&ids, 1.0, 0.7, 1.9, cam, 400, f32::INFINITY);
            let t = std::time::Instant::now();
            let _ = f
                .store
                .build_edge_buffer_lod(&pairs, 1.0, cam, 100, f32::INFINITY);
            if frame >= 30 {
                ms.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        ms.sort_by(|a, b| a.total_cmp(b));
        println!(
            "edge pack ms: median {:.3} p95 {:.3} ribbons {}",
            ms[50],
            ms[95],
            f.store.ribbon_edge_buffer().len() / 16
        );
    }

    // ---- cross-volume links: one resolver (owner rule 2026-11-01) ---------------------------
    //
    // A link end is `volume.xf * store.drawn_position_of(id)`, the same answer the edge pack
    // draws its ends with. These use the real `pack_links` and `build_edge_buffer`.

    const IDENT: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    /// Draw every node the store holds, as the frame's node pack does before the link tick.
    fn draw_all(s: &mut RenderStore) {
        let ids: Vec<i32> = s.all_ids().iter().map(|&i| i as i32).collect();
        let _ = s.build_node_buffer(&ids, 1.0, 0.7, 1.9);
    }

    fn vol(xf: [f32; 12]) -> LinkVolume {
        LinkVolume {
            state: LINK_VOL_DRAWABLE,
            xf,
            slot: 0,
        }
    }

    fn vol_in_slot(slot: i64) -> LinkVolume {
        LinkVolume { slot, ..vol(IDENT) }
    }

    fn spec(src: (usize, u32, usize), dst: (usize, u32, usize)) -> LinkSpec {
        LinkSpec {
            src_conn: src.0,
            src_id: src.1,
            src_vol: src.2,
            dst_conn: dst.0,
            dst_id: dst.1,
            dst_vol: dst.2,
            colour: [0.35, 0.85, 1.0, 1.0],
            lit: false,
        }
    }

    fn fold_3_into_1(s: &mut RenderStore) {
        s.set_fold_plan(&[], &[3], &[1]);
        for _ in 0..200 {
            s.hunt(0.5, None, [0.0; 3]);
        }
    }

    #[test]
    fn a_link_end_on_a_folded_node_lands_where_its_edges_land() {
        let (mut a, _, pairs) = chain_store();
        let (mut b, _, _) = chain_store();
        fold_3_into_1(&mut a);
        let rep = a.position_of(1);
        assert!(
            !v_eq(rep, a.raw_position_of(3)),
            "member 3 sits apart from its representative"
        );
        // Offset volumes prove the transform is applied to the resolved (representative) position.
        let xf = [1.0, 0.0, 0.0, 100.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let specs = [spec((0, 3, 0), (1, 2, 1))];
        let mut out = LinkFrame::default();
        draw_all(&mut a);
        draw_all(&mut b);
        pack_links(
            &[Some(&a), Some(&b)],
            &[vol(xf), vol(IDENT)],
            &specs,
            &IDENT,
            &mut out,
        );
        assert_eq!(out.links, 1);
        let end = out.segments[0].a;
        assert!(
            v_eq(end, [rep[0] + 100.0, rep[1], rep[2]]),
            "link end {end:?} is not on {rep:?}"
        );
        // The edge 3-4 in the same store ends at the same drawn point.
        let _ = a.build_node_buffer(&(1..=6).collect::<Vec<i32>>(), 1.0, 0.7, 1.9);
        let edges = a.build_edge_buffer(&pairs, 0.1);
        let at = [end[0] - 100.0, end[1], end[2]];
        assert!(
            edges
                .as_chunks::<16>()
                .0
                .iter()
                .any(|e| joins(e, at, a.position_of(4))),
            "the edge and the link end disagree about where node 3 is drawn"
        );
        // The target end is a plain node, resolved the same way.
        assert!(v_eq(out.segments[0].b, b.position_of(2)));
    }

    #[test]
    fn a_member_folding_in_has_its_link_end_on_the_member_like_its_edges() {
        let (mut a, _, pairs) = chain_store();
        a.set_fold_plan(&[], &[3], &[1]);
        a.hunt(0.2, None, [0.0; 3]);
        let m = a.raw_position_of(3);
        assert!(m[0] > 10.0 && m[0] < 30.0, "member is in transit: {m:?}");
        let mut out = LinkFrame::default();
        draw_all(&mut a);
        pack_links(
            &[Some(&a)],
            &[vol(IDENT)],
            &[spec((0, 3, 0), (0, 5, 0))],
            &IDENT,
            &mut out,
        );
        assert!(v_eq(out.segments[0].a, m));
        let _ = a.build_node_buffer(&(1..=6).collect::<Vec<i32>>(), 1.0, 0.7, 1.9);
        let edges = a.build_edge_buffer(&pairs, 0.1);
        assert!(edges
            .as_chunks::<16>()
            .0
            .iter()
            .any(|e| joins(e, m, a.position_of(4))));
    }

    #[test]
    fn a_link_with_a_filtered_end_is_not_drawn_and_is_not_unresolved() {
        // Owner rule 5: a link follows the same drawn test as the edge pack. A hidden class
        // removes the node, its edges and every link ending on it.
        let (mut a, _, pairs) = chain_store();
        a.set_node_kind(3, KIND_ONTOLOGY);
        let ids = (1..=6).collect::<Vec<i32>>();
        let specs = [spec((0, 3, 0), (0, 5, 0))];
        let mut out = LinkFrame::default();
        let _ = a.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        pack_links(&[Some(&a)], &[vol(IDENT)], &specs, &IDENT, &mut out);
        assert_eq!(out.links, 1, "both ends drawn: the link is drawn");

        a.set_type_visible(KIND_ONTOLOGY, false);
        let _ = a.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        let edges = a.build_edge_buffer(&pairs, 0.1);
        assert!(
            !edges
                .as_chunks::<16>()
                .0
                .iter()
                .any(|e| joins(e, a.position_of(3), a.position_of(4))),
            "the edge to the hidden node is gone"
        );
        pack_links(&[Some(&a)], &[vol(IDENT)], &specs, &IDENT, &mut out);
        assert_eq!(out.links, 0, "a link to a hidden end is not drawn");
        assert_eq!(out.unresolved, 0, "hidden is skipped, not unresolved");

        // The source end filtered gives the same answer.
        let rev = [spec((0, 5, 0), (0, 3, 0))];
        pack_links(&[Some(&a)], &[vol(IDENT)], &rev, &IDENT, &mut out);
        assert_eq!((out.links, out.unresolved), (0, 0));

        a.set_type_visible(KIND_ONTOLOGY, true);
        let _ = a.build_node_buffer(&ids, 1.0, 0.7, 1.9);
        pack_links(&[Some(&a)], &[vol(IDENT)], &specs, &IDENT, &mut out);
        assert_eq!(out.links, 1, "re-showing the class restores the link");
    }

    #[test]
    fn a_link_between_volumes_that_share_one_store_asks_each_volumes_own_pack_slot() {
        // Production: the knowledge and ontology volumes of one connection pack into different
        // slots of one store, and the active slot is whichever packed last. A bridge link joins
        // the two, so each end must be tested against its own volume's drawn set.
        let (mut a, _, _) = chain_store();
        a.select_pack_slot(1);
        let _ = a.build_node_buffer(&[1, 2, 3], 1.0, 0.7, 1.9);
        a.select_pack_slot(2);
        let _ = a.build_node_buffer(&[4, 5, 6], 1.0, 0.7, 1.9);
        assert_eq!(
            a.active_pack_slot(),
            2,
            "the volume that packs last stays active"
        );
        let mut out = LinkFrame::default();
        // Without the volumes' slots both ends are asked of the active slot 2, which never drew node 3.
        pack_links(
            &[Some(&a)],
            &[vol(IDENT)],
            &[spec((0, 3, 0), (0, 4, 0))],
            &IDENT,
            &mut out,
        );
        assert_eq!(out.links, 0, "a volume at the default slot 0 drew nothing");
        let vols = [vol_in_slot(1), vol_in_slot(2)];
        pack_links(
            &[Some(&a)],
            &vols,
            &[spec((0, 3, 0), (0, 4, 1))],
            &IDENT,
            &mut out,
        );
        assert_eq!(
            (out.links, out.unresolved),
            (1, 0),
            "node 3 is drawn in slot 1, node 4 in slot 2"
        );
        // The reverse pair, and a hidden class in one slot, still hide the link.
        pack_links(
            &[Some(&a)],
            &vols,
            &[spec((0, 4, 1), (0, 3, 0))],
            &IDENT,
            &mut out,
        );
        assert_eq!(out.links, 1);
        pack_links(
            &[Some(&a)],
            &vols,
            &[spec((0, 3, 1), (0, 4, 0))],
            &IDENT,
            &mut out,
        );
        assert_eq!(out.links, 0, "node 3 is not in slot 2's drawn set");
    }

    #[test]
    fn a_moved_nodes_link_end_matches_it_in_the_same_frame() {
        let (mut a, ids, pairs) = chain_store();
        let (mut b, _, _) = chain_store();
        draw_all(&mut b);
        let specs = [spec((0, 3, 0), (1, 5, 0))];
        let mut out = LinkFrame::default();
        for step in 0..4 {
            a.upsert(3, [30.0, 20.0 * (step + 1) as f32, 0.0], 0, 0.0, 0.0);
            a.hunt(0.3, None, [0.0; 3]);
            let drawn = a.position_of(3);
            draw_all(&mut a);
            pack_links(
                &[Some(&a), Some(&b)],
                &[vol(IDENT)],
                &specs,
                &IDENT,
                &mut out,
            );
            assert!(
                v_eq(out.segments[0].a, drawn),
                "step {step}: link end lags the node"
            );
            let nodes = a.build_node_buffer(&ids, 1.0, 0.7, 1.9);
            assert!(
                node_drawn_at(&[&nodes], out.segments[0].a),
                "step {step}: not where the gem is"
            );
            let edges = a.build_edge_buffer(&pairs, 0.1);
            assert!(edges.as_chunks::<16>().0.iter().any(|e| joins(
                e,
                out.segments[0].a,
                a.position_of(4)
            )));
        }
        // A held node follows the hand the same frame.
        a.hunt_grabs(0.3, &[(3, [5.0, 6.0, 7.0])]);
        pack_links(
            &[Some(&a), Some(&b)],
            &[vol(IDENT)],
            &specs,
            &IDENT,
            &mut out,
        );
        assert!(v_eq(out.segments[0].a, [5.0, 6.0, 7.0]));
    }

    #[test]
    fn position_of_is_the_drawn_position() {
        let (mut s, _, _) = chain_store();
        fold_3_into_1(&mut s);
        assert_eq!(s.position_of(3), s.position_of(1));
        assert_eq!(s.drawn_position_of(3), Some(s.position_of(1)));
        assert_eq!(s.drawn_position_of(99), None);
        assert_eq!(s.position_of(99), [0.0; 3]);
    }

    /// `_pack` of the GDScript layer, captured from Godot 4.6.1 before it was deleted:
    /// `(a, b, colour, radius, instance)`.
    #[allow(clippy::type_complexity)]
    #[rustfmt::skip]
    const GOLDEN: [([f32; 3], [f32; 3], [f32; 4], f32, [f32; 16]); 5] = [
        ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.35, 0.85, 1.0, 1.0], 0.004,
         [0.0, 1.0, 0.0, 0.5, 0.0, 0.0, 0.004, 0.0, 0.004, 0.0, 0.0, 0.0, 0.35, 0.85, 1.0, 1.0]),
        ([0.1, 0.2, 0.3], [0.1, 0.7, 0.3], [1.0, 0.72, 0.2, 1.0], 0.004,
         [0.0, 0.0, 0.004, 0.1, 0.0, 0.5, 0.0, 0.45, -0.004, 0.0, 0.0, 0.3, 1.0, 0.72, 0.2, 1.0]),
        ([0.1, 0.7, 0.3], [0.1, 0.2, 0.3], [1.0, 0.72, 0.2, 1.0], 0.01,
         [0.0, 0.0, 0.01, 0.1, 0.0, -0.5, 0.0, 0.45, 0.01, 0.0, 0.0, 0.3, 1.0, 0.72, 0.2, 1.0]),
        ([-0.3, 0.2, 0.5], [0.4, -0.1, 0.25], [0.9, 0.4, 1.0, 1.0], 0.004,
         [0.001345346, 0.70000005, 0.001409862, 0.049999997, 0.0, -0.3, 0.00370928, 0.05, 0.003766968, -0.25, -0.000503522, 0.375, 0.9, 0.4, 1.0, 1.0]),
        ([0.0, 0.0, 0.0], [0.0, 0.995, 0.0999], [1.0, 1.0, 1.0, 1.0], 0.004,
         [0.0, 0.0, 0.004, 0.0, 0.000399599, 0.995, 0.0, 0.4975, -0.00397999, 0.0999, 0.0, 0.04995, 1.0, 1.0, 1.0, 1.0]),
    ];

    #[test]
    fn link_instances_match_the_deleted_gdscript_pack() {
        for (i, (pa, pb, col, radius, want)) in GOLDEN.iter().enumerate() {
            let mut s = RenderStore::new();
            s.upsert(1, *pa, 0, 0.0, 0.0);
            s.upsert(2, *pb, 0, 0.0, 0.0);
            let mut spec1 = spec((0, 1, 0), (0, 2, 0));
            spec1.colour = *col;
            let mut out = LinkFrame::default();
            draw_all(&mut s);
            pack_links(&[Some(&s)], &[vol(IDENT)], &[spec1], &IDENT, &mut out);
            assert_eq!(out.buf.len(), LINK_STRIDE, "case {i}");
            // The golden radius is RADIUS_M except case 2 (a 0.01 test radius): rescale x and z.
            let k = radius / LINK_RADIUS_M;
            for (j, w) in want.iter().enumerate() {
                let col_idx = j % 4;
                let g = if j < 12 && col_idx != 1 && col_idx != 3 {
                    out.buf[j] * k
                } else {
                    out.buf[j]
                };
                assert!((g - w).abs() < 1e-5, "case {i} float {j}: {g} vs {w}");
            }
        }
    }

    #[test]
    fn hidden_unresolved_and_short_links_are_counted_as_before() {
        let (mut a, _, _) = chain_store();
        draw_all(&mut a);
        let hidden = LinkVolume {
            state: LINK_VOL_HIDDEN,
            ..vol(IDENT)
        };
        let unmapped = LinkVolume {
            state: LINK_VOL_UNMAPPED,
            ..vol(IDENT)
        };
        let mut out = LinkFrame::default();
        let specs = [
            spec((0, 1, 0), (0, 2, 1)),  // target volume hidden: skipped, not counted
            spec((0, 1, 0), (0, 2, 2)),  // target volume unmapped: unresolved
            spec((0, 1, 0), (1, 2, 0)),  // target connection unusable: unresolved
            spec((0, 1, 0), (0, 99, 0)), // node the store does not hold: unresolved
            spec((0, 1, 0), (0, 1, 0)),  // zero length: skipped
            spec((0, 1, 0), (0, 2, 0)),  // drawn
        ];
        pack_links(
            &[Some(&a), None],
            &[vol(IDENT), hidden, unmapped],
            &specs,
            &IDENT,
            &mut out,
        );
        assert_eq!((out.links, out.unresolved), (1, 3));
        assert_eq!(out.segments[0].spec, 5);
    }

    #[test]
    fn highlighted_links_are_lifted_thickened_and_ringed_once_per_end() {
        let (mut a, _, _) = chain_store();
        draw_all(&mut a);
        let mut s1 = spec((0, 1, 0), (0, 2, 0));
        let mut s2 = spec((0, 2, 0), (0, 3, 0));
        s1.lit = true;
        s2.lit = true;
        let mut out = LinkFrame::default();
        pack_links(
            &[Some(&a)],
            &[vol(IDENT)],
            &[s1, s2, spec((0, 4, 0), (0, 5, 0))],
            &IDENT,
            &mut out,
        );
        assert_eq!(
            (out.links, out.markers),
            (3, 3),
            "ends 1, 2, 3: node 2 is shared"
        );
        assert_eq!(out.buf.len(), 6 * LINK_STRIDE);
        let c = &out.buf[12..16];
        assert!(
            (c[0] - (0.35 + 0.65 * LINK_HIGHLIGHT_LIFT)).abs() < 1e-5,
            "lifted: {c:?}"
        );
        let plain = &out.buf[2 * LINK_STRIDE..2 * LINK_STRIDE + 16];
        assert!((plain[12] - 0.35).abs() < 1e-6);
        // Lit radius is 2.5x the plain one (x column magnitude).
        let mag = |i: &[f32]| (i[0] * i[0] + i[4] * i[4] + i[8] * i[8]).sqrt();
        assert!((mag(&out.buf[0..16]) / mag(plain) - LINK_HIGHLIGHT_RADIUS_SCALE).abs() < 1e-3);
    }

    #[test]
    fn highlighted_link_budget_includes_endpoint_instances() {
        let mut store = RenderStore::default();
        let mut specs = Vec::new();
        for i in 0..512u32 {
            store.upsert(i * 2 + 1, [i as f32, 0.0, 0.0], 0, 0.0, 0.0);
            store.upsert(i * 2 + 2, [i as f32, 1.0, 0.0], 0, 0.0, 0.0);
            let mut s = spec((0, i * 2 + 1, 0), (0, i * 2 + 2, 0));
            s.lit = true;
            specs.push(s);
        }
        draw_all(&mut store);
        let mut out = LinkFrame::default();
        pack_links(&[Some(&store)], &[vol(IDENT)], &specs, &IDENT, &mut out);
        assert_eq!((out.links, out.markers), (170, 340));
        assert!(out.buf.len() / LINK_STRIDE <= 512);
    }

    /// Cost of one `pack_links` at the 512-link cap, against the 2.6 ms the per-frame GDScript
    /// rebuild cost (`f15-report.md`, Godot 4.6.1 x86_64 headless, fake endpoints). Measured here
    /// at 0.07 ms median; the bound is 1 ms, so a loaded host does not flake it. Run with
    /// `cargo test --lib link_pack_cost -- --nocapture` to see the numbers; the dev profile is
    /// opt-level 2, the same codegen the headset loads.
    #[test]
    fn link_pack_cost_at_512_links() {
        let mut a = RenderStore::new();
        let mut b = RenderStore::new();
        for id in 1u32..=2000 {
            a.upsert(
                id,
                [id as f32 * 0.5, (id % 17) as f32, (id % 5) as f32],
                0,
                0.0,
                0.0,
            );
            b.upsert(id, [(id % 11) as f32, id as f32 * 0.25, 0.0], 0, 0.0, 0.0);
        }
        let specs: Vec<LinkSpec> = (0..512u32)
            .map(|i| spec((0, 1 + i, 0), (1, 1000 + i, 1)))
            .collect();
        let vols = [vol(IDENT), vol(IDENT)];
        let mut out = LinkFrame::default();
        draw_all(&mut a);
        draw_all(&mut b);
        let mut samples = Vec::new();
        for k in 0..600 {
            let t0 = std::time::Instant::now();
            pack_links(&[Some(&a), Some(&b)], &vols, &specs, &IDENT, &mut out);
            if k >= 100 {
                samples.push(t0.elapsed().as_secs_f64() * 1e3);
            }
        }
        samples.sort_by(|x, y| x.total_cmp(y));
        let (med, p95) = (samples[250], samples[475]);
        println!(
            "LINK-PACK links={} median_ms={med:.4} p95_ms={p95:.4}",
            out.links
        );
        assert_eq!(out.links, 512);
        assert!(
            med < 2.6,
            "512 links must cost well under the old 2.6 ms, got {med} ms"
        );
    }
}
