/**
 * What the desktop camera auto-fit frames (ADR-2135, scoped by ADR-2180).
 *
 * ADR-2180: the fit has three scopes, `visualisation.graphView.fitTarget`:
 *   - 'knowledge' (the default): the knowledge body alone, from the robust
 *     (5th–95th percentile) bounds of the rows nearest the knowledge vertex.
 *     The ontology body and the memory cloud never move the frame;
 *   - 'graphs': both graph bodies, the cloud left out;
 *   - 'scene': the ADR-2135 behaviour described below, cloud included.
 *
 * The layout is always separated: the graph broadcast spans the knowledge and
 * ontology vertices, and the memory cloud, ten graphs wide, sits behind them
 * on the memory vertex's ray, so a graph-only fit leaves the cloud out of the
 * frame. The fit frames the sphere enclosing all three bodies: each graph is
 * one graph's folded extent (`graphBoundsFor`) placed at its vertex, and the
 * cloud is where and as large as `cloudPlacement` puts it.
 *
 * Besides the first-data fit and explicit requests, the camera refits once
 * when the cloud's framing input settles (`createSettleTrigger` on
 * `cloudFitKey`): the cloud turning on, a new snapshot, or a new radiusInGraphs.
 */

import { HIGHLIGHT_FILTERED_OUT } from '../state/highlightMask';
import { robustBounds, type RobustBounds } from '../../../utils/robustBounds';
import { separatedFrame, place, Vertex, isMerged, nearestGraphVertex, unplace, type Vec3 } from '../triLayout';
import { cloudPlacement, graphBoundsFor } from '../../visualisation/memoryCloud/cloudFrame';

/** quiet time after the cloud's framing input changes before the camera refits */
export const CLOUD_SETTLE_MS = 900;

export interface CloudFitInput {
  /** the cloud's own robust bounds (cloud-local), from its snapshot */
  bounds: RobustBounds;
  /** `embeddingCloud.radiusInGraphs` */
  radiusInGraphs: number;
}

interface Sphere {
  c: Vec3;
  r: number;
}

/** smallest-box-centred sphere enclosing every sphere */
function enclose(spheres: Sphere[]): RobustBounds {
  const lo: Vec3 = [Infinity, Infinity, Infinity];
  const hi: Vec3 = [-Infinity, -Infinity, -Infinity];
  for (const s of spheres) {
    for (let k = 0; k < 3; k++) {
      lo[k] = Math.min(lo[k], s.c[k] - s.r);
      hi[k] = Math.max(hi[k], s.c[k] + s.r);
    }
  }
  const centre: [number, number, number] = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2];
  let radius = 1;
  for (const s of spheres) {
    radius = Math.max(radius, Math.hypot(s.c[0] - centre[0], s.c[1] - centre[1], s.c[2] - centre[2]) + s.r);
  }
  return { centre, radius };
}

/** ADR-2180 fit scope (`visualisation.graphView.fitTarget`). */
export type FitTarget = 'knowledge' | 'graphs' | 'scene';

export const DEFAULT_FIT_TARGET: FitTarget = 'knowledge';

/** Normalise a stored or requested scope; anything unknown is the default. */
export function normaliseFitTarget(value: unknown): FitTarget {
  return value === 'graphs' || value === 'scene' || value === 'knowledge' ? value : DEFAULT_FIT_TARGET;
}

/** What one fit may frame: a stored scope, or for this once the nodes that pass the active filters. */
export type FitRequestTarget = FitTarget | 'matches';

/** Positions of the nodes no filter greys out; null where no filter is active or nothing passes. */
export function matchPoints(positions: ArrayLike<number>, count: number, mask: Uint8Array): Float32Array | null {
  const out: number[] = [];
  let filtered = false;
  for (let i = 0; i < count && i < mask.length; i++) {
    if (mask[i] & HIGHLIGHT_FILTERED_OUT) { filtered = true; continue; }
    const x = positions[i * 3], y = positions[i * 3 + 1], z = positions[i * 3 + 2];
    if (Number.isFinite(x + y + z)) out.push(x, y, z);
  }
  return filtered && out.length ? new Float32Array(out) : null;
}

/** Whether the memory cloud joins the frame under this scope (ADR-2180 D2/D3). */
export function fitIncludesCloud(target: FitRequestTarget): boolean {
  return target === 'scene';
}

/**
 * The knowledge body keeps the frame while it holds at least this share of the
 * rows. Below it the graph is in the other body (the live corpus is all
 * ontology nodes), and framing the knowledge vertex would frame empty space.
 */
