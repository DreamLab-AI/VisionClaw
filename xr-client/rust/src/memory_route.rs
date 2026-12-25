//! Memory-query trajectory ribbon for the headset (XR WP7).
//!
//! The desktop explorer runs the HNSW route search and relays the winning
//! path as a `memoryRoute` text frame (snapshot row indices, root → answer);
//! the headset never runs HNSW. This module parses that frame, gates it
//! against the loaded snapshot and the last applied frame, samples the route
//! through the cloud exactly as the desktop "space" view does (quadratic
//! Bézier edges bowed out of the cloud, `layout.ts::spaceLayout`), and writes
//! the geometry `TrajectoryLayer.tsx` draws:
//!
//! - one ArrayMesh surface holding five parallel-transported tubes (outer and
//!   inner glow sheath, root → white → tip gradient body, white core, comet
//!   tail). Each vertex stores its centreline point, its unit ring direction
//!   (NORMAL), its route parameter (UV.x) and its layer radius (UV2.x), so the
//!   shader reveals the trace, tapers the tail behind the comet and pulses
//!   the glow without a per-frame rebuild;
//! - per-frame bead / comet instance buffers (stride 16);
//! - per-frame ring instance buffers (answer, pulse, root, sidecar marks).
//!
//! Glow is additive geometry only — no post-process (XR-client Invariant 2).

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use serde::Deserialize;
use thiserror::Error;

#[cfg(not(test))]
use godot::prelude::*;

// ── desktop look (routeMath.ts / TrajectoryLayer.tsx) ──

/// `ROUTE_PALETTE` (root, mid, tip, mint, sidecar, miss); the drift test parses
/// `routeMath.ts`.
pub const ROUTE_ROOT: u32 = 0x6f9bff;
pub const ROUTE_MID: u32 = 0xffffff;
pub const ROUTE_TIP: u32 = 0xff7a3d;
pub const ROUTE_MINT: u32 = 0x7ef0cf;
pub const ROUTE_SIDECAR: u32 = 0xffd36e;
pub const ROUTE_MISS: u32 = 0xff5f6e;
/// Ghost mark of a hit outside the sample (ADR-2136 amendment): a dim, cool,
/// smaller hollow ring where the hit's own embedding lands, visibly not one
/// of the cloud's sampled points (which carry a gold ring on a sprite).
pub const ROUTE_GHOST: u32 = 0x9fb4d8;
pub const GHOST_ALPHA: f32 = 0.55;
pub const GHOST_R: f32 = MARK_R * 0.9;
/// Where the white core sits on the gradient.
pub const GRADIENT_MID: f32 = 0.42;
/// Path trace duration (s). XR has no search tree, so the trace starts at once.
pub const PATH_DUR: f32 = 2.8;
/// Converged comet loop period (s) and answer-pulse period without a beat (s).
pub const COMET_LOOP_S: f32 = 2.8;
pub const PULSE_PERIOD_S: f32 = 0.9;
/// Fraction of the route the comet tail covers.
pub const TAIL_FRACTION: f32 = 0.18;

// sizes in cloud-local units (TrajectoryLayer.tsx)
pub const TUBE_R: f32 = 0.45;
pub const BEAD_R: f32 = 0.55;
pub const COMET_R: f32 = 0.5;
pub const RING_R: f32 = 2.0;
pub const MARK_R: f32 = 1.7;

/// Headset-only factor on the settled route's line widths: the four line
/// layers of the tube, the beads once they have popped in, and the guide dots
/// are drawn at this fraction of the desktop sizes above (operator decision
/// 2026-10-08, "make the bloomed connecting lines about 1/10 the
/// thickness/brightness in the headset"). The animated walk has its own
/// factor ([`XR_WALK_THICKNESS_SCALE`]). Rings and hit marks are not lines and
/// keep the desktop size. The desktop keeps its values; the drift test pins
/// the desktop constants and these factors are the named divergence
/// (docs/XR-client.md).
pub const XR_ROUTE_THICKNESS_SCALE: f32 = 0.1;
/// Headset-only factor on the same layers' emissive brightness (vertex and
/// instance colour; opacity is untouched), as [`XR_ROUTE_THICKNESS_SCALE`].
pub const XR_ROUTE_GLOW_SCALE: f32 = 0.1;
/// Headset factor on the animated walk's sizes: the comet head, its glow and
/// tail, the segment drawing in behind the trace head, and a bead popping in
/// (operator, 2026-10-08: at the line factor the walk vanished in the VIVE).
/// At the live scale (6.66 cloud-local units per metre, cloud ~15 m away)
/// the desktop-sized comet head subtends ~0.57°; [`COMET_MIN_DEG`] is the
/// floor.
pub const XR_WALK_THICKNESS_SCALE: f32 = 1.0;
/// Headset factor on the walk's emissive brightness: about half the desktop.
pub const XR_WALK_GLOW_SCALE: f32 = 0.5;
/// How far behind the trace head (fraction of the route) the drawing-in
/// segment stays at the walk scale; it eases to the line scale over this.
pub const WALK_WINDOW: f32 = TAIL_FRACTION;
/// Seconds the drawing-in segment takes to settle to the line scale once the
/// trace has converged.
pub const WALK_SETTLE_S: f32 = 0.8;
/// The comet head's minimum angular diameter (degrees) for a viewer
/// [`COMET_VIEW_M`] away; the head grows to it when the cloud is scaled down.
pub const COMET_MIN_DEG: f32 = 0.5;
/// The viewing distance [`COMET_MIN_DEG`] is held at (head to cloud, metres).
pub const COMET_VIEW_M: f32 = 15.0;

/// The comet head's minimum radius in metres: [`COMET_MIN_DEG`] at
/// [`COMET_VIEW_M`].
pub fn comet_min_radius_m() -> f32 {
    COMET_VIEW_M * (COMET_MIN_DEG.to_radians() * 0.5).tan()
}

/// How much wider the drawing-in segment is than a settled line (the route
/// shader's `walk_width`).
pub fn walk_width_ratio() -> f32 {
    XR_WALK_THICKNESS_SCALE / XR_ROUTE_THICKNESS_SCALE
}

/// How much brighter the drawing-in segment is than a settled line (the
/// route shader's `walk_glow`).
pub fn walk_glow_ratio() -> f32 {
    XR_WALK_GLOW_SCALE / XR_ROUTE_GLOW_SCALE
}

/// Weight of the walk scale at route parameter `u` (0 = line scale, 1 = walk
/// scale): 1 at the trace head, easing (smoothstep) to 0 [`WALK_WINDOW`]
/// behind it, 0 ahead of it, times the draw-in envelope `walk`
/// ([`RouteFrameState::walk`]). `memory_route.gdshader` mirrors this.
pub fn walk_envelope(u: f32, head_u: f32, walk: f32) -> f32 {
    let behind = head_u - u;
    if walk <= 0.0 || behind < 0.0 || behind >= WALK_WINDOW {
        return 0.0;
    }
    let f = 1.0 - behind / WALK_WINDOW;
    walk.min(1.0) * f * f * (3.0 - 2.0 * f)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Ring vertices per tube cross-section (desktop 8; 6 keeps the headset share
/// of the triangle budget small).
pub const RADIAL: usize = 6;
/// Desktop samples per hop.
pub const ROUTE_SAMPLES: usize = 16;
/// Most centreline samples a route may use at full detail; long routes get
/// fewer per hop (a 12-hop route keeps 10). `frame_budget` may lower it per
/// frame (`ActiveRoute::set_ring_cap`), down to one sample per hop.
pub const ROUTE_RING_CAP: usize = 121;
/// Beads, halos and the comet head/glow are camera-facing discs, the cloud's
/// one-triangle sprite: unshaded and additive, a sphere would draw as the same
/// flat disc, and a coarse sphere shows its facets.
pub const BEAD_TRIANGLES: usize = crate::memory_cloud::TRIANGLES_PER_SPRITE;
/// Longest path accepted from the wire.
pub const MAX_PATH: usize = 64;
/// Longest echoed query text.
pub const MAX_QUERY_CHARS: usize = 120;
/// Sidecar marks accepted (the sidecar returns at most 50).
pub const MAX_SIDECAR: usize = 64;
pub const STRIDE: usize = 16;

/// Render priority of the route materials (tube, beads, rings). The route
/// draws without depth testing, like the desktop overlay (`depthTest = false`,
/// `renderOrder` 10–15), so the opaque glass nodes cannot hide it; the
/// priority puts it after every other transparent scene layer (edges 0, halos
/// and beams 1). The HUD panel and the hover label sit above it
/// ([`OVERLAY_RENDER_PRIORITY`]) so the route never paints over the controls.
/// Depth test and draw order are pipeline state of the single multiview draw,
/// so both eyes always agree.
pub const ROUTE_RENDER_PRIORITY: i32 = 10;
/// Render priority of the selection marks. It sits between the route and the
/// overlay: a depth-ignoring route painted over what the user has chosen is a
/// conflicting depth cue in the headset. The route writes no depth, so a mark in
/// the transparent pass wins on order alone and keeps its own depth test. Hands
/// and aim rays go over the panels as well (`xr_theme.gd` `HAND_PRIORITY`).
pub const HELD_RENDER_PRIORITY: i32 = 15;
// Selection marks strictly between the route and the overlay, checked at compile time.
const _: () = assert!(
    ROUTE_RENDER_PRIORITY < HELD_RENDER_PRIORITY && HELD_RENDER_PRIORITY < OVERLAY_RENDER_PRIORITY
);
/// Render priority of the HUD panel, the radial menu and the memory hover label.
pub const OVERLAY_RENDER_PRIORITY: i32 = 20;

// ── route framing cue (the headset never moves the head, ADR-2107) ──

/// Guide dots from the controller to the answer while a new route lands.
/// They ride the bead MultiMesh (no extra draw call) and are always present
/// in the instance count (hidden at zero size), so the triangle cost is fixed.
pub const CUE_DOTS: usize = 12;
/// How long the cue shows after a new route arrives (s): the 2.8 s trace plus
/// time to find the answer.
pub const CUE_SECONDS: f32 = 4.5;
pub const CUE_FADE_IN_S: f32 = 0.25;
pub const CUE_FADE_OUT_S: f32 = 1.0;
/// World radius of the nearest guide dot (m). Dots grow towards the answer
/// to 3× this or half the answer ring, whichever is larger, so the far end
/// stays legible and scales with the memory body (ADR-2135, ×10 cloud).
pub const CUE_DOT_M: f32 = 0.006;
/// Far-end dot size as a fraction of the answer ring's radius.
pub const CUE_FAR_DOT_OF_RING: f32 = 0.5;
/// Gap left in front of the controller (m) before the first dot.
pub const CUE_START_M: f32 = 0.12;
/// Speed of the brightness wave that runs along the dots towards the answer
/// (cycles per second). Off under reduced motion.
pub const CUE_MARCH_HZ: f32 = 0.8;
/// Answer-ring highlight while the cue shows: brightness ×(1 + gain · h) and,
/// unless reduced motion is on, size ×(1 + grow · h).
pub const ANSWER_HIGHLIGHT_GAIN: f32 = 1.2;
pub const ANSWER_HIGHLIGHT_GROW: f32 = 0.45;

/// Wire field names of a `memoryRoute` frame, as the desktop relay
/// (`xrRelay.ts` `MemoryRouteFrame`) sends them and the server relay
/// (`session_relay.rs`) re-serialises them, plus the relay's `serverTime`.
/// The sidecar's search method, timings and hit objects live in the HTTP
/// query response (`MemoryCloudQueryResponse.sidecar`), never in this frame.
pub const WIRE_FIELDS: [&str; 9] = [
    "type",
    "snapshotId",
    "seq",
    "sentAt",
    "path",
    "sidecar",
    "query",
    "sidecarTotal",
    "sidecarAgree",
];

/// Tube layers in the single route surface, and their radius multiples of
/// `TUBE_R` (tail uses `COMET_R · 0.9`). Colour alpha is the layer's additive
/// weight (`sheathOuterMat 0.05`, `sheathInnerMat 0.11`, body/core opaque).
pub const LAYER_SHEATH_OUTER: usize = 0;
pub const LAYER_SHEATH_INNER: usize = 1;
pub const LAYER_BODY: usize = 2;
pub const LAYER_CORE: usize = 3;
pub const LAYER_TAIL: usize = 4;
pub const LAYERS: usize = 5;

pub type Vec3 = [f32; 3];

pub fn hex_rgb(hex: u32) -> Vec3 {
    [
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
    ]
}

fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalise(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0; 3]
    }
}
pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

pub mod ease {
    /// quadratic ease-in-out
    pub fn io(t: f32) -> f32 {
        if t < 0.5 {
            2.0 * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
        }
    }
    /// ease-out-back (bead pop)
    pub fn back(t: f32) -> f32 {
        let c = 1.70158f32;
        1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
    }
}

/// Route colour at u ∈ [0, 1]: root blue → white at 0.42 → orange tip.
pub fn route_gradient(u: f32) -> Vec3 {
    let t = clamp01(u);
    if t <= GRADIENT_MID {
        lerp3(hex_rgb(ROUTE_ROOT), hex_rgb(ROUTE_MID), t / GRADIENT_MID)
    } else {
        lerp3(
            hex_rgb(ROUTE_MID),
            hex_rgb(ROUTE_TIP),
            (t - GRADIENT_MID) / (1.0 - GRADIENT_MID),
        )
    }
}

/// Bead pop-in at knot sample `knot` as the head passes (`beadScale`).
pub fn bead_scale(head: f32, knot: f32) -> f32 {
    let a = clamp01((head - knot) / 10.0 + 1.0);
    if a <= 0.0 {
        0.0
    } else {
        ease::back(a).max(0.0)
    }
}

// ── wire ──

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRoute {
    #[serde(rename = "type")]
    kind: String,
    snapshot_id: String,
    #[serde(default)]
    seq: Option<f64>,
    path: Vec<serde_json::Value>,
    #[serde(default)]
    sidecar: Vec<serde_json::Value>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    sent_at: Option<f64>,
    #[serde(default)]
    sidecar_total: Option<serde_json::Value>,
    #[serde(default)]
    sidecar_agree: Option<serde_json::Value>,
}

/// A parsed `memoryRoute` frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteFrame {
    pub snapshot_id: String,
    pub seq: u64,
    pub sent_at: f64,
    /// Snapshot rows root → answer. Empty = clear the route.
    pub path: Vec<u32>,
    /// Sampled sidecar top-k rows (gold marks).
    pub sidecar: Vec<u32>,
    pub query: String,
    /// Sidecar agreement counts relayed by the desktop, when present and
    /// consistent (decoration: a bad value drops the stats, never the frame).
    pub stats: Option<SidecarStats>,
    /// Where the path came from; decides the HUD caption.
    pub source: RouteSource,
    /// Cloud-local start point ahead of `path[0]`: the query's own position
    /// in the snapshot's PCA frame (`QueryEcho::position`, ADR-2136). Only a
    /// headset query sets it; a desktop relay always starts on a row.
    pub origin: Option<Vec3>,
    /// Cloud-local points of every placed sidecar hit in rank order
    /// (`MemoryCloudHit::position`, ADR-2136 amendment). When set, the route
    /// runs origin → these points, whether or not a hit was sampled; `path`
    /// then only lists the sampled rows (kept lit in the cloud).
    pub hit_points: Vec<Vec3>,
    /// Per `hit_points` entry: whether that hit is in the sample (unsampled
    /// hits get a ghost mark, having no sprite of their own).
    pub hit_sampled: Vec<bool>,
}

impl RouteFrame {
    /// Points the route passes through: the origin (when set), then every hit
    /// point when there are any, else every row.
    pub fn anchors(&self) -> usize {
        let body = if self.hit_points.is_empty() {
            self.path.len()
        } else {
            self.hit_points.len()
        };
        body + usize::from(self.origin.is_some())
    }

    /// Hit points outside the sample (ghost marks).
    pub fn ghost_points(&self) -> Vec<Vec3> {
        self.hit_points
            .iter()
            .zip(&self.hit_sampled)
            .filter(|(_, &s)| !s)
            .map(|(p, _)| *p)
            .collect()
    }
}

/// Where a route's path came from. The HUD caption names it, so a rank-order
/// line through the sidecar's hits is never passed off as a search traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RouteSource {
    /// The desktop's local HNSW traversal, relayed as a `memoryRoute` frame.
    #[default]
    Relay,
    /// Built in the headset from `POST /api/memory-cloud/query`: the response
    /// carries no traversal, so the path runs from the query point through the
    /// sampled sidecar hits in rank order (`memory_query::sidecar_route`).
    SidecarTopK,
}