export const FOCUS_MIN_SHARE = 0.1;

/** The graph body the focus fit frames, its finite rows and their scene positions. */
function focusBody(positions: ArrayLike<number>, count: number): { vertex: Vertex | null; rows: Float32Array } | null {
  const frame = separatedFrame();
  const total = Math.max(0, Math.min(Math.floor(count), Math.floor(positions.length / 3)));
  const bodies: [number[], number[]] = [[], []];
  const merged = isMerged(frame);
  const p: Vec3 = [0, 0, 0];
  for (let i = 0; i < total; i++) {
    p[0] = positions[i * 3]; p[1] = positions[i * 3 + 1]; p[2] = positions[i * 3 + 2];
    if (!Number.isFinite(p[0]) || !Number.isFinite(p[1]) || !Number.isFinite(p[2])) continue;
    bodies[!merged && nearestGraphVertex(frame, p) === Vertex.Ontology ? 1 : 0].push(p[0], p[1], p[2]);
  }
  const [k, o] = bodies;
  if (k.length + o.length === 0) return null;
  const useKnowledge = k.length >= FOCUS_MIN_SHARE * (k.length + o.length) || k.length >= o.length;
  return {
    vertex: merged ? null : useKnowledge ? Vertex.Knowledge : Vertex.Ontology,
    rows: new Float32Array(useKnowledge ? k : o),
  };
}

/**
 * Robust bounds of the focus body (ADR-2180: the knowledge body; ADR-2243: the
 * ontology body when the knowledge one is all but empty), in scene space: its
 * rows folded into the body frame, trimmed to their 5th–95th percentile box,
 * and placed back at its vertex. When the layout is merged every row counts.
 */
export function knowledgeBodyBounds(positions: ArrayLike<number>, count: number): RobustBounds | null {
  const body = focusBody(positions, count);
  if (!body) return null;
  const { vertex, rows } = body;
  const n = rows.length / 3;
  if (vertex === null) return robustBounds(rows, n);
  const frame = separatedFrame();
  const local = new Float32Array(rows.length);
  for (let i = 0; i < n; i++) {
    local.set(unplace(frame, vertex, [rows[i * 3], rows[i * 3 + 1], rows[i * 3 + 2]]), i * 3);
  }
  const b = robustBounds(local, n);
  return b ? { centre: place(frame, vertex, b.centre), radius: b.radius } : null;
}

/**
 * How far past its 5th–95th percentile box, in box sizes, the body is still
 * framed on each axis. A tall or skewed layout stays whole; only a stray far
 * beyond the rest is left out, so it cannot shrink everything else.
 */
export const FIT_FENCE = 1.25;
/** Rows sampled to place the fence. */
const FENCE_SAMPLE = 2000;

/** Scene positions of the focus body without its strays. What `fitPosePoints` frames. */
export function focusBodyPoints(positions: ArrayLike<number>, count: number): Float32Array | null {
  const body = focusBody(positions, count);
  if (!body) return null;
  const { rows } = body;
  const n = rows.length / 3;
  // The fence is wide, so percentiles of a sample place it well enough.
  const stride = Math.max(1, Math.floor(n / FENCE_SAMPLE));
  const lo: Vec3 = [0, 0, 0], hi: Vec3 = [0, 0, 0];
  for (let k = 0; k < 3; k++) {
    const axis = new Float32Array(Math.ceil(n / stride));
    for (let i = 0; i < axis.length; i++) axis[i] = rows[i * stride * 3 + k];
    axis.sort();
    const from = axis[Math.floor((axis.length - 1) * 0.05)], to = axis[Math.ceil((axis.length - 1) * 0.95)];
    lo[k] = from - FIT_FENCE * (to - from);
    hi[k] = to + FIT_FENCE * (to - from);
  }
  const out = new Float32Array(rows.length);
  let m = 0;
  for (let i = 0; i < rows.length; i += 3) {
    const x = rows[i], y = rows[i + 1], z = rows[i + 2];
    if (x < lo[0] || x > hi[0] || y < lo[1] || y > hi[1] || z < lo[2] || z > hi[2]) continue;
    out[m * 3] = x; out[m * 3 + 1] = y; out[m * 3 + 2] = z;
    m++;
  }
  return m ? out.subarray(0, m * 3) : rows;
}

/**
 * Bounds the camera should frame. `cloud` is null when the memory cloud is
 * off or has no snapshot yet; the fit then covers the two graphs only.
 * `target` defaults to 'scene' so callers that need the whole scene (the agent
 * stop-edge, splat registration) keep ADR-2135's sphere; the camera fit passes
 * the user's `graphView.fitTarget`. The cloud is used only under 'scene'.
 */
export function sceneFitBounds(
  positions: ArrayLike<number>,
  count: number,
  cloud: CloudFitInput | null,
  target: FitTarget = 'scene',
): RobustBounds | null {
  if (target === 'knowledge') return knowledgeBodyBounds(positions, count);
  if (target === 'graphs') cloud = null;
  const frame = separatedFrame();
  const local = graphBoundsFor(positions, count);
  if (!local) return null;
  const spheres: Sphere[] = [Vertex.Knowledge, Vertex.Ontology].map((v) => ({
    c: place(frame, v, local.centre),
    r: local.radius,
  }));
  if (cloud) {
    const p = cloudPlacement(cloud.bounds, local, cloud.radiusInGraphs);
    spheres.push({ c: p.position, r: p.scale * cloud.bounds.radius });
  }
  return enclose(spheres);
}

/**
 * What the cloud contributes to the fit, as one comparable key: empty while
 * the cloud is off or has no snapshot, else its snapshot and scale.
 */
export function cloudFitKey(enabled: boolean, snapshotId: string | null | undefined, radiusInGraphs: number): string {
  return enabled && snapshotId ? `${snapshotId}|${radiusInGraphs}` : '';
}

/**
 * Fires once when a value has stayed unchanged for `delayMs` after a change.
 * The first value seen is the baseline, not a change.
 */
export function createSettleTrigger(delayMs: number) {
  let last: number | string | undefined;
  let changedAt = 0;
  let armed = false;
  return {
    update(value: number | string, nowMs: number): boolean {
      if (last === undefined) {
        last = value;
        return false;
      }
      if (value !== last) {
        last = value;
        changedAt = nowMs;
        armed = true;
        return false;
      }
      if (armed && nowMs - changedAt >= delayMs) {
        armed = false;
        return true;
      }
      return false;
    },
  };
}

/** a canvas-relative rectangle in CSS pixels */
export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * The largest axis-aligned rectangle of the view that no occluder covers
 * (the memory explorer panel, the control dock). Occluders are clipped to
 * the view; empty ones are ignored. Candidates are every combination of the
 * view's and the occluders' edges, so a handful of overlays costs nothing.
 */
export function unoccludedRect(view: { width: number; height: number }, occluders: Rect[]): Rect {
  const W = view.width;
  const H = view.height;
  const occ = occluders
    .map((o) => ({
      left: Math.max(0, o.left),
      top: Math.max(0, o.top),
      right: Math.min(W, o.right),
      bottom: Math.min(H, o.bottom),
    }))
    .filter((o) => o.right > o.left && o.bottom > o.top);
  const xs = [...new Set([0, W, ...occ.flatMap((o) => [o.left, o.right])])].sort((a, b) => a - b);
  const ys = [...new Set([0, H, ...occ.flatMap((o) => [o.top, o.bottom])])].sort((a, b) => a - b);
  let best: Rect = { left: 0, top: 0, right: W, bottom: H };
  let bestArea = occ.length === 0 ? W * H : -1;
  if (occ.length === 0) return best;
  for (let a = 0; a < xs.length; a++) {
    for (let b = a + 1; b < xs.length; b++) {
      for (let c = 0; c < ys.length; c++) {
        for (let d = c + 1; d < ys.length; d++) {
          const r = { left: xs[a], right: xs[b], top: ys[c], bottom: ys[d] };
          const area = (r.right - r.left) * (r.bottom - r.top);
          if (area <= bestArea) continue;
          const hit = occ.some((o) => o.left < r.right && o.right > r.left && o.top < r.bottom && o.bottom > r.top);
          if (!hit) {
            best = r;
            bestArea = area;
          }
        }
      }
    }
  }
  return best;
}

/** where the fit puts the camera and the orbit target */
export interface FitPose {
  position: Vec3;
  target: Vec3;
}

/** view direction of the fit, target → camera: a slight elevation, from +Z */
const FIT_DIR = (() => {
  const l = Math.hypot(0, 0.3, 1);
  return [0, 0.3 / l, 1 / l] as Vec3;
})();