/// The desktop's honest sidecar accounting (`memoryCloudStore.ts`
/// `sidecarAgreement`): of `total` sidecar hits, `in_sample` have a point in
/// the sampled cloud (the relayed `sidecar` rows), and `agree` of those are in
/// the desktop's local top-k. Unsampled hits never enter the agreement
/// denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidecarStats {
    pub total: u32,
    pub in_sample: u32,
    pub agree: u32,
}

impl SidecarStats {
    /// Validate the relayed counts against the sampled rows actually received.
    pub fn from_wire(
        total: Option<u32>,
        agree: Option<u32>,
        in_sample: usize,
    ) -> Option<SidecarStats> {
        let (total, agree) = (total?, agree?);
        let in_sample = u32::try_from(in_sample).ok()?;
        (in_sample <= total && agree <= in_sample).then_some(SidecarStats {
            total,
            in_sample,
            agree,
        })
    }

    /// `describeAgreement(...).coverage`.
    pub fn coverage_text(&self) -> String {
        format!(
            "{} of {} sidecar {} in the sample",
            self.in_sample,
            self.total,
            if self.total == 1 {
                "hit is"
            } else {
                "hits are"
            }
        )
    }

    /// `describeAgreement(...).agreement`.
    pub fn agreement_text(&self) -> String {
        if self.in_sample == 0 {
            "no sampled hit to compare with the local top-k".into()
        } else {
            format!(
                "{} of {} sampled agree with the local top-k",
                self.agree, self.in_sample
            )
        }
    }
}