/** camera basis for a view from `back` (target → camera, unit), as Object3D.lookAt builds it with +Y up */
function cameraBasis(back: Vec3 = FIT_DIR): { back: Vec3; right: Vec3; up: Vec3 } {
  let right: Vec3 = [back[2], 0, -back[0]]; // normalize(up × back) with up = +Y
  let rl = Math.hypot(...right);
  if (rl < 1e-6) { right = [1, 0, 0]; rl = 1; } // straight down or up
  right[0] /= rl;
  right[2] /= rl;
  const up: Vec3 = [
    back[1] * right[2] - back[2] * right[1],
    back[2] * right[0] - back[0] * right[2],
    back[0] * right[1] - back[1] * right[0],
  ];
  return { back, right, up };
}

/** margin around the fitted sphere */
export const FIT_PADDING = 1.15;

/**
 * Camera pose that puts the sphere `bounds` inside `free`, the part of the
 * view no overlay covers, seen along the usual elevated view from +Z.
 *
 * In camera space the free rectangle is a sub-frustum with side planes at
 * x/−z ∈ [a0, a1] and y/−z ∈ [b0, b1]. A sphere of radius r at depth d clears
 * the left and right planes when (a1 − a0)·d ≥ r(√(1 + a0²) + √(1 + a1²)),
 * and likewise vertically, so the nearest depth that fits is the larger of
 * the two; the centre then goes midway between the bounds the planes leave.
 * The orbit target sits on the view axis at the sphere's depth, so orbiting
 * turns about a point beside the scene rather than re-centring it under the
 * panel.
 */
export function fitPose(
  bounds: RobustBounds,
  cam: { fovDeg: number; aspect: number },
  view: { width: number; height: number },
  free: Rect,
  padding = FIT_PADDING,
): FitPose {
  const r = Math.max(1, bounds.radius) * padding;
  const tanV = Math.tan((cam.fovDeg * Math.PI) / 360);
  const tanH = tanV * (cam.aspect > 0 ? cam.aspect : 1);
  const W = view.width > 0 ? view.width : 1;
  const H = view.height > 0 ? view.height : 1;
  const ok = free.right - free.left > 1 && free.bottom - free.top > 1;
  const f = ok ? free : { left: 0, top: 0, right: W, bottom: H };
  // NDC → tangent of the view angle
  const a0 = ((2 * f.left) / W - 1) * tanH;
  const a1 = ((2 * f.right) / W - 1) * tanH;
  const b0 = (1 - (2 * f.bottom) / H) * tanV;
  const b1 = (1 - (2 * f.top) / H) * tanV;
  const sa0 = Math.hypot(1, a0);
  const sa1 = Math.hypot(1, a1);
  const sb0 = Math.hypot(1, b0);
  const sb1 = Math.hypot(1, b1);
  const d = Math.max((r * (sa0 + sa1)) / (a1 - a0), (r * (sb0 + sb1)) / (b1 - b0));
  // camera-space centre: midway between what the planes allow at depth d
  const x = (a0 * d + r * sa0 + (a1 * d - r * sa1)) / 2;
  const y = (b0 * d + r * sb0 + (b1 * d - r * sb1)) / 2;
  const { back, right, up } = cameraBasis();
  // camera = centre − (x·right + y·up − d·back)
  const c = bounds.centre;
  const position: Vec3 = [0, 1, 2].map((k) => c[k] - x * right[k] - y * up[k] + d * back[k]) as Vec3;
  const target: Vec3 = [0, 1, 2].map((k) => position[k] - d * back[k]) as Vec3;
  return { position, target };
}

export interface LabelRoom { side: number; top: number; bottom: number }

/** Room kept clear around fitted points, CSS px: a label is centred above its node. */
export const FIT_LABEL_ROOM: LabelRoom = { side: 84, top: 36, bottom: 14 };
/** The same round a selection: the camera is close, so labels draw larger, and the node's own has detail lines. */
export const FOCUS_LABEL_ROOM: LabelRoom = { side: 190, top: 104, bottom: 44 };
/** Most of a small free rectangle the label room may take, per side. */
const FIT_ROOM_MAX = 0.25;
/** Nearest the points fit puts the camera to the closest point. */
const FIT_MIN_CLEAR = 30;

export interface PointsFitOptions {
  /** View direction, target → camera; omitted: the usual elevated view. */
  from?: Vec3;
  /** Nearest the camera may come to the closest point. */
  minClear?: number;
  /** Room for labels; omitted: FIT_LABEL_ROOM. */
  room?: LabelRoom;
}

/**
 * Camera pose that puts every one of `points` (flat xyz), with room for its
 * label, inside `free`, as close as the tighter axis allows. A sphere fit
 * wastes much of the window on a layout far taller than it is wide; this uses
 * the points' own outline. O(points): call at fit time only.
 */
export function fitPosePoints(
  points: ArrayLike<number>,
  cam: { fovDeg: number; aspect: number },
  view: { width: number; height: number },
  free: Rect,
  opts: PointsFitOptions = {},
): FitPose | null {
  const n = Math.floor(points.length / 3);
  if (n === 0) return null;
  const tanV = Math.tan((cam.fovDeg * Math.PI) / 360);
  const tanH = tanV * (cam.aspect > 0 ? cam.aspect : 1);
  const W = view.width > 0 ? view.width : 1;
  const H = view.height > 0 ? view.height : 1;
  const ok = free.right - free.left > 1 && free.bottom - free.top > 1;
  const f = ok ? free : { left: 0, top: 0, right: W, bottom: H };
  const room = opts.room ?? FIT_LABEL_ROOM;
  const side = Math.min(room.side, (f.right - f.left) * FIT_ROOM_MAX);
  const top = Math.min(room.top, (f.bottom - f.top) * FIT_ROOM_MAX);
  const bottom = Math.min(room.bottom, (f.bottom - f.top) * FIT_ROOM_MAX);
  const a0 = ((2 * (f.left + side)) / W - 1) * tanH;
  const a1 = ((2 * (f.right - side)) / W - 1) * tanH;
  const b0 = (1 - (2 * (f.bottom - bottom)) / H) * tanV;
  const b1 = (1 - (2 * (f.top + top)) / H) * tanV;
  const lo: Vec3 = [Infinity, Infinity, Infinity];
  const hi: Vec3 = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < n * 3; i++) {
    const k = i % 3;
    if (points[i] < lo[k]) lo[k] = points[i];
    if (points[i] > hi[k]) hi[k] = points[i];
  }
  const c: Vec3 = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2];
  const { back, right, up } = cameraBasis(opts.from);
  // A point at (x, y, z) about c, camera shifted by (X, Y) at depth d, is inside
  // when a0(d − z) ≤ x + X ≤ a1(d − z), and likewise vertically: each axis
  // bounds X from below and above, and d is the least depth at which they meet.
  let xMin = -Infinity, xMax = Infinity, yMin = -Infinity, yMax = Infinity, nearest = -Infinity;
  for (let i = 0; i < n; i++) {
    const dx = points[i * 3] - c[0], dy = points[i * 3 + 1] - c[1], dz = points[i * 3 + 2] - c[2];
    const x = dx * right[0] + dy * right[1] + dz * right[2];
    const y = dx * up[0] + dy * up[1] + dz * up[2];
    const z = dx * back[0] + dy * back[1] + dz * back[2];
    xMin = Math.max(xMin, -a0 * z - x);
    xMax = Math.min(xMax, -a1 * z - x);
    yMin = Math.max(yMin, -b0 * z - y);
    yMax = Math.min(yMax, -b1 * z - y);
    nearest = Math.max(nearest, z);
  }
  const d = Math.max((xMin - xMax) / (a1 - a0), (yMin - yMax) / (b1 - b0), nearest + (opts.minClear ?? FIT_MIN_CLEAR));
  const x = (a0 * d + xMin + a1 * d + xMax) / 2;
  const y = (b0 * d + yMin + b1 * d + yMax) / 2;
  const position = [0, 1, 2].map((k) => c[k] - x * right[k] - y * up[k] + d * back[k]) as Vec3;
  const target = [0, 1, 2].map((k) => position[k] - d * back[k]) as Vec3;
  return { position, target };
}

/** Neighbours beyond this many are framed without their farthest tenth. */
const FOCUS_ALL_NEIGHBOURS = 12;

/**
 * What a selection frames: the node (first row) and its neighbours. Every
 * neighbour of a node with a few links; the nearest nine tenths of a hub's, so
 * a few far links do not push the rest into a dot.
 */
export function neighbourhoodPoints(centre: Vec3, neighbours: readonly Vec3[]): Float32Array {
  const byDistance = neighbours
    .filter((p) => p.every(Number.isFinite))
    .map((p) => ({ p, d: Math.hypot(p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]) }))
    .sort((a, b) => a.d - b.d);
  const keep = byDistance.length <= FOCUS_ALL_NEIGHBOURS ? byDistance.length : Math.ceil(byDistance.length * 0.9);
  return new Float32Array([centre, ...byDistance.slice(0, keep).map((x) => x.p)].flat());
}