/// The HUD Memory row's route line: the desktop's two agreement sentences on
/// one line, or, from a relay that does not carry the counts, only what the
/// headset knows (no denominator it cannot vouch for). Empty without a route.
pub fn agreement_line(f: Option<&RouteFrame>) -> String {
    let Some(f) = f.filter(|f| f.anchors() >= 2) else {
        return String::new();
    };
    if f.source == RouteSource::SidecarTopK {
        // no local top-k to agree with: the route IS the sidecar's ranking
        if !f.hit_points.is_empty() {
            let n = f.hit_sampled.iter().filter(|&&s| s).count();
            return format!(
                "Route: query point → sidecar top-k ({} drawn, {n} in sample)",
                f.hit_points.len()
            );
        }
        let what = if f.origin.is_some() {
            "query point → sidecar top-k"
        } else {
            "sidecar top-k in rank order"
        };
        return match f.stats {
            Some(s) => format!("Route: {what} · {}", s.coverage_text()),
            None => format!("Route: {what}"),
        };
    }
    match f.stats {
        Some(s) => format!("Route: {} · {}", s.coverage_text(), s.agreement_text()),
        None => format!(
            "Route: {} sampled sidecar {} marked (agreement not relayed)",
            f.sidecar.len(),
            if f.sidecar.len() == 1 { "hit" } else { "hits" }
        ),
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum RouteError {
    #[error("memoryRoute is not valid JSON: {0}")]
    Json(String),
    #[error("not a memoryRoute frame")]
    WrongType,
    #[error("memoryRoute snapshotId is empty")]
    EmptySnapshot,
    #[error("memoryRoute path entry {0} is not a row index")]
    BadIndex(usize),
    #[error("memoryRoute path has {0} entries (max {MAX_PATH})")]
    TooLong(usize),
}

fn as_row(v: &serde_json::Value) -> Option<u32> {
    let f = v.as_f64()?;
    if f >= 0.0 && f.fract() == 0.0 && f <= u32::MAX as f64 {
        Some(f as u32)
    } else {
        None
    }
}

pub fn parse_route(json: &str) -> Result<RouteFrame, RouteError> {
    let w: WireRoute = serde_json::from_str(json).map_err(|e| RouteError::Json(e.to_string()))?;
    if w.kind != "memoryRoute" {
        return Err(RouteError::WrongType);
    }
    if w.snapshot_id.trim().is_empty() {
        return Err(RouteError::EmptySnapshot);
    }
    if w.path.len() > MAX_PATH {
        return Err(RouteError::TooLong(w.path.len()));
    }
    let mut path = Vec::with_capacity(w.path.len());
    for (i, v) in w.path.iter().enumerate() {
        path.push(as_row(v).ok_or(RouteError::BadIndex(i))?);
    }
    // sidecar marks are decoration: drop bad entries rather than the frame
    let sidecar: Vec<u32> = w
        .sidecar
        .iter()
        .filter_map(as_row)
        .take(MAX_SIDECAR)
        .collect();
    let query: String = w
        .query
        .unwrap_or_default()
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect();
    let count = |v: &Option<serde_json::Value>| v.as_ref().and_then(as_row);
    let stats = SidecarStats::from_wire(
        count(&w.sidecar_total),
        count(&w.sidecar_agree),
        sidecar.len(),
    );
    Ok(RouteFrame {
        snapshot_id: w.snapshot_id,
        seq: w
            .seq
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map_or(0, |s| s as u64),
        sent_at: w.sent_at.filter(|s| s.is_finite()).unwrap_or(0.0),
        path,
        sidecar,
        query,
        stats,
        source: RouteSource::Relay,
        origin: None,
        hit_points: Vec::new(),
        hit_sampled: Vec::new(),
    })
}

/// What to do with an incoming frame.
#[derive(Debug, Clone, PartialEq)]
pub enum RouteDecision {
    /// Draw this route (path ≥ 2 rows, all in range).
    Apply(RouteFrame),
    /// Remove the current route.
    Clear,
    /// Older than (or equal to) the last applied frame.
    Stale,
    /// The route names another snapshot: reload the cloud once, then retry.
    Reload,
    /// Mismatched again after the reload, or out-of-range rows — drop it.
    Drop,
}

/// Orders frames and reconciles them with the loaded snapshot.
///
/// Ordering is `(sentAt, seq)`, so a desktop page reload (seq restarting at
/// 0, later sentAt) is accepted while a re-delivered older frame is not.
#[derive(Debug, Default)]
pub struct RouteGate {
    last: Option<(f64, u64)>,
    /// frame waiting for a snapshot reload, and the snapshot it named
    pending: Option<RouteFrame>,
    /// Snapshot a reload was already requested for. A second mismatch for
    /// the same id while this is set drops the frame instead of reloading
    /// again; it is cleared on Apply and on Clear.
    reloaded_for: Option<String>,
}

impl RouteGate {
    fn newer(&self, f: &RouteFrame) -> bool {
        match self.last {
            None => true,
            Some((t, s)) => f.sent_at > t || (f.sent_at == t && f.seq > s),
        }
    }

    pub fn offer(
        &mut self,
        f: RouteFrame,
        loaded: Option<&str>,
        row_count: usize,
    ) -> RouteDecision {
        if !self.newer(&f) {
            return RouteDecision::Stale;
        }
        if f.path.is_empty() && f.hit_points.is_empty() {
            self.last = Some((f.sent_at, f.seq));
            self.pending = None;
            // A clear ends the episode the guard was protecting; the next
            // mismatch for any snapshot may reload again (estate ER-26).
            self.reloaded_for = None;
            return RouteDecision::Clear;
        }
        if loaded != Some(f.snapshot_id.as_str()) {
            if self.reloaded_for.as_deref() == Some(f.snapshot_id.as_str()) {
                return RouteDecision::Drop;
            }
            self.reloaded_for = Some(f.snapshot_id.clone());
            self.pending = Some(f);
            return RouteDecision::Reload;
        }
        let finite = |p: &Vec3| p.iter().all(|c| c.is_finite());
        let origin_ok = f.origin.is_none_or(|o| finite(&o)) && f.hit_points.iter().all(finite);
        if f.anchors() < 2 || !origin_ok || f.path.iter().any(|&r| r as usize >= row_count) {
            return RouteDecision::Drop;
        }
        self.last = Some((f.sent_at, f.seq));
        self.pending = None;
        // The loaded snapshot matched, so any earlier reload has done its
        // job; a later mismatch is a new episode, not a reload loop.
        self.reloaded_for = None;
        RouteDecision::Apply(f)
    }

    /// After a reload attempt: re-offer the pending frame against the
    /// (possibly new) snapshot. A second mismatch drops it.
    pub fn after_reload(
        &mut self,
        loaded: Option<&str>,
        row_count: usize,
    ) -> Option<RouteDecision> {
        let f = self.pending.take()?;
        Some(self.offer(f, loaded, row_count))
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
}

// ── sampling (space view) ──

fn quad_point(a: Vec3, c: Vec3, b: Vec3, t: f32) -> Vec3 {
    let u = 1.0 - t;
    [
        u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0],
        u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1],
        u * u * a[2] + 2.0 * u * t * c[2] + t * t * b[2],
    ]
}

/// Bézier control for edge a → b in the space view: the midpoint drawn a
/// quarter of the way back toward the parent and lifted by 0.12 · length.
pub fn space_control(a: Vec3, b: Vec3) -> Vec3 {
    let len = dot(sub(b, a), sub(b, a)).sqrt();
    [
        (a[0] + b[0]) / 2.0 + ((a[0] - b[0]) / 2.0) * 0.25,
        (a[1] + b[1]) / 2.0 + ((a[1] - b[1]) / 2.0) * 0.25 + 0.12 * len,
        (a[2] + b[2]) / 2.0 + ((a[2] - b[2]) / 2.0) * 0.25,
    ]
}

/// Samples per hop for a path of `rows` entries: the desktop's 16, reduced so
/// the whole route stays within `ROUTE_RING_CAP` centreline samples.
pub fn samples_per_hop(rows: usize) -> usize {
    samples_per_hop_within(rows, ROUTE_RING_CAP)
}

/// Samples per hop when the route may use at most `ring_cap` centreline
/// samples: the desktop's 16 at most, one at least (a cap below `rows` still
/// gives one per hop).
pub fn samples_per_hop_within(rows: usize, ring_cap: usize) -> usize {
    let hops = rows.saturating_sub(1).max(1);
    ROUTE_SAMPLES.min(ring_cap.saturating_sub(1) / hops).max(1)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RouteSamples {
    pub pts: Vec<Vec3>,
    /// sample index of each path node (first is 0)
    pub knots: Vec<usize>,
    /// sample index of the answer (the answer ring, its pulse and the default
    /// cue target): the last sample for a relayed search path, the top hit
    /// (the first knot after the query point) for a headset query.
    pub answer: usize,
}

impl RouteSamples {
    /// The answer's point (origin when empty).
    pub fn answer_point(&self) -> Vec3 {
        self.pts
            .get(self.answer)
            .or(self.pts.last())
            .copied()
            .unwrap_or([0.0; 3])
    }
}

/// Dense polyline through the path rows (`sampleRoute`), `n` samples per hop,
/// shared endpoints once. Out-of-range rows sit on their parent, as
/// `spaceLayout` does.
pub fn sample_route(path: &[u32], positions: &[f32], n: usize) -> RouteSamples {
    sample_route_from(None, path, positions, n)
}

/// [`sample_route`] starting at `origin` when it is set (a headset query's
/// point in the cloud). With an origin the answer is the first row, the
/// sidecar's top hit; without one it is the last row.
pub fn sample_route_from(
    origin: Option<Vec3>,
    path: &[u32],
    positions: &[f32],
    n: usize,
) -> RouteSamples {
    let mut at: Vec<Vec3> = Vec::with_capacity(path.len() + 1);
    if let Some(o) = origin {
        at.push(o);
    }
    for &r in path {
        let o = r as usize * 3;
        let ok = o + 2 < positions.len() && positions[o..o + 3].iter().all(|v| v.is_finite());
        at.push(if ok {
            [positions[o], positions[o + 1], positions[o + 2]]
        } else if let Some(&prev) = at.last() {
            prev
        } else {
            [0.0; 3]
        });
    }
    sample_anchors(&at, n, origin.is_some())
}

/// The route a frame draws: origin → hit points when the frame carries them
/// (ADR-2136 amendment), else origin → path rows.
pub fn sample_frame(f: &RouteFrame, positions: &[f32], n: usize) -> RouteSamples {
    if f.hit_points.is_empty() {
        return sample_route_from(f.origin, &f.path, positions, n);
    }
    let mut at: Vec<Vec3> = Vec::with_capacity(f.hit_points.len() + 1);
    at.extend(f.origin);
    at.extend_from_slice(&f.hit_points);
    sample_anchors(&at, n, f.origin.is_some())
}

/// Dense polyline through anchor points, `n` samples per hop. With
/// `answer_first` the answer is the second anchor (the top hit after the
/// query point), else the last.
pub fn sample_anchors(at: &[Vec3], n: usize, answer_first: bool) -> RouteSamples {
    let anchors = at.len();
    if anchors < 2 || n == 0 {
        return RouteSamples::default();
    }
    let mut pts = Vec::with_capacity((anchors - 1) * n + 1);
    let mut knots = vec![0];
    for i in 0..anchors - 1 {
        let (a, b) = (at[i], at[i + 1]);
        let c = space_control(a, b);
        for k in (if i == 0 { 0 } else { 1 })..=n {
            pts.push(quad_point(a, c, b, k as f32 / n as f32));
        }
        knots.push(pts.len() - 1);
    }
    let answer = if answer_first {
        knots[1]
    } else {
        pts.len() - 1
    };
    RouteSamples { pts, knots, answer }
}

/// Point at a fractional sample index, clamped.
pub fn point_at(pts: &[Vec3], idx: f32) -> Vec3 {
    let last = pts.len().saturating_sub(1);
    if pts.is_empty() {
        return [0.0; 3];
    }
    if idx <= 0.0 {
        return pts[0];
    }
    if idx >= last as f32 {
        return pts[last];
    }
    let i = idx.floor() as usize;
    lerp3(pts[i], pts[i + 1], idx - i as f32)
}

// ── tube mesh ──

/// Arrays for one ArrayMesh surface (Godot `Mesh.ARRAY_*`).
#[derive(Debug, Default, Clone)]
pub struct TubeMesh {
    /// centreline point per vertex (the shader pushes it out along `normal`)
    pub vertex: Vec<Vec3>,
    /// unit ring direction
    pub normal: Vec<Vec3>,
    pub colour: Vec<[f32; 4]>,
    /// (u along the route, layer id)
    pub uv: Vec<[f32; 2]>,
    /// (radius, 0)
    pub uv2: Vec<[f32; 2]>,
    pub index: Vec<i32>,
}

impl TubeMesh {
    pub fn triangles(&self) -> usize {
        self.index.len() / 3
    }
}

/// Parallel-transported ring frames along `pts` (`writeTube`): returns the
/// (normal, binormal) at each sample. Frames never twist.
pub fn transport_frames(pts: &[Vec3]) -> Vec<(Vec3, Vec3)> {
    let n = pts.len();
    if n == 0 {
        return Vec::new();
    }
    let tangent_at = |i: usize| normalise(sub(pts[(i + 1).min(n - 1)], pts[i.saturating_sub(1)]));
    let mut t = tangent_at(0);
    if dot(t, t) == 0.0 {
        t = [1.0, 0.0, 0.0];
    }
    let seed: Vec3 = if t[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let mut nrm = normalise(cross(cross(t, seed), t));
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i > 0 {
            let t2 = tangent_at(i);
            if dot(t2, t2) > 0.0 {
                let proj = dot(nrm, t2);
                let nn = normalise([
                    nrm[0] - proj * t2[0],
                    nrm[1] - proj * t2[1],
                    nrm[2] - proj * t2[2],
                ]);
                if dot(nn, nn) > 0.0 {
                    nrm = nn;
                }
                t = t2;
            }
        }
        out.push((nrm, normalise(cross(t, nrm))));
    }
    out
}

/// The headset's five-layer route surface: [`build_route_mesh_desktop_look`]
/// with the four line layers at [`XR_ROUTE_THICKNESS_SCALE`] /
/// [`XR_ROUTE_GLOW_SCALE`] and the comet tail at [`XR_WALK_THICKNESS_SCALE`] /
/// [`XR_WALK_GLOW_SCALE`] (opacity kept). The shader widens and brightens the
/// line layers towards the walk factors behind the trace head
/// ([`walk_envelope`]).
pub fn build_route_mesh(pts: &[Vec3], glow: f32) -> TubeMesh {
    let mut m = build_route_mesh_desktop_look(pts, glow);
    for ((r, c), uv) in m.uv2.iter_mut().zip(&mut m.colour).zip(&m.uv) {
        let (t, g) = if uv[1] as usize == LAYER_TAIL {
            (XR_WALK_THICKNESS_SCALE, XR_WALK_GLOW_SCALE)
        } else {
            (XR_ROUTE_THICKNESS_SCALE, XR_ROUTE_GLOW_SCALE)
        };
        r[0] *= t;
        for k in c.iter_mut().take(3) {
            *k *= g;
        }
    }
    m
}

/// The five-layer route surface at the desktop's sizes and brightness
/// (`TrajectoryLayer.tsx`). Colours are at glow 1 (the desktop default
/// `routeGlow` is 1.2; the shader multiplies by the live glow).
pub fn build_route_mesh_desktop_look(pts: &[Vec3], glow: f32) -> TubeMesh {
    let mut m = TubeMesh::default();
    let n = pts.len();
    if n < 2 {
        return m;
    }
    let frames = transport_frames(pts);
    let tip = hex_rgb(ROUTE_TIP);
    let sheath_k = glow.min(1.5);
    let body_k = 0.85 + 0.55 * glow;
    let core_k = 0.9 + 0.5 * glow;
    let tail_rgb = [1.0, 244.0 / 255.0, 230.0 / 255.0];
    for layer in 0..LAYERS {
        let base = m.vertex.len() as i32;
        let radius = match layer {
            LAYER_SHEATH_OUTER => TUBE_R * 7.0,
            LAYER_SHEATH_INNER => TUBE_R * 3.6,
            LAYER_BODY => TUBE_R,
            LAYER_CORE => TUBE_R * 0.38,
            _ => COMET_R * 0.9,
        };
        for (i, p) in pts.iter().enumerate() {
            let u = i as f32 / (n - 1) as f32;
            let c: [f32; 4] = match layer {
                LAYER_SHEATH_OUTER => [
                    tip[0] * sheath_k,
                    tip[1] * sheath_k,
                    tip[2] * sheath_k,
                    0.05,
                ],
                LAYER_SHEATH_INNER => [
                    tip[0] * sheath_k,
                    tip[1] * sheath_k,
                    tip[2] * sheath_k,
                    0.11,
                ],
                LAYER_BODY => {
                    let g = route_gradient(u);
                    [g[0] * body_k, g[1] * body_k, g[2] * body_k, 1.0]
                }
                LAYER_CORE => [core_k, core_k, core_k, 1.0],
                _ => {
                    let k = 0.8 + 0.4 * glow;
                    [tail_rgb[0] * k, tail_rgb[1] * k, tail_rgb[2] * k, 0.9]
                }
            };
            let (nrm, bin) = frames[i];
            for k in 0..RADIAL {
                let a = k as f32 / RADIAL as f32 * std::f32::consts::TAU;
                let (s, co) = a.sin_cos();
                m.vertex.push(*p);
                m.normal.push([
                    nrm[0] * co + bin[0] * s,
                    nrm[1] * co + bin[1] * s,
                    nrm[2] * co + bin[2] * s,
                ]);
                m.colour.push(c);
                m.uv.push([u, layer as f32]);
                m.uv2.push([radius, 0.0]);
            }
        }
        for i in 0..n - 1 {
            for k in 0..RADIAL {
                let a = base + (i * RADIAL + k) as i32;
                let b = base + (i * RADIAL + (k + 1) % RADIAL) as i32;
                let c = base + ((i + 1) * RADIAL + k) as i32;
                let d = base + ((i + 1) * RADIAL + (k + 1) % RADIAL) as i32;
                m.index.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
    }
    m
}

/// Triangles the route surface spends for `pts` samples.
pub fn route_triangles(samples: usize) -> usize {
    LAYERS * samples.saturating_sub(1) * RADIAL * 2
}

/// Discs in the bead MultiMesh for a route with `knots` path nodes: bead +
/// halo per knot, comet head + glow, then the [`CUE_DOTS`] guide dots
/// (`bead_buffer`; hidden dots keep their slot).
pub fn bead_instances(knots: usize) -> usize {
    2 * knots + 2 + CUE_DOTS
}

/// What a ring's alpha has above its weight, by which `memory_bead.gdshader` tells it from a bead.
pub const RING_ALPHA: f32 = 2.0;

/// Marks the instances of a [`ring_buffer`] as rings, to be drawn with the beads.
pub fn mark_as_rings(buf: &mut [f32]) {
    for ring in buf.chunks_exact_mut(STRIDE) {
        ring[STRIDE - 1] += RING_ALPHA;
    }
}

/// Rings, drawn on the beads' sprite in the same MultiMesh: root, answer and pulse rings plus a
/// gold mark per sidecar row (`ring_buffer`).
pub fn ring_instances(sidecar: usize) -> usize {
    3 + sidecar
}

/// Everything a shown route spends: tube surface, bead discs, rings.
pub fn route_total_triangles(r: &ActiveRoute) -> usize {
    if r.samples.pts.len() < 2 {
        return 0;
    }
    route_triangles(r.samples.pts.len())
        + bead_instances(r.samples.knots.len()) * BEAD_TRIANGLES
        + ring_instances(r.sidecar_pts.len() + r.ghost_pts.len()) * BEAD_TRIANGLES
}

/// Triangles of a route with `rows` path nodes and `sidecar` marks at full
/// detail.
pub fn route_triangles_for(rows: usize, sidecar: usize) -> usize {
    route_triangles_at(rows, sidecar, ROUTE_RING_CAP)
}

/// Triangles of that route under a centreline sample cap (`0` = one sample
/// per hop, the minimum).
pub fn route_triangles_at(rows: usize, sidecar: usize, ring_cap: usize) -> usize {
    if rows < 2 {
        return 0;
    }
    let samples = (rows - 1) * samples_per_hop_within(rows, ring_cap) + 1;
    route_triangles(samples)
        + bead_instances(rows) * BEAD_TRIANGLES
        + ring_instances(sidecar) * BEAD_TRIANGLES
}

/// The largest centreline cap (at most `ROUTE_RING_CAP`) whose route fits in
/// `tris`; the minimum detail cap when even that does not fit.
pub fn ring_cap_for_budget(rows: usize, sidecar: usize, tris: usize) -> usize {
    let min_cap = rows.max(2);
    (min_cap..=ROUTE_RING_CAP.max(min_cap))
        .rev()
        .find(|&cap| route_triangles_at(rows, sidecar, cap) <= tris)
        .unwrap_or(min_cap)
}

/// The costliest acceptable route: the maximum over every path length up to
/// `MAX_PATH`, with a full sidecar (`MAX_SIDECAR` marks).
pub fn route_worst_triangles() -> usize {
    (2..=MAX_PATH)
        .map(|rows| route_triangles_for(rows, MAX_SIDECAR))
        .max()
        .unwrap_or(0)
}

// ── animation ──

/// One frame of the route animation, in route-sample units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RouteFrameState {
    /// trace progress 0..1
    pub path_t: f32,
    /// head as a fractional sample index
    pub head: f32,
    /// head as u ∈ [0, 1] (shader `head_u`)
    pub head_u: f32,
    /// comet position (fractional sample) or None
    pub comet: Option<f32>,
    pub comet_size: f32,
    /// answer ring shown
    pub answer: bool,
    /// pulse ring phase 0..1, None when hidden
    pub pulse: Option<f32>,
    /// glow multiplier including the beat
    pub glow: f32,
    /// Draw-in envelope 0..1: 1 while the trace is drawing in, easing to 0
    /// over [`WALK_SETTLE_S`] once it converges; 0 under reduced motion.
    pub walk: f32,
}

/// `el` seconds after the route arrived. `beat` is `Some((phase, pulse))` when
/// a beat clock is locked (pulse is the 0..1 envelope). Under reduced motion
/// the route is shown converged with no comet, no pulse ring and no beat.
pub fn animate(
    samples: usize,
    el: f32,
    glow: f32,
    beat: Option<(f32, f32)>,
    reduced_motion: bool,
) -> RouteFrameState {
    let last = samples.saturating_sub(1) as f32;
    let beat = if reduced_motion { None } else { beat };
    let path_t = if reduced_motion {
        1.0
    } else {
        clamp01(el / PATH_DUR)
    };
    let head = if path_t < 1.0 {
        ease::io(path_t) * last
    } else {
        last
    };
    let glow = glow * beat.map_or(1.0, |(_, p)| 1.0 + 0.2 * p);
    let (comet, comet_size) = if samples < 2 {
        (None, 1.0)
    } else if path_t < 1.0 {
        (
            Some((head + beat.map_or(0.0, |(_, p)| 0.015 * p * last)).min(last)),
            1.0,
        )
    } else if !reduced_motion {
        (Some(((el / COMET_LOOP_S) % 1.0) * last), 0.7)
    } else {
        (None, 1.0)
    };
    let answer = path_t >= 1.0 && samples >= 2;
    let pulse = if answer && !reduced_motion {
        Some(beat.map_or((el / PULSE_PERIOD_S) % 1.0, |(ph, _)| clamp01(ph)))
    } else {
        None
    };
    let walk = if reduced_motion || samples < 2 {
        0.0
    } else if path_t < 1.0 {
        1.0
    } else {
        1.0 - clamp01((el - PATH_DUR) / WALK_SETTLE_S)
    };
    RouteFrameState {
        path_t,
        head,
        head_u: if last > 0.0 { head / last } else { 0.0 },
        comet,
        comet_size,
        answer,
        pulse,
        glow,
        walk,
    }
}

/// One frame of the route framing cue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    /// Overall opacity 0..1 (fade in, hold, fade out).
    pub alpha: f32,
    /// Phase 0..1 of the brightness wave running towards the answer; `None`
    /// under reduced motion (the dots hold steady).
    pub march: Option<f32>,
    /// Answer-ring highlight 0..1.
    pub highlight: f32,
    /// Whether the highlight may grow the ring (false under reduced motion).
    pub grow: bool,
}

/// The cue `age` seconds after a new route arrived, or `None` once it is over.
/// Reduced motion keeps the fade (an opacity change, not motion) but drops the
/// travelling wave and the ring growth.
pub fn cue_at(age: f32, reduced_motion: bool) -> Option<Cue> {
    if !(0.0..CUE_SECONDS).contains(&age) {
        return None;
    }
    let alpha = clamp01(age / CUE_FADE_IN_S).min(clamp01((CUE_SECONDS - age) / CUE_FADE_OUT_S));
    Some(Cue {
        alpha,
        march: (!reduced_motion).then(|| (age * CUE_MARCH_HZ).fract()),
        highlight: alpha,
        grow: !reduced_motion,
    })
}

/// Where the guide dots run from, in the route's (cloud-local) space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CueOrigin {
    /// Controller tip (or the head when no controller is tracked).
    pub from: Vec3,
    /// Cloud-local units per metre (the inverse of the cloud's world scale).
    pub local_per_m: f32,
}

/// Append the [`CUE_DOTS`] guide dots from `origin` to the answer `to` (stride
/// 16, the bead disc). The line starts [`CUE_START_M`] past the controller and
/// stops short of the answer ring; dots grow from [`CUE_DOT_M`] to 3× along it.
/// Hidden (no cue, no origin, or degenerate) dots get a near-zero scale.
pub fn push_cue_dots(buf: &mut Vec<f32>, to: Vec3, origin: Option<CueOrigin>, cue: Option<Cue>) {
    let line = origin.zip(cue).and_then(|(o, c)| {
        let d = [to[0] - o.from[0], to[1] - o.from[1], to[2] - o.from[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let start = CUE_START_M * o.local_per_m;
        let end = len - RING_R * 1.15;
        (o.local_per_m.is_finite() && o.local_per_m > 0.0 && end > start)
            .then(|| (o, c, [d[0] / len, d[1] / len, d[2] / len], start, end))
    });
    let tip = hex_rgb(ROUTE_TIP);
    for i in 0..CUE_DOTS {
        match line {
            Some((o, c, u, start, end)) => {
                let t = (i as f32 + 0.5) / CUE_DOTS as f32;
                let along = start + (end - start) * t;
                let p = [
                    o.from[0] + u[0] * along,
                    o.from[1] + u[1] * along,
                    o.from[2] + u[2] * along,
                ];
                let wave = c.march.map_or(0.8, |m| {
                    0.45 + 0.55 * (0.5 + 0.5 * (std::f32::consts::TAU * (t - m)).cos())
                });
                // white near the hand, the answer's orange near the answer
                let col = [
                    1.0 + (tip[0] - 1.0) * t,
                    1.0 + (tip[1] - 1.0) * t,
                    1.0 + (tip[2] - 1.0) * t,
                ];
                let k = 1.6 * wave;
                let near = CUE_DOT_M * o.local_per_m;
                let far = (3.0 * near).max(CUE_FAR_DOT_OF_RING * RING_R);
                push_instance(
                    buf,
                    p,
                    near + (far - near) * t,
                    [col[0] * k, col[1] * k, col[2] * k, c.alpha],
                );
            }
            None => push_instance(buf, to, 1e-5, [0.0; 4]),
        }
    }
}

fn push_instance(buf: &mut Vec<f32>, p: Vec3, s: f32, c: [f32; 4]) {
    buf.extend_from_slice(&[
        s, 0.0, 0.0, p[0], 0.0, s, 0.0, p[1], 0.0, 0.0, s, p[2], c[0], c[1], c[2], c[3],
    ]);
}

/// The headset's bead MultiMesh: [`bead_buffer_desktop_look`] with the comet
/// head and glow at [`XR_WALK_THICKNESS_SCALE`] / [`XR_WALK_GLOW_SCALE`] (the
/// head held to at least [`COMET_MIN_DEG`] at [`COMET_VIEW_M`], using the
/// cue origin's `local_per_m`), each bead and halo blended from the walk
/// factors to [`XR_ROUTE_THICKNESS_SCALE`] / [`XR_ROUTE_GLOW_SCALE`] by
/// [`walk_envelope`] at its knot, and the guide dots at the line factors.
/// Positions, opacity and the instance count are the desktop's.
pub fn bead_buffer(
    r: &RouteSamples,
    st: &RouteFrameState,
    beat_pulse: f32,
    cue_origin: Option<CueOrigin>,
    cue: Option<Cue>,
    cue_target: Option<Vec3>,
) -> Vec<f32> {
    let mut buf = bead_buffer_desktop_look(r, st, beat_pulse, cue_origin, cue, cue_target);
    let scale = |inst: &mut [f32], t: f32, g: f32| {
        for k in [0, 5, 10] {
            inst[k] *= t;
        }
        for c in &mut inst[12..15] {
            *c *= g;
        }
    };
    let last = r.pts.len().saturating_sub(1).max(1) as f32;
    let knots = r.knots.len();
    for (i, inst) in buf.chunks_mut(STRIDE).enumerate() {
        if i < 2 * knots {
            // bead + halo: walk scale while popping in near the head
            let e = walk_envelope(r.knots[i / 2] as f32 / last, st.head_u, st.walk);
            scale(
                inst,
                lerp(XR_ROUTE_THICKNESS_SCALE, XR_WALK_THICKNESS_SCALE, e),
                lerp(XR_ROUTE_GLOW_SCALE, XR_WALK_GLOW_SCALE, e),
            );
        } else if i < 2 * knots + 2 {
            scale(inst, XR_WALK_THICKNESS_SCALE, XR_WALK_GLOW_SCALE);
        } else {
            scale(inst, XR_ROUTE_THICKNESS_SCALE, XR_ROUTE_GLOW_SCALE);
        }
    }
    // the comet head never drops under COMET_MIN_DEG at COMET_VIEW_M; its
    // glow grows with it so the look keeps its proportions
    let lpm = cue_origin.map_or(0.0, |o| o.local_per_m);
    let head = 2 * knots * STRIDE;
    if st.comet.is_some() && lpm.is_finite() && lpm > 0.0 && buf.len() >= head + 2 * STRIDE {
        let min_r = comet_min_radius_m() * lpm;
        if buf[head] < min_r {
            let k = min_r / buf[head];
            for inst in buf[head..head + 2 * STRIDE].chunks_mut(STRIDE) {
                for j in [0, 5, 10] {
                    inst[j] *= k;
                }
            }
        }
    }
    buf
}

/// Bead + halo per knot (the root bead stays hidden), the comet head and its
/// glow, then the framing cue's guide dots — one additive disc MultiMesh,
/// stride 16, at the desktop's sizes and brightness.
pub fn bead_buffer_desktop_look(
    r: &RouteSamples,
    st: &RouteFrameState,
    beat_pulse: f32,
    cue_origin: Option<CueOrigin>,
    cue: Option<Cue>,
    cue_target: Option<Vec3>,
) -> Vec<f32> {
    let mut buf = Vec::with_capacity(bead_instances(r.knots.len()) * STRIDE);
    let last = r.pts.len().saturating_sub(1).max(1) as f32;
    let bright = 1.2 + 0.4 * st.glow;
    for (j, &ki) in r.knots.iter().enumerate() {
        let sc = if j == 0 || st.path_t <= 0.0 {
            0.0
        } else {
            bead_scale(st.head, ki as f32)
        };
        let p = r.pts.get(ki).copied().unwrap_or([0.0; 3]);
        let halo = if (ki as f32) / last < GRADIENT_MID {
            hex_rgb(ROUTE_ROOT)
        } else {
            hex_rgb(ROUTE_TIP)
        };
        push_instance(
            &mut buf,
            p,
            (BEAD_R * sc).max(1e-5),
            [bright, bright, bright, 1.0],
        );
        push_instance(
            &mut buf,
            p,
            (BEAD_R * 2.6 * sc * st.glow.min(1.5)).max(1e-5),
            [halo[0], halo[1], halo[2], 0.35],
        );
    }
    let (cp, size) = match st.comet {
        Some(c) => (point_at(&r.pts, c), st.comet_size),
        None => ([0.0; 3], 0.0),
    };
    let pulse = 1.0 + 0.35 * beat_pulse;
    let core = 1.5 + st.glow;
    let tip = hex_rgb(ROUTE_TIP);
    push_instance(
        &mut buf,
        cp,
        (COMET_R * size * pulse).max(1e-5),
        [core, core, core, 1.0],
    );
    push_instance(
        &mut buf,
        cp,
        (COMET_R * 5.0 * size * st.glow.min(1.6) * pulse).max(1e-5),
        [tip[0], tip[1], tip[2], 0.6],
    );
    let answer = cue_target.unwrap_or_else(|| r.answer_point());
    push_cue_dots(
        &mut buf,
        answer,
        cue_origin,
        cue.filter(|_| r.pts.len() >= 2),
    );
    buf
}

/// Camera-facing rings (stride 16; the shader billboards): root ring, answer
/// ring, pulse ring, then a gold mark per sidecar row present in the cloud.
/// Hidden rings get a near-zero scale so the instance count stays fixed.
pub fn ring_buffer(
    r: &RouteSamples,
    st: &RouteFrameState,
    sidecar: &[Vec3],
    ghosts: &[Vec3],
    root_pulse: f32,
    cue: Option<Cue>,
) -> Vec<f32> {
    let mut buf = Vec::with_capacity((3 + sidecar.len() + ghosts.len()) * STRIDE);
    let root = r.pts.first().copied().unwrap_or([0.0; 3]);
    let tipp = r.answer_point();
    let tip = hex_rgb(ROUTE_TIP);
    let shown = r.pts.len() >= 2;
    push_instance(
        &mut buf,
        root,
        if shown { 1.8 * root_pulse } else { 1e-5 },
        [0.9, 0.9, 0.9, 0.9],
    );
    // the framing cue brightens (and, with motion allowed, grows) the answer ring
    let (h, grow) = cue.map_or((0.0, false), |c| (c.highlight, c.grow));
    let ak = (1.0 + 0.6 * st.glow) * (1.0 + ANSWER_HIGHLIGHT_GAIN * h);
    let ar = RING_R
        * if grow {
            1.0 + ANSWER_HIGHLIGHT_GROW * h
        } else {
            1.0
        };
    push_instance(
        &mut buf,
        tipp,
        if st.answer { ar } else { 1e-5 },
        [tip[0] * ak, tip[1] * ak, tip[2] * ak, 1.0],
    );
    match st.pulse {
        Some(pr) => push_instance(
            &mut buf,
            tipp,
            RING_R * (1.0 + pr * 2.7),
            [tip[0], tip[1], tip[2], 1.0 - pr],
        ),
        None => push_instance(&mut buf, tipp, 1e-5, [0.0; 4]),
    }
    let gold = hex_rgb(ROUTE_SIDECAR);
    for &p in sidecar {
        push_instance(
            &mut buf,
            p,
            MARK_R * 1.25,
            [gold[0], gold[1], gold[2], 0.95],
        );
    }
    let ghost = hex_rgb(ROUTE_GHOST);
    for &p in ghosts {
        push_instance(
            &mut buf,
            p,
            GHOST_R,
            [ghost[0], ghost[1], ghost[2], GHOST_ALPHA],
        );
    }
    buf
}

// ── state ──

/// A route being shown.
#[derive(Debug, Clone, Default)]
pub struct ActiveRoute {
    pub frame: Option<RouteFrame>,
    pub samples: RouteSamples,
    pub sidecar_pts: Vec<Vec3>,
    /// Placed hits outside the sample: dim hollow ghost marks.
    pub ghost_pts: Vec<Vec3>,
    pub el: f32,
    /// Seconds since this route first arrived, for the framing cue (`None`
    /// once a route is cleared).
    pub cue_age: Option<f32>,
    /// Centreline sample cap from `frame_budget`; 0 = `ROUTE_RING_CAP`.
    pub ring_cap: usize,
    /// A point the operator picked from the HUD hit list: the guide cue runs
    /// there instead of to the answer (`None` = the answer).
    pub focus: Option<Vec3>,
}

impl ActiveRoute {
    fn cap(&self) -> usize {
        if self.ring_cap == 0 {
            ROUTE_RING_CAP
        } else {
            self.ring_cap
        }
    }

    /// Re-sample under a new centreline cap. Returns true when the geometry
    /// changed (the caller rebuilds the mesh); the animation clock keeps going.
    pub fn set_ring_cap(&mut self, cap: usize, positions: &[f32]) -> bool {
        let before = self.cap();
        self.ring_cap = cap.min(ROUTE_RING_CAP);
        let Some(f) = self.frame.as_ref() else {
            return false;
        };
        let rows = f.anchors();
        if samples_per_hop_within(rows, before) == samples_per_hop_within(rows, self.cap()) {
            return false;
        }
        self.samples = sample_frame(f, positions, samples_per_hop_within(rows, self.cap()));
        true
    }

    /// Show `f`. Returns true for a new route (different snapshot or path, or
    /// any headset-built route), which restarts the trace and the framing cue. The desktop repeats a
    /// live route every 10 s for late joiners; a repeat only refreshes the
    /// sidecar marks, query and stats, so the trace is not replayed and the
    /// cue does not fire again.
    pub fn set(&mut self, f: RouteFrame, positions: &[f32]) -> bool {
        // only the desktop repeats a route; a headset query (preset or
        // typed) is an operator action and always walks, even when its
        // answer matches the route shown
        let same = self.frame.as_ref().is_some_and(|c| {
            c.source == RouteSource::Relay
                && f.source == RouteSource::Relay
                && c.snapshot_id == f.snapshot_id
                && c.path == f.path
                && c.origin == f.origin
                && c.hit_points == f.hit_points
        });
        if !same {
            self.samples = sample_frame(
                &f,
                positions,
                samples_per_hop_within(f.anchors(), self.cap()),
            );
            self.el = 0.0;
            self.cue_age = Some(0.0);
            self.focus = None;
        }
        self.sidecar_pts = f
            .sidecar
            .iter()
            .filter_map(|&r| {
                let o = r as usize * 3;
                (o + 2 < positions.len())
                    .then(|| [positions[o], positions[o + 1], positions[o + 2]])
            })
            .collect();
        self.ghost_pts = f.ghost_points();
        self.frame = Some(f);
        !same
    }

    /// Point the guide cue at a cloud-local point (a hit outside the sample,
    /// placed by its `position`) and replay it. False without a route.
    pub fn focus_point(&mut self, p: Vec3) -> bool {
        if self.samples.pts.len() < 2 || !p.iter().all(|c| c.is_finite()) {
            return false;
        }
        self.focus = Some(p);
        self.cue_age = Some(0.0);
        true
    }

    /// Point the guide cue at snapshot row `row` (a hit picked on the HUD) and
    /// replay it. False when there is no route or the row is out of range.
    pub fn focus_row(&mut self, row: u32, positions: &[f32]) -> bool {
        let o = row as usize * 3;
        if self.samples.pts.len() < 2 || o + 2 >= positions.len() {
            return false;
        }
        self.focus = Some([positions[o], positions[o + 1], positions[o + 2]]);
        self.cue_age = Some(0.0);
        true
    }

    /// The cue as the rings see it: a cue sent to a picked hit leaves the
    /// answer ring unhighlighted (the dots point elsewhere).
    pub fn ring_cue(&self, reduced_motion: bool) -> Option<Cue> {
        let c = self.cue(reduced_motion)?;
        Some(if self.focus.is_some() {
            Cue {
                highlight: 0.0,
                grow: false,
                ..c
            }
        } else {
            c
        })
    }

    /// Where the guide cue points: the picked hit, else the answer.
    pub fn cue_target(&self) -> Vec3 {
        self.focus.unwrap_or_else(|| self.samples.answer_point())
    }

    /// Advance the trace and cue clocks.
    pub fn advance(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.el += dt;
        if let Some(a) = self.cue_age.as_mut() {
            *a += dt;
        }
    }

    /// The framing cue now, if it is still showing.
    pub fn cue(&self, reduced_motion: bool) -> Option<Cue> {
        if self.samples.pts.len() < 2 {
            return None;
        }
        self.cue_age.and_then(|a| cue_at(a, reduced_motion))
    }
    pub fn clear(&mut self) {
        let ring_cap = self.ring_cap;
        *self = ActiveRoute {
            ring_cap,
            ..ActiveRoute::default()
        };
    }
    /// Rows to keep lit in the cloud: the path and the sidecar hits.
    pub fn keep_rows(&self) -> Vec<u32> {
        self.frame.as_ref().map_or(Vec::new(), |f| {
            f.path.iter().chain(f.sidecar.iter()).copied().collect()
        })
    }
}

// ── Godot adapter ──

#[cfg(not(test))]
fn v3(p: Vec3) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct MemoryRoute {
    gate: RouteGate,
    route: ActiveRoute,
    state: Option<RouteFrameState>,
    /// reduced-motion flag of the last `tick`, for the cue
    reduced: bool,
    last_error: String,
    /// Sequence of routes built in the headset (`offer_query_response`).
    local_seq: u64,
    base: Base<RefCounted>,
}

#[cfg(not(test))]
#[godot_api]
impl MemoryRoute {
    #[func]
    fn create() -> Gd<Self> {
        Gd::from_init_fn(|base| Self {
            gate: RouteGate::default(),
            route: ActiveRoute::default(),
            state: None,
            reduced: true,
            last_error: String::new(),
            local_seq: 0,
            base,
        })
    }

    /// Offer a `POST /api/memory-cloud/query` response from this headset as a
    /// sidecar top-k route (`memory_query::sidecar_route`), through the same
    /// gate and verdicts as `offer_json`. `sent_at_ms` is now in Unix ms, so a
    /// later desktop relay still replaces it.
    #[func]
    fn offer_query_response(
        &mut self,
        json: GString,
        loaded_snapshot: GString,
        positions: PackedFloat32Array,
        sent_at_ms: f64,
    ) -> GString {
        let a = match crate::memory_query::parse_query_response(&json.to_string()) {
            Ok(a) => a,
            Err(e) => {
                self.last_error = e.to_string();
                return GString::from("error");
            }
        };
        self.local_seq += 1;
        let f = crate::memory_query::sidecar_route(&a, sent_at_ms, self.local_seq);
        let loaded = loaded_snapshot.to_string();
        let d = self.gate.offer(
            f,
            (!loaded.is_empty()).then_some(loaded.as_str()),
            positions.len() / 3,
        );
        self.apply_decision(d, positions.as_slice())
    }

    /// Send the guide cue to snapshot row `row` (a hit picked on the HUD).
    /// False without a route or for a row outside the cloud.
    #[func]
    fn focus_row(&mut self, row: i64, positions: PackedFloat32Array) -> bool {
        u32::try_from(row).is_ok_and(|r| self.route.focus_row(r, positions.as_slice()))
    }

    /// Send the guide cue to a cloud-local point (a hit outside the sample,
    /// placed by its `position`). False without a route.
    #[func]
    fn focus_point(&mut self, p: Vector3) -> bool {
        self.route.focus_point([p.x, p.y, p.z])
    }

    /// "relay" (desktop traversal), "sidecar_top_k" (built here) or "".
    #[func]
    fn route_source(&self) -> GString {
        GString::from(match self.route.frame.as_ref().map(|f| f.source) {
            Some(RouteSource::Relay) => "relay",
            Some(RouteSource::SidecarTopK) => "sidecar_top_k",
            None => "",
        })
    }

    /// Offer a `memoryRoute` text frame. Returns one of "apply", "refresh",
    /// "clear", "stale", "reload", "drop" or "error" (see `last_error()`). On
    /// "apply" a new route is sampled from `positions` (the loaded cloud's
    /// 3·count floats); "refresh" is the desktop's 10 s repeat of the route
    /// already shown (marks, query and stats updated; geometry, trace clock
    /// and cue untouched).
    #[func]
    fn offer_json(
        &mut self,
        json: GString,
        loaded_snapshot: GString,
        positions: PackedFloat32Array,
    ) -> GString {
        let f = match parse_route(&json.to_string()) {
            Ok(f) => f,
            Err(e) => {
                self.last_error = e.to_string();
                return GString::from("error");
            }
        };
        let loaded = loaded_snapshot.to_string();
        let d = self.gate.offer(
            f,
            (!loaded.is_empty()).then_some(loaded.as_str()),
            positions.len() / 3,
        );
        self.apply_decision(d, positions.as_slice())
    }

    /// Re-offer the frame held for a reload, against the snapshot now loaded.
    /// Returns "" when nothing was pending.
    #[func]
    fn after_reload(&mut self, loaded_snapshot: GString, positions: PackedFloat32Array) -> GString {
        let loaded = loaded_snapshot.to_string();
        match self.gate.after_reload(
            (!loaded.is_empty()).then_some(loaded.as_str()),
            positions.len() / 3,
        ) {
            Some(d) => self.apply_decision(d, positions.as_slice()),
            None => GString::new(),
        }
    }

    #[func]
    fn has_pending(&self) -> bool {
        self.gate.has_pending()
    }

    #[func]
    fn clear(&mut self) {
        self.route.clear();
        self.state = None;
    }

    #[func]
    fn last_error(&self) -> GString {
        GString::from(self.last_error.as_str())
    }

    #[func]
    fn is_active(&self) -> bool {
        self.route.frame.is_some() && self.route.samples.pts.len() >= 2
    }

    #[func]
    fn snapshot_id(&self) -> GString {
        GString::from(
            self.route
                .frame
                .as_ref()
                .map_or("", |f| f.snapshot_id.as_str()),
        )
    }

    #[func]
    fn hop_count(&self) -> i64 {
        self.route
            .frame
            .as_ref()
            .map_or(0, |f| f.anchors().saturating_sub(1) as i64)
    }

    #[func]
    fn keep_rows(&self) -> PackedInt32Array {
        PackedInt32Array::from(
            self.route
                .keep_rows()
                .into_iter()
                .map(|r| r as i32)
                .collect::<Vec<_>>()
                .as_slice(),
        )
    }

    #[func]
    fn sample_count(&self) -> i64 {
        self.route.samples.pts.len() as i64
    }

    #[func]
    fn triangle_estimate(&self) -> i64 {
        route_total_triangles(&self.route) as i64
    }

    /// Apply `frame_budget`'s centreline cap; true when the mesh must be
    /// rebuilt.
    #[func]
    fn set_ring_cap(&mut self, cap: i64, positions: PackedFloat32Array) -> bool {
        self.route
            .set_ring_cap(cap.max(0) as usize, positions.as_slice())
    }

    /// [path rows, sidecar marks] of the shown route ([0, 0] when none), the
    /// route's demand for `FrameBudget.allocate`.
    #[func]
    fn route_shape(&self) -> PackedInt32Array {
        match (&self.route.frame, self.route.samples.pts.len() >= 2) {
            (Some(f), true) => PackedInt32Array::from(
                &[
                    f.anchors() as i32,
                    (self.route.sidecar_pts.len() + self.route.ghost_pts.len()) as i32,
                ][..],
            ),
            _ => PackedInt32Array::from(&[0, 0][..]),
        }
    }

    /// Triangles per bead disc (`BEAD_TRIANGLES`), for the scene's mesh check.
    #[func]
    fn bead_triangles(&self) -> i64 {
        BEAD_TRIANGLES as i64
    }

    /// Mesh arrays for the route surface (Mesh.ARRAY_MAX-sized Array).
    #[func]
    fn mesh_arrays(&self, glow: f32) -> VariantArray {
        let m = build_route_mesh(&self.route.samples.pts, glow);
        let mut arr = VariantArray::new();
        // Mesh.ARRAY_MAX = 13: VERTEX, NORMAL, TANGENT, COLOR, TEX_UV, TEX_UV2,
        // CUSTOM0..3, BONES, WEIGHTS, INDEX
        for _ in 0..13 {
            arr.push(&Variant::nil());
        }
        if m.vertex.is_empty() {
            return arr;
        }
        let verts: Vec<Vector3> = m.vertex.iter().map(|&p| v3(p)).collect();
        let norms: Vec<Vector3> = m.normal.iter().map(|&p| v3(p)).collect();
        let cols: Vec<Color> = m
            .colour
            .iter()
            .map(|c| Color::from_rgba(c[0], c[1], c[2], c[3]))
            .collect();
        let uv: Vec<Vector2> = m.uv.iter().map(|u| Vector2::new(u[0], u[1])).collect();
        let uv2: Vec<Vector2> = m.uv2.iter().map(|u| Vector2::new(u[0], u[1])).collect();
        arr.set(0, &PackedVector3Array::from(verts.as_slice()).to_variant());
        arr.set(1, &PackedVector3Array::from(norms.as_slice()).to_variant());
        arr.set(3, &PackedColorArray::from(cols.as_slice()).to_variant());
        arr.set(4, &PackedVector2Array::from(uv.as_slice()).to_variant());
        arr.set(5, &PackedVector2Array::from(uv2.as_slice()).to_variant());
        arr.set(12, &PackedInt32Array::from(m.index.as_slice()).to_variant());
        arr
    }

    /// Advance the animation by `dt`. `beat_phase` < 0 means no locked beat.
    /// Returns the shader parameters as a Dictionary: head_u, tail_u, glow,
    /// path_t, answer, comet (bool).
    #[func]
    fn tick(
        &mut self,
        dt: f32,
        glow: f32,
        beat_phase: f32,
        beat_pulse: f32,
        reduced_motion: bool,
    ) -> Dictionary {
        self.route.advance(dt);
        self.reduced = reduced_motion;
        let beat = (beat_phase >= 0.0).then_some((beat_phase, clamp01(beat_pulse)));
        let st = animate(
            self.route.samples.pts.len(),
            self.route.el,
            glow,
            beat,
            reduced_motion,
        );
        self.state = Some(st);
        let last = self.route.samples.pts.len().saturating_sub(1).max(1) as f32;
        let mut d = Dictionary::new();
        d.set("head_u", st.head_u);
        d.set("comet_u", st.comet.map_or(-1.0, |c| c / last));
        d.set("tail_u", TAIL_FRACTION);
        d.set("glow", st.glow);
        d.set("path_t", st.path_t);
        d.set("answer", st.answer);
        // drawing-in segment (memory_route.gdshader walk_*)
        d.set("walk", st.walk);
        d.set("walk_window", WALK_WINDOW);
        d.set("walk_width", walk_width_ratio());
        d.set("walk_glow", walk_glow_ratio());
        d.set(
            "cue",
            self.route.cue(reduced_motion).map_or(0.0, |c| c.alpha),
        );
        d
    }

    /// Bead discs, comet and the framing cue's guide dots. `cue_from` is the
    /// controller tip in the route's (cloud-local) space and `local_per_m`
    /// the cloud-local units per metre; `local_per_m <= 0` hides the dots.
    #[func]
    fn bead_buffer(
        &self,
        beat_pulse: f32,
        cue_from: Vector3,
        local_per_m: f32,
    ) -> PackedFloat32Array {
        let Some(st) = self.state else {
            return PackedFloat32Array::new();
        };
        let origin = (local_per_m > 0.0).then_some(CueOrigin {
            from: [cue_from.x, cue_from.y, cue_from.z],
            local_per_m,
        });
        let cue = self.route.cue(self.reduced);
        PackedFloat32Array::from(
            bead_buffer(
                &self.route.samples,
                &st,
                clamp01(beat_pulse),
                origin,
                cue,
                Some(self.route.cue_target()),
            )
            .as_slice(),
        )
    }

    #[func]
    fn ring_buffer(&self, root_pulse: f32) -> PackedFloat32Array {
        let Some(st) = self.state else {
            return PackedFloat32Array::new();
        };
        let cue = self.route.ring_cue(self.reduced);
        let mut rings = ring_buffer(
            &self.route.samples,
            &st,
            &self.route.sidecar_pts,
            &self.route.ghost_pts,
            root_pulse,
            cue,
        );
        mark_as_rings(&mut rings);
        PackedFloat32Array::from(rings.as_slice())
    }

    /// Opacity of the framing cue now (0 when it is not showing).
    #[func]
    fn cue_alpha(&self) -> f32 {
        self.route.cue(self.reduced).map_or(0.0, |c| c.alpha)
    }

    /// The HUD Memory row's sidecar line (`agreement_line`), "" without a
    /// route.
    #[func]
    fn agreement_line(&self) -> GString {
        GString::from(agreement_line(self.route.frame.as_ref()).as_str())
    }

    /// `ROUTE_RENDER_PRIORITY` / `OVERLAY_RENDER_PRIORITY` for the scripts.
    /// Headset factor on the route's line widths ([`XR_ROUTE_THICKNESS_SCALE`]).
    #[func]
    fn xr_route_thickness_scale() -> f32 {
        XR_ROUTE_THICKNESS_SCALE
    }

    /// Headset factor on the route lines' brightness ([`XR_ROUTE_GLOW_SCALE`]).
    #[func]
    fn xr_route_glow_scale() -> f32 {
        XR_ROUTE_GLOW_SCALE
    }

    /// Headset factor on the animated walk's sizes ([`XR_WALK_THICKNESS_SCALE`]).
    #[func]
    fn xr_walk_thickness_scale() -> f32 {
        XR_WALK_THICKNESS_SCALE
    }

    /// Headset factor on the walk's brightness ([`XR_WALK_GLOW_SCALE`]).
    #[func]
    fn xr_walk_glow_scale() -> f32 {
        XR_WALK_GLOW_SCALE
    }

    /// The comet now, for the scene's walk check and the live capture:
    /// `{shown, u, position, radius}` in cloud-local units from the last
    /// `bead_buffer` inputs (`radius` 0 when no comet shows).
    #[func]
    fn comet_state(&self, cue_from: Vector3, local_per_m: f32) -> Dictionary {
        let mut d = Dictionary::new();
        let st = self.state;
        let comet = st.and_then(|s| s.comet);
        d.set("shown", comet.is_some());
        let last = self.route.samples.pts.len().saturating_sub(1).max(1) as f32;
        d.set("u", comet.map_or(-1.0, |c| c / last));
        let (p, r) = match (st, comet) {
            (Some(st), Some(c)) => {
                let origin = (local_per_m > 0.0).then_some(CueOrigin {
                    from: [cue_from.x, cue_from.y, cue_from.z],
                    local_per_m,
                });
                let buf = bead_buffer(&self.route.samples, &st, 0.0, origin, None, None);
                let o = 2 * self.route.samples.knots.len() * STRIDE;
                (
                    point_at(&self.route.samples.pts, c),
                    buf.get(o).copied().unwrap_or(0.0),
                )
            }
            _ => ([0.0; 3], 0.0),
        };
        d.set("position", v3(p));
        d.set("radius", r);
        d.set("walk", st.map_or(0.0, |s| s.walk));
        d.set("path_t", st.map_or(0.0, |s| s.path_t));
        d
    }

    #[func]
    fn route_render_priority(&self) -> i32 {
        ROUTE_RENDER_PRIORITY
    }

    #[func]
    fn overlay_render_priority(&self) -> i32 {
        OVERLAY_RENDER_PRIORITY
    }
}

#[cfg(not(test))]
impl MemoryRoute {
    fn apply_decision(&mut self, d: RouteDecision, positions: &[f32]) -> GString {
        match d {
            RouteDecision::Apply(f) => {
                if self.route.set(f, positions) {
                    self.state = None;
                    GString::from("apply")
                } else {
                    GString::from("refresh")
                }
            }
            RouteDecision::Clear => {
                self.route.clear();
                self.state = None;
                GString::from("clear")
            }
            RouteDecision::Stale => GString::from("stale"),
            RouteDecision::Reload => GString::from("reload"),
            RouteDecision::Drop => GString::from("drop"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(snap: &str, seq: u64, sent: f64, path: &[u32]) -> RouteFrame {
        RouteFrame {
            snapshot_id: snap.into(),
            seq,
            sent_at: sent,
            path: path.to_vec(),
            sidecar: vec![],
            query: String::new(),
            stats: None,
            source: RouteSource::Relay,
            origin: None,
            hit_points: Vec::new(),
            hit_sampled: Vec::new(),
        }
    }

    // ── query point origin (ADR-2136) ──

    #[test]
    fn an_origin_route_starts_at_the_query_point_and_answers_on_the_top_hit() {
        // rows 0..3 on a line; the query point beside row 0
        let pos: Vec<f32> = vec![10.0, 0.0, 0.0, 20.0, 0.0, 0.0, 30.0, 0.0, 0.0];
        let r = sample_route_from(Some([0.0, 5.0, 0.0]), &[0, 1, 2], &pos, 4);
        assert_eq!(r.pts[0], [0.0, 5.0, 0.0], "starts at the query point");
        assert_eq!(r.knots, vec![0, 4, 8, 12]);
        assert_eq!(r.answer, 4, "the answer is the top hit, the first row");
        assert_eq!(r.answer_point(), [10.0, 0.0, 0.0]);
        assert_eq!(*r.pts.last().unwrap(), [30.0, 0.0, 0.0], "then rank order");
        // the relay path keeps its answer at the end
        let plain = sample_route(&[0, 1, 2], &pos, 4);
        assert_eq!(plain.answer, plain.pts.len() - 1);
        assert_eq!(plain.answer_point(), [30.0, 0.0, 0.0]);
        // one row plus the origin is a route; one row alone is not
        assert_eq!(
            sample_route_from(Some([0.0; 3]), &[2], &pos, 4).pts.len(),
            5
        );
        assert!(sample_route(&[2], &pos, 4).pts.is_empty());
    }

    #[test]
    fn the_answer_ring_and_the_cue_go_to_the_top_hit() {
        let pos: Vec<f32> = vec![10.0, 0.0, 0.0, 20.0, 0.0, 0.0, 30.0, 0.0, 0.0];
        let mut f = frame("s", 1, 0.0, &[0, 1, 2]);
        f.source = RouteSource::SidecarTopK;
        f.origin = Some([0.0, 5.0, 0.0]);
        let mut r = ActiveRoute::default();
        assert!(r.set(f, &pos));
        assert_eq!(r.cue_target(), [10.0, 0.0, 0.0]);
        let st = animate(r.samples.pts.len(), 10.0, 1.0, None, true);
        let rings = ring_buffer(&r.samples, &st, &[], &[], 1.0, None);
        // ring 0 = root (the query point), ring 1 = answer (the top hit)
        let at = |i: usize| {
            [
                rings[i * STRIDE + 3],
                rings[i * STRIDE + 7],
                rings[i * STRIDE + 11],
            ]
        };
        assert_eq!(at(0), [0.0, 5.0, 0.0], "root ring on the query point");
        assert_eq!(at(1), [10.0, 0.0, 0.0], "answer ring on the top hit");
    }

    #[test]
    fn the_gate_takes_one_row_with_an_origin_and_drops_a_bad_origin() {
        let mut g = RouteGate::default();
        let mut f = frame("s", 1, 1.0, &[3]);
        f.origin = Some([1.0, 2.0, 3.0]);
        assert!(matches!(
            g.offer(f.clone(), Some("s"), 10),
            RouteDecision::Apply(_)
        ));
        let mut bad = f.clone();
        bad.seq = 2;
        bad.sent_at = 2.0;
        bad.origin = Some([f32::NAN, 0.0, 0.0]);
        assert_eq!(g.offer(bad, Some("s"), 10), RouteDecision::Drop);
        let mut lone = frame("s", 3, 3.0, &[3]);
        lone.origin = None;
        assert_eq!(
            g.offer(lone, Some("s"), 10),
            RouteDecision::Drop,
            "one row, no origin"
        );
    }

    // ── every placed hit (ADR-2136 amendment) ──

    #[test]
    fn hit_points_draw_every_placed_hit_even_outside_the_sample() {
        // two rows in the cloud; the frame carries three placed hits, the
        // middle one unsampled
        let pos: Vec<f32> = vec![10.0, 0.0, 0.0, 20.0, 0.0, 0.0];
        let mut f = frame("s", 1, 0.0, &[0]);
        f.source = RouteSource::SidecarTopK;
        f.origin = Some([0.0, 5.0, 0.0]);
        f.hit_points = vec![[10.0, 0.0, 0.0], [-7.0, 2.0, 3.0], [30.0, 0.0, 0.0]];
        f.hit_sampled = vec![true, false, true];
        assert_eq!(f.anchors(), 4, "origin + three hits");
        assert_eq!(f.ghost_points(), vec![[-7.0, 2.0, 3.0]]);
        let mut r = ActiveRoute::default();
        assert!(r.set(f.clone(), &pos));
        assert_eq!(r.samples.knots.len(), 4);
        assert_eq!(
            r.samples.pts[r.samples.knots[2]],
            [-7.0, 2.0, 3.0],
            "the unsampled hit is on the route"
        );
        assert_eq!(
            r.samples.answer_point(),
            [10.0, 0.0, 0.0],
            "answer ring on the top hit"
        );
        assert_eq!(r.ghost_pts, vec![[-7.0, 2.0, 3.0]]);
        // the ghost is a ring of its own: dimmer and smaller than a gold mark
        let st = animate(r.samples.pts.len(), 10.0, 1.0, None, true);
        let rings = ring_buffer(&r.samples, &st, &r.sidecar_pts, &r.ghost_pts, 1.0, None);
        assert_eq!(rings.len() / STRIDE, 3 + r.sidecar_pts.len() + 1);
        let g = (3 + r.sidecar_pts.len()) * STRIDE;
        assert_eq!(
            [rings[g + 3], rings[g + 7], rings[g + 11]],
            [-7.0, 2.0, 3.0]
        );
        assert!(
            rings[g] < MARK_R * 1.25 && rings[g + 15] < 0.95,
            "dimmer and smaller than gold"
        );
        // the budget counts the ghost marks
        assert_eq!(
            route_total_triangles(&r),
            route_triangles(r.samples.pts.len())
                + bead_instances(4) * BEAD_TRIANGLES
                + ring_instances(r.sidecar_pts.len() + 1) * BEAD_TRIANGLES
        );
        // the same headset query again is an operator action: it walks again
        assert!(r.set(f, &pos));
        // the cue can be sent to the unsampled hit's point
        assert!(r.focus_point([-7.0, 2.0, 3.0]));
        assert_eq!(r.cue_target(), [-7.0, 2.0, 3.0]);
    }

    #[test]
    fn the_gate_applies_a_frame_of_unsampled_hits_only() {
        let mut g = RouteGate::default();
        let mut f = frame("s", 1, 1.0, &[]);
        f.origin = Some([0.0; 3]);
        f.hit_points = vec![[1.0, 2.0, 3.0]];
        f.hit_sampled = vec![false];
        assert!(
            matches!(g.offer(f.clone(), Some("s"), 10), RouteDecision::Apply(_)),
            "no sampled row needed"
        );
        let mut bad = f;
        bad.seq = 2;
        bad.sent_at = 2.0;
        bad.hit_points = vec![[f32::NAN, 0.0, 0.0]];
        assert_eq!(g.offer(bad, Some("s"), 10), RouteDecision::Drop);
    }

    // ── headset-picked cue target ──

    #[test]
    fn a_picked_hit_takes_the_cue_and_leaves_the_answer_ring_plain() {
        let pos: Vec<f32> = vec![
            0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0, -30.0, 5.0, 2.0,
        ];
        let mut r = ActiveRoute::default();
        assert!(!r.focus_row(3, &pos), "no route: nothing to cue");
        r.set(frame("s", 1, 1.0, &[0, 1, 2]), &pos);
        assert_eq!(r.cue_target(), [10.0, 10.0, 0.0], "the answer by default");
        r.advance(3.0);
        assert!(!r.focus_row(9, &pos), "row outside the cloud");
        assert!(r.focus_row(3, &pos));
        assert_eq!(r.cue_target(), [-30.0, 5.0, 2.0]);
        assert_eq!(r.cue_age, Some(0.0), "the cue replays");
        let c = r.ring_cue(false).expect("cue showing");
        assert_eq!(
            (c.highlight, c.grow),
            (0.0, false),
            "answer ring not highlighted"
        );
        assert!(r.cue(false).unwrap().alpha >= 0.0);
        // the dots end at the picked point, not the answer
        let st = animate(r.samples.pts.len(), 10.0, 1.2, None, false);
        let o = Some(CueOrigin {
            from: [0.0, 0.0, 60.0],
            local_per_m: 20.0,
        });
        r.advance(1.0);
        let b = bead_buffer(&r.samples, &st, 0.0, o, r.cue(false), Some(r.cue_target()));
        let dots = &b[(r.samples.knots.len() * 2 + 2) * STRIDE..];
        let last = &dots[(CUE_DOTS - 1) * STRIDE..];
        let (lx, ly, lz) = (last[3], last[7], last[11]);
        let to_pick = ((lx + 30.0).powi(2) + (ly - 5.0).powi(2) + (lz - 2.0).powi(2)).sqrt();
        let to_answer = ((lx - 10.0).powi(2) + (ly - 10.0).powi(2) + lz.powi(2)).sqrt();
        assert!(
            to_pick < to_answer,
            "last dot near the pick ({to_pick} vs {to_answer})"
        );
        // a new route clears the pick
        r.set(frame("s", 2, 2.0, &[2, 1]), &pos);
        assert_eq!(r.focus, None);
        assert_eq!(r.cue_target(), [10.0, 0.0, 0.0]);
    }

    // ── parse ──

    #[test]
    fn parses_the_agreed_frame() {
        let j = r#"{"type":"memoryRoute","snapshotId":"s1","seq":7,"path":[4,9,2],"sidecar":[2,11,-1,"x"],"query":"how do ADRs work","sentAt":1000,"extra":true}"#;
        let f = parse_route(j).unwrap();
        assert_eq!(f.snapshot_id, "s1");
        assert_eq!(f.seq, 7);
        assert_eq!(f.path, vec![4, 9, 2]);
        assert_eq!(
            f.sidecar,
            vec![2, 11],
            "bad sidecar entries dropped, frame kept"
        );
        assert_eq!(f.query, "how do ADRs work");
        assert_eq!(f.sent_at, 1000.0);
    }

    #[test]
    fn rejects_malformed_routes() {
        assert!(matches!(parse_route("nope"), Err(RouteError::Json(_))));
        assert!(matches!(
            parse_route(r#"{"type":"memoryRoute"}"#),
            Err(RouteError::Json(_))
        ));
        assert_eq!(
            parse_route(r#"{"type":"beatClock","snapshotId":"s","path":[]}"#),
            Err(RouteError::WrongType)
        );
        assert_eq!(
            parse_route(r#"{"type":"memoryRoute","snapshotId":"","path":[]}"#),
            Err(RouteError::EmptySnapshot)
        );
        assert_eq!(
            parse_route(r#"{"type":"memoryRoute","snapshotId":"s","path":[1,-2]}"#),
            Err(RouteError::BadIndex(1))
        );
        assert_eq!(
            parse_route(r#"{"type":"memoryRoute","snapshotId":"s","path":[1,2.5]}"#),
            Err(RouteError::BadIndex(1))
        );
        assert_eq!(
            parse_route(r#"{"type":"memoryRoute","snapshotId":"s","path":["1"]}"#),
            Err(RouteError::BadIndex(0))
        );
        let long: Vec<String> = (0..MAX_PATH + 1).map(|i| i.to_string()).collect();
        let j = format!(
            r#"{{"type":"memoryRoute","snapshotId":"s","path":[{}]}}"#,
            long.join(",")
        );
        assert_eq!(parse_route(&j), Err(RouteError::TooLong(MAX_PATH + 1)));
    }

    #[test]
    fn query_is_truncated_and_missing_seq_is_zero() {
        let q = "x".repeat(500);
        let j = format!(r#"{{"type":"memoryRoute","snapshotId":"s","path":[],"query":"{q}"}}"#);
        let f = parse_route(&j).unwrap();
        assert_eq!(f.query.chars().count(), MAX_QUERY_CHARS);
        assert_eq!(f.seq, 0);
    }

    // ── gate ──

    #[test]
    fn gate_applies_in_order_and_drops_stale() {
        let mut g = RouteGate::default();
        assert!(matches!(
            g.offer(frame("s", 2, 100.0, &[0, 1]), Some("s"), 5),
            RouteDecision::Apply(_)
        ));
        assert_eq!(
            g.offer(frame("s", 1, 100.0, &[0, 1]), Some("s"), 5),
            RouteDecision::Stale
        );
        assert_eq!(
            g.offer(frame("s", 2, 100.0, &[0, 1]), Some("s"), 5),
            RouteDecision::Stale
        );
        assert!(matches!(
            g.offer(frame("s", 3, 100.0, &[0, 1]), Some("s"), 5),
            RouteDecision::Apply(_)
        ));
        // a reloaded desktop restarts seq but sends later
        assert!(matches!(
            g.offer(frame("s", 0, 200.0, &[1, 2]), Some("s"), 5),
            RouteDecision::Apply(_)
        ));
    }

    #[test]
    fn gate_clears_on_empty_path() {
        let mut g = RouteGate::default();
        assert_eq!(
            g.offer(frame("s", 1, 1.0, &[]), Some("s"), 5),
            RouteDecision::Clear
        );
        // a clear for another snapshot still clears: there is nothing to place
        assert_eq!(
            g.offer(frame("other", 2, 2.0, &[]), Some("s"), 5),
            RouteDecision::Clear
        );
    }

    #[test]
    fn gate_reloads_once_on_snapshot_mismatch() {
        let mut g = RouteGate::default();
        assert_eq!(
            g.offer(frame("new", 1, 1.0, &[0, 1]), Some("old"), 5),
            RouteDecision::Reload
        );
        assert!(g.has_pending());
        // the reload brought the matching snapshot → applied
        assert!(matches!(
            g.after_reload(Some("new"), 5),
            Some(RouteDecision::Apply(_))
        ));
        assert!(!g.has_pending());
        assert_eq!(g.after_reload(Some("new"), 5), None);
    }

    #[test]
    fn gate_drops_after_a_reload_that_did_not_help() {
        let mut g = RouteGate::default();
        assert_eq!(
            g.offer(frame("new", 1, 1.0, &[0, 1]), Some("old"), 5),
            RouteDecision::Reload
        );
        assert_eq!(g.after_reload(Some("old"), 5), Some(RouteDecision::Drop));
        // later frames naming the same unseen snapshot are dropped, not reloaded again
        assert_eq!(
            g.offer(frame("new", 2, 2.0, &[0, 1]), Some("old"), 5),
            RouteDecision::Drop
        );
        // but a different snapshot gets its own single reload
        assert_eq!(
            g.offer(frame("newer", 3, 3.0, &[0, 1]), Some("old"), 5),
            RouteDecision::Reload
        );
    }

    #[test]
    fn gate_reloads_when_nothing_is_loaded() {
        let mut g = RouteGate::default();
        assert_eq!(
            g.offer(frame("s", 1, 1.0, &[0, 1]), None, 0),
            RouteDecision::Reload
        );
    }

    #[test]
    fn gate_drops_out_of_range_rows_and_single_node_paths() {
        let mut g = RouteGate::default();
        assert_eq!(
            g.offer(frame("s", 1, 1.0, &[0, 5]), Some("s"), 5),
            RouteDecision::Drop
        );
        assert_eq!(
            g.offer(frame("s", 2, 2.0, &[3]), Some("s"), 5),
            RouteDecision::Drop
        );
    }

    // ── palette drift ──

    fn ts_source(rel: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    fn ts_hex(src: &str, field: &str) -> u32 {
        let block = &src[src.find("export const ROUTE_PALETTE").unwrap()..];
        let needle = format!("{field}: '#");
        let at = block
            .find(&needle)
            .unwrap_or_else(|| panic!("{field} missing"))
            + needle.len();
        u32::from_str_radix(&block[at..at + 6], 16).unwrap()
    }

    #[test]
    fn route_palette_matches_route_math_ts() {
        let src = ts_source("client/src/features/visualisation/memoryCloud/routeMath.ts");
        assert_eq!(ts_hex(&src, "root"), ROUTE_ROOT);
        assert_eq!(ts_hex(&src, "mid"), ROUTE_MID);
        assert_eq!(ts_hex(&src, "tip"), ROUTE_TIP);
        assert_eq!(ts_hex(&src, "mint"), ROUTE_MINT);
        assert_eq!(ts_hex(&src, "sidecar"), ROUTE_SIDECAR);
        assert_eq!(ts_hex(&src, "miss"), ROUTE_MISS);
        assert!(src.contains("export const GRADIENT_MID = 0.42;"));
        assert!(src.contains("export const PATH_DUR = 2.8;"));
        assert!(src.contains("const tail = Math.min(head, last * 0.18);"));
    }

    #[test]
    fn trajectory_sizes_match_trajectory_layer_tsx() {
        let src = ts_source("client/src/features/visualisation/memoryCloud/TrajectoryLayer.tsx");
        for (name, v) in [
            ("TUBE_R", TUBE_R),
            ("BEAD_R", BEAD_R),
            ("COMET_R", COMET_R),
            ("RING_R", RING_R),
            ("MARK_R", MARK_R),
        ] {
            let needle = format!("const {name} = ");
            let at = src.find(&needle).unwrap_or_else(|| panic!("{name}")) + needle.len();
            let lit: String = src[at..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            assert_eq!(lit.parse::<f32>().unwrap(), v, "{name}");
        }
        assert!(src.contains(&format!("const ROUTE_SAMPLES = {ROUTE_SAMPLES};")));
        let layout = ts_source("client/src/features/visualisation/memoryTrajectory/layout.ts");
        assert!(layout.contains("0.12 * len"), "space-view lift");
    }

    // ── XR route look (operator decision 2026-10-08) ──

    #[test]
    fn xr_settled_lines_are_a_tenth_and_the_walk_has_its_own_scale() {
        assert_eq!(XR_ROUTE_THICKNESS_SCALE, 0.1);
        assert_eq!(XR_ROUTE_GLOW_SCALE, 0.1);
        assert_eq!(XR_WALK_THICKNESS_SCALE, 1.0);
        assert_eq!(XR_WALK_GLOW_SCALE, 0.5, "glow about half the desktop's");
        const {
            assert!(XR_WALK_THICKNESS_SCALE > XR_ROUTE_THICKNESS_SCALE);
            assert!(XR_WALK_GLOW_SCALE > XR_ROUTE_GLOW_SCALE);
        }
        // 0.5° at 15 m is a 0.131 m disc: radius 15·tan(0.25°)
        assert!((comet_min_radius_m() - 0.065_45).abs() < 1e-4);
    }

    fn xr_look_route() -> RouteSamples {
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        sample_route(&[0, 1, 2], &pos, 16)
    }

    /// The comet head's angular diameter (degrees) for a viewer `dist_m`
    /// away, given its local radius and the cloud-local units per metre.
    fn subtends_deg(radius_local: f32, local_per_m: f32, dist_m: f32) -> f32 {
        (2.0 * (radius_local / local_per_m / dist_m).atan()).to_degrees()
    }

    #[test]
    fn the_walk_comet_subtends_half_a_degree_at_fifteen_metres() {
        let r = xr_look_route();
        let mut st = animate(r.pts.len(), 1.0, 1.2, None, false);
        assert!(st.path_t < 1.0, "mid-walk");
        st.comet_size = 1.0;
        let head_at = |lpm: f32| {
            let o = Some(CueOrigin {
                from: [0.0, -30.0, 40.0],
                local_per_m: lpm,
            });
            bead_buffer(&r, &st, 0.0, o, None, None)[2 * r.knots.len() * STRIDE]
        };
        // live HP 2026-10-08: graph 0.016875 m/unit × cloud 8.903 → 6.66 local/m
        for lpm in [6.66, 20.0, 60.0] {
            let deg = subtends_deg(head_at(lpm), lpm, COMET_VIEW_M);
            assert!(deg >= COMET_MIN_DEG - 1e-3, "{deg}° at {lpm} local/m");
        }
        // at the live scale the walk scale alone carries it (no floor needed)
        assert!((head_at(6.66) - COMET_R * XR_WALK_THICKNESS_SCALE).abs() < 1e-6);
        // a settled 0.1 comet would have been ~0.06°
        assert!(subtends_deg(COMET_R * XR_ROUTE_THICKNESS_SCALE, 6.66, 15.0) < 0.06);
    }

    #[test]
    fn xr_settled_tube_is_the_desktop_tube_at_the_line_factors_and_the_tail_at_the_walk_factors() {
        let r = xr_look_route();
        let desk = build_route_mesh_desktop_look(&r.pts, 1.2);
        let xr = build_route_mesh(&r.pts, 1.2);
        assert_eq!(desk.vertex, xr.vertex, "same centreline");
        assert_eq!(desk.index, xr.index, "same triangles");
        for ((d, x), uv) in desk.uv2.iter().zip(&xr.uv2).zip(&xr.uv) {
            let k = if uv[1] as usize == LAYER_TAIL {
                XR_WALK_THICKNESS_SCALE
            } else {
                XR_ROUTE_THICKNESS_SCALE
            };
            assert!((x[0] - d[0] * k).abs() < 1e-6, "radius, layer {}", uv[1]);
        }
        for ((d, x), uv) in desk.colour.iter().zip(&xr.colour).zip(&xr.uv) {
            let k = if uv[1] as usize == LAYER_TAIL {
                XR_WALK_GLOW_SCALE
            } else {
                XR_ROUTE_GLOW_SCALE
            };
            for c in 0..3 {
                assert!((x[c] - d[c] * k).abs() < 1e-6, "brightness");
            }
            assert_eq!(x[3], d[3], "alpha (layer opacity) unchanged");
        }
        let widest_line = xr
            .uv2
            .iter()
            .zip(&xr.uv)
            .filter(|(_, uv)| (uv[1] as usize) < LAYER_TAIL)
            .map(|(u, _)| u[0])
            .fold(0.0f32, f32::max);
        assert!(
            (widest_line - TUBE_R * 7.0 * XR_ROUTE_THICKNESS_SCALE).abs() < 1e-6,
            "outer sheath {widest_line}"
        );
    }

    #[test]
    fn the_drawing_in_segment_is_thick_behind_the_head_and_settles() {
        // the shader widens line layers by walk_width × walk_envelope
        assert_eq!(
            walk_width_ratio(),
            XR_WALK_THICKNESS_SCALE / XR_ROUTE_THICKNESS_SCALE
        );
        assert_eq!(walk_glow_ratio(), XR_WALK_GLOW_SCALE / XR_ROUTE_GLOW_SCALE);
        assert_eq!(walk_envelope(0.5, 0.5, 1.0), 1.0, "at the head");
        assert_eq!(walk_envelope(0.6, 0.5, 1.0), 0.0, "ahead of the head");
        assert!(
            walk_envelope(0.5 - WALK_WINDOW, 0.5, 1.0) < 1e-6,
            "window end"
        );
        let mid = walk_envelope(0.5 - WALK_WINDOW / 2.0, 0.5, 1.0);
        assert!((mid - 0.5).abs() < 1e-5, "smooth half way: {mid}");
        assert!(walk_envelope(0.45, 0.5, 0.5) < walk_envelope(0.45, 0.5, 1.0));
        // draw-in envelope: full while tracing, settles after convergence
        let n = 33;
        assert_eq!(animate(n, 0.0, 1.2, None, false).walk, 1.0);
        assert_eq!(animate(n, PATH_DUR * 0.6, 1.2, None, false).walk, 1.0);
        let settling = animate(n, PATH_DUR + WALK_SETTLE_S / 2.0, 1.2, None, false).walk;
        assert!((settling - 0.5).abs() < 1e-4, "{settling}");
        assert!(animate(n, PATH_DUR + WALK_SETTLE_S, 1.2, None, false).walk < 1e-5);
        assert_eq!(animate(n, 60.0, 1.2, None, false).walk, 0.0, "settled thin");
    }

    #[test]
    fn beads_pop_in_at_the_walk_scale_then_settle_to_the_line_scale() {
        let r = xr_look_route();
        let last = (r.pts.len() - 1) as f32;
        let knot = r.knots[1];
        let o = Some(CueOrigin {
            from: [0.0, -30.0, 40.0],
            local_per_m: 6.66,
        });
        // head just past knot 1: it is popping in, at the walk scale
        let mut st = animate(r.pts.len(), 1.0, 1.2, None, false);
        st.head = knot as f32 + 0.5;
        st.head_u = st.head / last;
        let desk = bead_buffer_desktop_look(&r, &st, 0.0, o, None, None);
        let xr = bead_buffer(&r, &st, 0.0, o, None, None);
        let e = walk_envelope(knot as f32 / last, st.head_u, st.walk);
        assert!(e > 0.9, "{e}");
        let k = XR_ROUTE_THICKNESS_SCALE + (XR_WALK_THICKNESS_SCALE - XR_ROUTE_THICKNESS_SCALE) * e;
        let b = 2 * STRIDE; // knot 1 bead
        assert!((xr[b] - desk[b] * k).abs() < 1e-6, "bead size");
        let g = XR_ROUTE_GLOW_SCALE + (XR_WALK_GLOW_SCALE - XR_ROUTE_GLOW_SCALE) * e;
        assert!(
            (xr[b + 12] - desk[b + 12] * g).abs() < 1e-5,
            "bead brightness"
        );
        // converged and settled: every bead at the line scale
        let st = animate(r.pts.len(), 60.0, 1.2, None, false);
        let desk = bead_buffer_desktop_look(&r, &st, 0.0, o, None, None);
        let xr = bead_buffer(&r, &st, 0.0, o, None, None);
        for i in 0..2 * r.knots.len() {
            let b = i * STRIDE;
            assert!((xr[b] - desk[b] * XR_ROUTE_THICKNESS_SCALE).abs() < 1e-6);
            assert!((xr[b + 12] - desk[b + 12] * XR_ROUTE_GLOW_SCALE).abs() < 1e-6);
        }
    }

    #[test]
    fn xr_bead_buffer_keeps_positions_alpha_count_and_thin_cue_dots() {
        let r = xr_look_route();
        let st = animate(r.pts.len(), 1.0, 1.2, None, false);
        let o = Some(CueOrigin {
            from: [0.0, -30.0, 40.0],
            local_per_m: 5.0,
        });
        let cue = cue_at(1.5, false);
        assert!(cue.is_some());
        let desk = bead_buffer_desktop_look(&r, &st, 0.0, o, cue, None);
        let xr = bead_buffer(&r, &st, 0.0, o, cue, None);
        assert_eq!(
            desk.len(),
            xr.len(),
            "instance count (triangle budget) unchanged"
        );
        for (d, x) in desk.chunks(STRIDE).zip(xr.chunks(STRIDE)) {
            assert_eq!([x[3], x[7], x[11]], [d[3], d[7], d[11]], "position");
            assert_eq!(x[15], d[15], "alpha");
        }
        let dots = (2 * r.knots.len() + 2) * STRIDE;
        for (d, x) in desk[dots..].chunks(STRIDE).zip(xr[dots..].chunks(STRIDE)) {
            assert!(
                (x[0] - d[0] * XR_ROUTE_THICKNESS_SCALE).abs() < 1e-6,
                "guide dots stay lines"
            );
            assert!((x[12] - d[12] * XR_ROUTE_GLOW_SCALE).abs() < 1e-6);
        }
        // comet head and glow at the walk factors (no floor at 5 local/m)
        let c = 2 * r.knots.len() * STRIDE;
        assert!((xr[c] - desk[c] * XR_WALK_THICKNESS_SCALE).abs() < 1e-6);
        assert!((xr[c + STRIDE] - desk[c + STRIDE] * XR_WALK_THICKNESS_SCALE).abs() < 1e-6);
        assert!((xr[c + 12] - desk[c + 12] * XR_WALK_GLOW_SCALE).abs() < 1e-6);
    }

    #[test]
    fn reduced_motion_shows_a_static_thin_route() {
        let r = xr_look_route();
        let st = animate(r.pts.len(), 0.2, 1.2, None, true);
        assert_eq!(st.path_t, 1.0, "drawn at once");
        assert_eq!(st.comet, None, "no comet");
        assert_eq!(st.walk, 0.0, "no drawing-in segment");
        assert_eq!(st.pulse, None);
        let desk = bead_buffer_desktop_look(&r, &st, 0.0, None, None, None);
        let xr = bead_buffer(&r, &st, 0.0, None, None, None);
        for i in 0..2 * r.knots.len() {
            let b = i * STRIDE;
            assert!((xr[b] - desk[b] * XR_ROUTE_THICKNESS_SCALE).abs() < 1e-6);
        }
        let c = 2 * r.knots.len() * STRIDE;
        assert!(xr[c] <= 1e-4, "comet head hidden: {}", xr[c]);
    }

    #[test]
    fn rings_and_marks_keep_the_desktop_size() {
        // hit marks are not lines: they keep their size so every hit stays findable
        let r = xr_look_route();
        let st = animate(r.pts.len(), 3.5, 1.2, None, false);
        let rings = ring_buffer(&r, &st, &[[5.0, 0.0, 0.0]], &[[6.0, 0.0, 0.0]], 0.0, None);
        assert_eq!(rings[STRIDE], RING_R);
        assert_eq!(rings[3 * STRIDE], MARK_R * 1.25);
        assert_eq!(rings[4 * STRIDE], GHOST_R);
    }

    // ── maths ──

    #[test]
    fn gradient_runs_root_white_tip() {
        assert_eq!(route_gradient(0.0), hex_rgb(ROUTE_ROOT));
        assert!(
            route_gradient(GRADIENT_MID)
                .iter()
                .all(|c| (c - 1.0).abs() < 1e-6),
            "white core"
        );
        assert!(route_gradient(1.0)
            .iter()
            .zip(hex_rgb(ROUTE_TIP))
            .all(|(a, b)| (a - b).abs() < 1e-6));
        assert_eq!(route_gradient(-3.0), hex_rgb(ROUTE_ROOT));
    }

    #[test]
    fn bead_pops_past_its_knot() {
        assert_eq!(bead_scale(0.0, 20.0), 0.0);
        assert!((bead_scale(20.0, 20.0) - 1.0).abs() < 1e-6);
        assert!(bead_scale(15.0, 20.0) > 1.0, "overshoot on the way in");
    }

    #[test]
    fn route_samples_share_endpoints_and_hit_the_rows() {
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        let r = sample_route(&[0, 1, 2], &pos, 4);
        assert_eq!(r.pts.len(), 9);
        assert_eq!(r.knots, vec![0, 4, 8]);
        assert_eq!(r.pts[0], [0.0, 0.0, 0.0]);
        assert_eq!(r.pts[4], [10.0, 0.0, 0.0]);
        assert_eq!(r.pts[8], [10.0, 10.0, 0.0]);
        // edges bow upward (space-view lift)
        assert!(r.pts[2][1] > 0.0);
    }

    #[test]
    fn route_with_missing_rows_sits_on_the_parent() {
        let pos = [1.0, 2.0, 3.0];
        let r = sample_route(&[0, 99], &pos, 2);
        assert_eq!(r.pts, vec![[1.0, 2.0, 3.0]; 3]);
        assert!(sample_route(&[0], &pos, 2).pts.is_empty());
    }

    #[test]
    fn long_routes_stay_within_the_ring_cap() {
        // up to seven hops keep the desktop's 16 samples; longer routes share the cap
        assert_eq!(samples_per_hop(2), ROUTE_SAMPLES);
        assert_eq!(samples_per_hop(5), ROUTE_SAMPLES);
        assert_eq!(samples_per_hop(8), ROUTE_SAMPLES);
        assert_eq!(
            samples_per_hop(13),
            10,
            "a 12-hop route keeps smooth curves"
        );
        for rows in [2usize, 10, 21, 40, 50, MAX_PATH] {
            let total = (rows - 1) * samples_per_hop(rows) + 1;
            assert!(total <= ROUTE_RING_CAP, "{rows} rows → {total} samples");
        }
        assert!(route_triangles(ROUTE_RING_CAP) <= 7_200);
    }

    #[test]
    fn longest_route_fits_its_triangle_budget() {
        assert_eq!(BEAD_TRIANGLES, 1, "beads are one-triangle discs");
        let w = route_worst_triangles();
        // every real route length costs what the formula says, and the worst is reached
        let pos: Vec<f32> = (0..(MAX_PATH + MAX_SIDECAR) * 3)
            .map(|i| (i % 97) as f32)
            .collect();
        let mut max_seen = 0;
        for rows in 2..=MAX_PATH {
            let mut r = ActiveRoute::default();
            r.set(
                RouteFrame {
                    snapshot_id: "s".into(),
                    seq: 1,
                    sent_at: 0.0,
                    path: (0..rows as u32).collect(),
                    sidecar: (MAX_PATH as u32..(MAX_PATH + MAX_SIDECAR) as u32).collect(),
                    query: String::new(),
                    stats: None,
                    source: RouteSource::Relay,
                    origin: None,
                    hit_points: Vec::new(),
                    hit_sampled: Vec::new(),
                },
                &pos,
            );
            let got = route_total_triangles(&r);
            assert_eq!(got, route_triangles_for(rows, MAX_SIDECAR), "{rows} rows");
            max_seen = max_seen.max(got);
        }
        assert_eq!(max_seen, w, "worst case is exact, not padded");
    }

    #[test]
    fn ring_cap_trades_curve_detail_for_budget() {
        let (rows, side) = (13, 5);
        let full = route_triangles_for(rows, side);
        let min = route_triangles_at(rows, side, 0);
        assert!(min < full);
        assert_eq!(ring_cap_for_budget(rows, side, full), ROUTE_RING_CAP);
        assert_eq!(
            route_triangles_at(rows, side, ring_cap_for_budget(rows, side, min)),
            min
        );
        assert_eq!(
            ring_cap_for_budget(rows, side, 0),
            rows,
            "nothing fits: minimum detail"
        );
        let mut last = 0;
        for tris in (min..=full).step_by(97) {
            let cap = ring_cap_for_budget(rows, side, tris);
            let got = route_triangles_at(rows, side, cap);
            assert!(got <= tris, "{tris}: {got}");
            assert!(got >= last, "monotone");
            last = got;
        }
        assert_eq!(samples_per_hop_within(rows, 0), 1);
        assert_eq!(samples_per_hop_within(rows, 61), 5);
    }

    #[test]
    fn set_ring_cap_resamples_and_keeps_the_clock() {
        let pos: Vec<f32> = (0..13 * 3).map(|i| (i * 7 % 23) as f32).collect();
        let mut r = ActiveRoute::default();
        r.set(
            RouteFrame {
                snapshot_id: "s".into(),
                seq: 1,
                sent_at: 0.0,
                path: (0..13).collect(),
                sidecar: vec![],
                query: String::new(),
                stats: None,
                source: RouteSource::Relay,
                origin: None,
                hit_points: Vec::new(),
                hit_sampled: Vec::new(),
            },
            &pos,
        );
        assert_eq!(r.samples.pts.len(), 12 * 10 + 1);
        r.el = 1.5;
        assert!(r.set_ring_cap(13, &pos), "fewer samples per hop");
        assert_eq!(r.samples.pts.len(), 13);
        assert_eq!(r.samples.knots.len(), 13, "every path node is still a knot");
        assert_eq!(r.el, 1.5);
        assert!(
            !r.set_ring_cap(14, &pos),
            "same samples per hop: no rebuild"
        );
        // a later route keeps the cap until the budget lifts it
        r.clear();
        r.set(
            RouteFrame {
                snapshot_id: "s".into(),
                seq: 2,
                sent_at: 1.0,
                path: (0..13).collect(),
                sidecar: vec![],
                query: String::new(),
                stats: None,
                source: RouteSource::Relay,
                origin: None,
                hit_points: Vec::new(),
                hit_sampled: Vec::new(),
            },
            &pos,
        );
        assert_eq!(r.samples.pts.len(), 13);
        assert!(r.set_ring_cap(ROUTE_RING_CAP, &pos));
        assert_eq!(r.samples.pts.len(), 121);
    }

    #[test]
    fn total_counts_tube_beads_and_rings() {
        let pos = vec![0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        let mut r = ActiveRoute::default();
        assert_eq!(route_total_triangles(&r), 0, "no route, no cost");
        r.set(
            RouteFrame {
                snapshot_id: "s".into(),
                seq: 1,
                sent_at: 0.0,
                path: vec![0, 1, 2],
                sidecar: vec![1],
                query: String::new(),
                stats: None,
                source: RouteSource::Relay,
                origin: None,
                hit_points: Vec::new(),
                hit_sampled: Vec::new(),
            },
            &pos,
        );
        let tube = route_triangles(r.samples.pts.len());
        let beads = (2 * r.samples.knots.len() + 2 + CUE_DOTS) * BEAD_TRIANGLES;
        let rings = (3 + 1) * BEAD_TRIANGLES;
        assert_eq!(route_total_triangles(&r), tube + beads + rings);
        let st = animate(r.samples.pts.len(), 1.0, 1.0, None, false);
        assert_eq!(
            bead_buffer(&r.samples, &st, 0.0, None, None, None).len() / STRIDE,
            2 * r.samples.knots.len() + 2 + CUE_DOTS
        );
        assert_eq!(
            ring_buffer(&r.samples, &st, &r.sidecar_pts, &r.ghost_pts, 1.0, None).len() / STRIDE,
            4
        );
    }

    #[test]
    fn transport_frames_are_orthonormal_and_do_not_twist() {
        let pts: Vec<Vec3> = (0..50)
            .map(|i| {
                let a = i as f32 * 0.1;
                [a.cos() * 10.0, i as f32 * 0.2, a.sin() * 10.0]
            })
            .collect();
        let fr = transport_frames(&pts);
        for (i, (n, b)) in fr.iter().enumerate() {
            assert!((dot(*n, *n) - 1.0).abs() < 1e-4, "unit normal at {i}");
            assert!((dot(*b, *b) - 1.0).abs() < 1e-4);
            assert!(dot(*n, *b).abs() < 1e-4);
            if i > 0 {
                assert!(
                    dot(fr[i - 1].0, *n) > 0.9,
                    "no flip between {i} and its predecessor"
                );
            }
        }
        // a straight vertical line (tangent parallel to the default seed)
        let fr = transport_frames(&[[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]]);
        assert!((dot(fr[0].0, fr[0].0) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn route_mesh_has_five_layers_and_valid_indices() {
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        let r = sample_route(&[0, 1, 2], &pos, 16);
        let m = build_route_mesh(&r.pts, 1.2);
        let per_layer = r.pts.len() * RADIAL;
        assert_eq!(m.vertex.len(), per_layer * LAYERS);
        assert_eq!(m.triangles(), route_triangles(r.pts.len()));
        assert!(m
            .index
            .iter()
            .all(|&i| i >= 0 && (i as usize) < m.vertex.len()));
        for l in 0..LAYERS {
            assert_eq!(m.uv[l * per_layer][1], l as f32);
        }
        // body gradient: root blue at the start, tip orange at the end
        let body0 = m.colour[LAYER_BODY * per_layer];
        let body_end = m.colour[LAYER_BODY * per_layer + per_layer - 1];
        assert!(body0[2] > body0[0], "root is blue");
        assert!(body_end[0] > body_end[2], "tip is orange");
        // ring directions are unit length and vertices sit on the centreline
        assert!(m.normal.iter().all(|n| (dot(*n, *n) - 1.0).abs() < 1e-3));
        assert_eq!(m.vertex[0], r.pts[0]);
        assert!(build_route_mesh(&r.pts[..1], 1.0).vertex.is_empty());
    }

    #[test]
    fn animation_traces_then_loops_and_pulses() {
        let st = animate(101, 0.0, 1.2, None, false);
        assert_eq!(st.path_t, 0.0);
        assert_eq!(st.head, 0.0);
        assert!(!st.answer);
        let st = animate(101, PATH_DUR / 2.0, 1.2, None, false);
        assert!((st.head - 50.0).abs() < 1e-3);
        assert_eq!(st.comet, Some(st.head));
        let st = animate(101, PATH_DUR + 0.45, 1.2, None, false);
        assert!(st.answer);
        assert_eq!(st.head_u, 1.0);
        assert_eq!(st.comet_size, 0.7);
        assert!((st.pulse.unwrap() - ((PATH_DUR + 0.45) / PULSE_PERIOD_S) % 1.0).abs() < 1e-5);
    }

    #[test]
    fn beat_locks_the_pulse_and_lifts_the_glow() {
        let st = animate(101, 10.0, 1.0, Some((0.25, 1.0)), false);
        assert_eq!(st.pulse, Some(0.25));
        assert!((st.glow - 1.2).abs() < 1e-6);
    }

    #[test]
    fn reduced_motion_shows_a_still_converged_route() {
        let st = animate(101, 0.0, 1.0, Some((0.5, 1.0)), true);
        assert_eq!(st.path_t, 1.0);
        assert!(st.answer);
        assert_eq!(st.comet, None);
        assert_eq!(st.pulse, None);
        assert_eq!(st.glow, 1.0, "beat ignored under reduced motion");
    }

    #[test]
    fn instance_buffers_have_fixed_counts() {
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        let r = sample_route(&[0, 1, 2], &pos, 16);
        let st = animate(r.pts.len(), 1.0, 1.2, None, false);
        let b = bead_buffer(&r, &st, 0.0, None, None, None);
        assert_eq!(b.len(), (r.knots.len() * 2 + 2 + CUE_DOTS) * STRIDE);
        assert!(b[0] < 1e-4, "root bead hidden");
        let rings = ring_buffer(&r, &st, &[[1.0, 1.0, 1.0]], &[], 1.0, None);
        assert_eq!(rings.len(), 4 * STRIDE);
        assert!(rings[STRIDE] < 1e-4, "answer ring hidden mid-trace");
        let st = animate(r.pts.len(), 10.0, 1.2, None, false);
        let rings = ring_buffer(&r, &st, &[], &[], 1.0, None);
        assert_eq!(rings[STRIDE], RING_R);
        assert_eq!(
            [rings[STRIDE + 3], rings[STRIDE + 7], rings[STRIDE + 11]],
            [10.0, 10.0, 0.0]
        );
    }

    #[test]
    fn active_route_keeps_path_and_sidecar_rows_lit() {
        let mut a = ActiveRoute::default();
        let mut f = frame("s", 1, 1.0, &[0, 1]);
        f.sidecar = vec![1, 7];
        a.set(f, &[0.0; 6]);
        assert_eq!(a.keep_rows(), vec![0, 1, 1, 7]);
        assert_eq!(a.sidecar_pts.len(), 1, "row 7 is out of range");
        a.clear();
        assert!(a.keep_rows().is_empty());
    }

    // ── xr-parity (2026-10-07): repeat frames, framing cue, stats, relay fields ──

    #[test]
    fn a_repeated_route_does_not_replay_the_trace_or_the_cue() {
        let pos: Vec<f32> = (0..6 * 3).map(|i| (i * 5 % 17) as f32).collect();
        let mut a = ActiveRoute::default();
        assert!(
            a.set(frame("s", 1, 1.0, &[0, 3, 5]), &pos),
            "first arrival is new"
        );
        for _ in 0..50 {
            a.advance(0.1);
        }
        let el = a.el;
        assert!(a.cue(false).is_none(), "cue over after CUE_SECONDS");
        let mut rep = frame("s", 2, 11.0, &[0, 3, 5]);
        rep.sidecar = vec![4];
        assert!(
            !a.set(rep, &pos),
            "the desktop's 10 s repeat is not a new route"
        );
        assert_eq!(a.el, el, "trace clock kept");
        assert!(a.cue(false).is_none(), "cue not re-fired");
        assert_eq!(a.keep_rows(), vec![0, 3, 5, 4], "marks refreshed");
        assert!(
            a.set(frame("s", 3, 12.0, &[0, 2]), &pos),
            "a different path is new"
        );
        assert_eq!(a.el, 0.0);
        assert!(a.cue(false).is_some());
        assert!(
            a.set(frame("t", 4, 13.0, &[0, 2]), &pos),
            "same path, other snapshot is new"
        );
    }

    #[test]
    fn a_headset_query_always_replays_the_walk_even_on_the_same_hits() {
        // presets and typed queries are operator actions, not the desktop's
        // 10 s repeat: the same answer twice must walk twice
        let pos: Vec<f32> = (0..6 * 3).map(|i| (i * 5 % 17) as f32).collect();
        let local = |seq: u64, sent: f64| {
            let mut f = frame("s", seq, sent, &[0, 3, 5]);
            f.source = RouteSource::SidecarTopK;
            f.origin = Some([1.0, 2.0, 3.0]);
            f
        };
        let mut a = ActiveRoute::default();
        assert!(a.set(local(1, 1.0), &pos));
        for _ in 0..50 {
            a.advance(0.1);
        }
        assert!(a.set(local(2, 2.0), &pos), "same preset again walks again");
        assert_eq!(a.el, 0.0, "trace clock restarted");
        assert!(a.cue(false).is_some(), "cue fires again");
        // a relay of the same path after a local route is a different route
        for _ in 0..50 {
            a.advance(0.1);
        }
        let mut relay = frame("s", 3, 3.0, &[0, 3, 5]);
        relay.origin = Some([1.0, 2.0, 3.0]);
        assert!(a.set(relay.clone(), &pos), "source changed: walks");
        relay.seq = 4;
        relay.sent_at = 13.0;
        assert!(!a.set(relay, &pos), "the desktop's repeat still does not");
    }

    #[test]
    fn cue_fades_in_holds_and_fades_out() {
        assert_eq!(cue_at(-0.1, false), None);
        assert_eq!(cue_at(0.0, false).unwrap().alpha, 0.0);
        assert!((cue_at(CUE_FADE_IN_S / 2.0, false).unwrap().alpha - 0.5).abs() < 1e-5);
        assert_eq!(cue_at(2.0, false).unwrap().alpha, 1.0);
        assert!(
            (cue_at(CUE_SECONDS - CUE_FADE_OUT_S / 2.0, false)
                .unwrap()
                .alpha
                - 0.5)
                .abs()
                < 1e-4
        );
        assert_eq!(cue_at(CUE_SECONDS, false), None);
        const {
            assert!(
                CUE_SECONDS > PATH_DUR,
                "the cue outlasts the trace, so the answer is lit while it shows"
            )
        };
    }

    #[test]
    fn reduced_motion_cue_holds_still_and_never_grows_the_ring() {
        let c = cue_at(2.0, true).unwrap();
        assert_eq!(c.march, None, "no travelling wave");
        assert!(!c.grow);
        // dots are identical from frame to frame under reduced motion
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 0.0];
        let r = sample_route(&[0, 1, 2], &pos, 16);
        let st = animate(r.pts.len(), 0.0, 1.2, None, true);
        let o = Some(CueOrigin {
            from: [0.0, -30.0, 40.0],
            local_per_m: 5.0,
        });
        let a = bead_buffer(&r, &st, 0.0, o, cue_at(1.5, true), None);
        let b = bead_buffer(&r, &st, 0.0, o, cue_at(2.5, true), None);
        let dots = (r.knots.len() * 2 + 2) * STRIDE;
        assert_eq!(a[dots..], b[dots..], "steady dots");
        // the answer ring brightens but keeps its size
        let rings = ring_buffer(&r, &st, &[], &[], 1.0, Some(c));
        assert_eq!(rings[STRIDE], RING_R, "no growth");
        let plain = ring_buffer(&r, &st, &[], &[], 1.0, None);
        assert!(
            rings[STRIDE + 12] > plain[STRIDE + 12] * 2.0,
            "brighter: {} vs {}",
            rings[STRIDE + 12],
            plain[STRIDE + 12]
        );
        // with motion allowed it grows too
        let moving = ring_buffer(&r, &st, &[], &[], 1.0, cue_at(2.0, false));
        assert!((moving[STRIDE] - RING_R * (1.0 + ANSWER_HIGHLIGHT_GROW)).abs() < 1e-4);
    }

    #[test]
    fn cue_dots_run_from_the_controller_towards_the_answer() {
        let pos = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 40.0, 0.0, 0.0];
        let r = sample_route(&[0, 1, 2], &pos, 16);
        let st = animate(r.pts.len(), 10.0, 1.2, None, false);
        let from = [40.0, 0.0, 100.0];
        let lpm = 20.0; // the cloud is 1/20 m per unit in the world
        let b = bead_buffer(
            &r,
            &st,
            0.0,
            Some(CueOrigin {
                from,
                local_per_m: lpm,
            }),
            cue_at(2.0, false),
            None,
        );
        let dots = &b[(r.knots.len() * 2 + 2) * STRIDE..];
        assert_eq!(dots.len(), CUE_DOTS * STRIDE);
        let mut prev_d = f32::INFINITY;
        for i in 0..CUE_DOTS {
            let o = i * STRIDE;
            let p = [dots[o + 3], dots[o + 7], dots[o + 11]];
            assert!(p[0] == 40.0 && p[1] == 0.0, "on the line: {p:?}");
            let d = p[2]; // distance to the answer along z
            assert!(d < prev_d, "ordered towards the answer");
            assert!(d > RING_R, "stops short of the answer ring");
            assert!(
                100.0 - d >= CUE_START_M * lpm - 1e-3,
                "gap in front of the controller"
            );
            prev_d = d;
            assert!(dots[o] > 0.0 && dots[o + 15] > 0.99, "visible");
        }
        assert!(
            dots[0] < dots[(CUE_DOTS - 1) * STRIDE],
            "dots grow towards the answer"
        );
        let near = CUE_DOT_M * lpm;
        let far = (3.0 * near).max(CUE_FAR_DOT_OF_RING * RING_R);
        let t0 = 0.5 / CUE_DOTS as f32;
        assert!(
            (dots[0] - XR_ROUTE_THICKNESS_SCALE * (near + (far - near) * t0)).abs() < 1e-4,
            "world size in metres near the hand, at the headset's line factor"
        );
        let tn = (CUE_DOTS as f32 - 0.5) / CUE_DOTS as f32;
        assert!(
            (dots[(CUE_DOTS - 1) * STRIDE] - XR_ROUTE_THICKNESS_SCALE * (near + (far - near) * tn))
                .abs()
                < 1e-4,
            "the far end grows to half the answer ring (×10 cloud) or 3×, whichever is larger"
        );
        // no cue / no origin / controller inside the ring: hidden, count unchanged
        for (o, c) in [
            (
                Some(CueOrigin {
                    from,
                    local_per_m: lpm,
                }),
                None,
            ),
            (None, cue_at(2.0, false)),
            (
                Some(CueOrigin {
                    from: [40.0, 0.0, 1.0],
                    local_per_m: lpm,
                }),
                cue_at(2.0, false),
            ),
        ] {
            let h = bead_buffer(&r, &st, 0.0, o, c, None);
            assert_eq!(h.len(), b.len());
            let hd = &h[(r.knots.len() * 2 + 2) * STRIDE..];
            assert!((0..CUE_DOTS).all(|i| hd[i * STRIDE] < 1e-4), "hidden");
        }
    }

    #[test]
    fn cue_dots_are_in_the_route_budget() {
        // the dots are counted by bead_instances, so frame_budget and the
        // benchmark see them; 12 triangles, no extra draw call
        assert_eq!(bead_instances(3) - (2 * 3 + 2), CUE_DOTS);
        assert_eq!(CUE_DOTS * BEAD_TRIANGLES, 12);
    }

    #[test]
    fn sidecar_stats_follow_the_desktop_accounting() {
        let j = r#"{"type":"memoryRoute","snapshotId":"s","path":[1,2],"sidecar":[2,9,4],"sidecarTotal":5,"sidecarAgree":2}"#;
        let f = parse_route(j).unwrap();
        assert_eq!(
            f.stats,
            Some(SidecarStats {
                total: 5,
                in_sample: 3,
                agree: 2
            })
        );
        assert_eq!(
            agreement_line(Some(&f)),
            "Route: 3 of 5 sidecar hits are in the sample · 2 of 3 sampled agree with the local top-k"
        );
        let one = SidecarStats {
            total: 1,
            in_sample: 1,
            agree: 1,
        };
        assert_eq!(one.coverage_text(), "1 of 1 sidecar hit is in the sample");
        let none = SidecarStats {
            total: 4,
            in_sample: 0,
            agree: 0,
        };
        assert_eq!(
            none.agreement_text(),
            "no sampled hit to compare with the local top-k",
            "never 0/0"
        );
        // inconsistent or missing counts drop the stats, never the frame
        for bad in [
            r#""sidecarTotal":2,"sidecarAgree":1"#, // total < in_sample
            r#""sidecarTotal":5,"sidecarAgree":4"#, // agree > in_sample
            r#""sidecarTotal":-1,"sidecarAgree":1"#,
            r#""sidecarTotal":"5","sidecarAgree":1"#,
            r#""sidecarTotal":5"#,
        ] {
            let j = format!(
                r#"{{"type":"memoryRoute","snapshotId":"s","path":[1,2],"sidecar":[2,9,4],{bad}}}"#
            );
            let f = parse_route(&j).unwrap_or_else(|e| panic!("{bad}: {e}"));
            assert_eq!(f.stats, None, "{bad}");
            assert_eq!(
                agreement_line(Some(&f)),
                "Route: 3 sampled sidecar hits marked (agreement not relayed)"
            );
        }
        assert_eq!(agreement_line(None), "");
        assert_eq!(
            agreement_line(Some(&frame("s", 1, 1.0, &[]))),
            "",
            "cleared route: no line"
        );
    }

    /// Task 5: the desktop relay's frame shape is pinned to the headset
    /// parser, and the sidecar's `method` (with `tookMs` and the hit objects)
    /// stays in the HTTP query response, out of the relay frame.
    #[test]
    fn desktop_relay_frame_fields_are_the_parsed_ones() {
        let src = ts_source("client/src/features/visualisation/memoryCloud/xrRelay.ts");
        let start = src
            .find("export interface MemoryRouteFrame {")
            .expect("MemoryRouteFrame");
        let body = &src[start..];
        let body = &body[body.find('{').unwrap() + 1..body.find("\n}").expect("interface end")];
        let mut fields: Vec<String> = body
            .lines()
            .map(str::trim)
            .filter(|l| {
                !l.starts_with("/**")
                    && !l.starts_with('*')
                    && !l.starts_with("//")
                    && l.contains(':')
            })
            .map(|l| l[..l.find(':').unwrap()].trim_end_matches('?').to_string())
            .collect();
        fields.sort();
        let mut want: Vec<String> = WIRE_FIELDS.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(fields, want, "xrRelay.ts MemoryRouteFrame vs WIRE_FIELDS");
        assert!(!fields
            .iter()
            .any(|f| f == "method" || f == "tookMs" || f == "results"));

        let types = ts_source("client/src/features/visualisation/memoryCloud/types.ts");
        let resp = &types[types
            .find("export interface MemoryCloudQueryResponse")
            .expect("response type")..];
        let resp = &resp[..resp.find("\n}").unwrap()];
        assert!(
            resp.contains("method: MemoryCloudSearchMethod;"),
            "method lives in the HTTP response"
        );
        assert!(resp.contains("tookMs: number;"));

        // a frame exactly as the desktop builds it and the server re-serialises
        // it (extra serverTime) parses; so does one from a desktop without stats
        let relayed = r#"{"type":"memoryRoute","snapshotId":"snap-7","seq":3,"sentAt":1760000000000,"path":[12,4,9],"sidecar":[9,30],"query":"auth flow","sidecarTotal":8,"sidecarAgree":1,"serverTime":1760000000050}"#;
        let f = parse_route(relayed).unwrap();
        assert_eq!(
            f.stats,
            Some(SidecarStats {
                total: 8,
                in_sample: 2,
                agree: 1
            })
        );
        let older = r#"{"type":"memoryRoute","snapshotId":"snap-7","seq":3,"sentAt":1,"path":[12,4,9],"sidecar":[9],"query":"q","serverTime":2}"#;
        assert_eq!(parse_route(older).unwrap().stats, None);
        // and a frame carrying the HTTP response's sidecar object is not ours
        let wrong = r#"{"type":"memoryRoute","snapshotId":"s","path":[1,2],"sidecar":{"method":"hnsw","tookMs":3,"results":[]}}"#;
        assert!(parse_route(wrong).is_err(), "sidecar must be the row list");
    }

    #[test]
    fn a_selection_mark_draws_above_the_route_and_below_the_overlay() {
        // A depth-ignoring route over a selected node is a conflicting depth cue
        // in the headset: its mark sits strictly between route and overlay.
        // the 10 < 15 < 20 ordering is a compile-time assertion beside the constants
        let read = |rel: &str| {
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
                .unwrap()
        };
        assert!(
            read("../scripts/graph_scene.gd").contains(&format!(
                "const HELD_RENDER_PRIORITY := {HELD_RENDER_PRIORITY}"
            )),
            "graph_scene.gd selection-mark priority matches"
        );
        assert!(
            read("../scripts/radial_menu.gd").contains(&format!(
                "const OVERLAY_RENDER_PRIORITY := {OVERLAY_RENDER_PRIORITY}"
            )),
            "radial menu sits with the HUD above the route"
        );
    }

    #[test]
    fn a_ring_is_told_from_a_bead_as_the_shader_has_it() {
        let mut buf = vec![0.5; 2 * STRIDE];
        mark_as_rings(&mut buf);
        assert_eq!((buf[STRIDE - 1], buf[2 * STRIDE - 1]), (2.5, 2.5));
        assert_eq!(buf.iter().filter(|v| **v != 0.5).count(), 2);
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../materials/memory_bead.gdshader"
        );
        let shader = std::fs::read_to_string(path).unwrap();
        assert!(shader.contains(&format!("const float RING = {RING_ALPHA:.1};")));
    }

    #[test]
    fn route_draws_above_the_scene_and_below_the_overlay() {
        const {
            assert!(
                ROUTE_RENDER_PRIORITY > 1,
                "after edges (0) and halos/beams (1)"
            )
        };
        const {
            assert!(
                OVERLAY_RENDER_PRIORITY > ROUTE_RENDER_PRIORITY,
                "HUD and hover label above the route"
            )
        };
        const {
            assert!(
                OVERLAY_RENDER_PRIORITY <= 127,
                "Godot's render_priority range"
            )
        };
        for shader in ["memory_route", "memory_bead"] {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../materials/{shader}.gdshader"));
            let src = std::fs::read_to_string(&p).unwrap();
            let mode = src.lines().find(|l| l.starts_with("render_mode")).unwrap();
            assert!(
                mode.contains("depth_test_disabled"),
                "{shader}: drawn over the glass nodes"
            );
            assert!(
                mode.contains("depth_draw_never"),
                "{shader}: writes no depth"
            );
            assert!(
                mode.contains("blend_add"),
                "{shader}: additive, order-independent among itself"
            );
        }
        let hud = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/hud.gd"),
        )
        .unwrap();
        assert!(
            hud.contains(&format!(
                "const OVERLAY_RENDER_PRIORITY := {OVERLAY_RENDER_PRIORITY}"
            )),
            "hud.gd panel priority matches"
        );
    }
}
