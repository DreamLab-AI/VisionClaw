/**
 * Overview edge styling and capacity ordering (ADR-2181 D2, D4).
 *
 * The on-screen length fade is written once, `fadeAlphaWith`, over a small
 * scalar interface: OverviewEdgeMaterial evaluates it on TSL nodes, and
 * `fadeAlpha` evaluates it on numbers, which is how the tests pin the shader's
 * formula. Nothing else on the CPU fades by length: the glass tubes select by
 * distance (tubeSelect.ts). `edgeWidthPx` is mirrored by the shader's width
 * term.
 */

/**
 * The arithmetic `fadeAlphaWith` needs. `N` is a scalar (number or TSL float
 * node), `B` a boolean of the same kind.
 */
export interface ScalarOps<N, B> {
  lit(v: number): N;
  add(a: N, b: N): N;
  sub(a: N, b: N): N;
  mul(a: N, b: N): N;
  div(a: N, b: N): N;
  max(a: N, b: N): N;
  clamp01(a: N): N;
  gt(a: N, b: N): B;
  select(c: B, ifTrue: N, ifFalse: N): N;
}

/** Plain-number ScalarOps. */
export const numberOps: ScalarOps<number, boolean> = {
  lit: (v) => v,
  add: (a, b) => a + b,
  sub: (a, b) => a - b,
  mul: (a, b) => a * b,
  div: (a, b) => a / b,
  max: (a, b) => (a > b ? a : b),
  clamp01: (a) => (a < 0 ? 0 : a > 1 ? 1 : a),
  gt: (a, b) => a > b,
  select: (c, t, f) => (c ? t : f),
};

/** The TSL node methods `tslScalarOps` calls. */
interface TslScalar {
  add(b: unknown): TslScalar;
  sub(b: unknown): TslScalar;
  mul(b: unknown): TslScalar;
  div(b: unknown): TslScalar;
  greaterThan(b: unknown): unknown;
}

/** ScalarOps over TSL float nodes; `T` is the `three/tsl` module. */
export function tslScalarOps(T: {
  float(v: number): TslScalar;
  max(a: unknown, b: unknown): TslScalar;
  clamp(a: unknown, lo: number, hi: number): TslScalar;
  select(c: unknown, a: unknown, b: unknown): TslScalar;
}): ScalarOps<TslScalar, unknown> {
  return {
    lit: (v) => T.float(v),
    add: (a, b) => a.add(b),
    sub: (a, b) => a.sub(b),
    mul: (a, b) => a.mul(b),
    div: (a, b) => a.div(b),
    max: (a, b) => T.max(a, b),
    clamp01: (a) => T.clamp(a, 0, 1),
    gt: (a, b) => a.greaterThan(b),
    select: (c, t, f) => T.select(c, t, f),
  };
}

/** Smallest fade range: a degenerate range (far <= near) acts as a step at `near`. */
const MIN_FADE_RANGE_PX = 1e-4;

/**
 * Alpha by on-screen length: 1 up to `nearPx`, falling linearly to
 * `minOpacity` (clamped to [0, 1]) at `farPx` and beyond (cosmos.gl's
 * linkVisibilityDistanceRange / linkVisibilityMinTransparency). A NaN length
 * draws at full alpha.
 */
export function fadeAlphaWith<N, B>(o: ScalarOps<N, B>, lenPx: N, nearPx: N, farPx: N, minOpacity: N): N {
  const min = o.clamp01(minOpacity);
  const range = o.max(o.sub(farPx, nearPx), o.lit(MIN_FADE_RANGE_PX));
  const t = o.clamp01(o.div(o.sub(lenPx, nearPx), range));
  // min + (1 − min)(1 − t): exactly `min` at t = 1 (1 + (min − 1)t is not, in floats).
  return o.select(o.gt(lenPx, nearPx), o.add(min, o.mul(o.sub(o.lit(1), min), o.sub(o.lit(1), t))), o.lit(1));
}

/** `fadeAlphaWith` on numbers. */
export function fadeAlpha(lenPx: number, nearPx: number, farPx: number, minOpacity: number): number {
  return fadeAlphaWith(numberOps, lenPx, nearPx, farPx, minOpacity);
}

/** The slow breathe never takes a line below this alpha; a line already fainter does not breathe. */
export const BREATHE_MIN_ALPHA = 0.05;

/**
 * Alpha of a line within the breathe: `swell` is 0 at the peak and 1 at the
 * trough, where the line has lost `depth` of its strength, but never what keeps
 * it visible. Written once for the shader and the tests, as `fadeAlphaWith`.
 */
export function breatheAlphaWith<N, B>(o: ScalarOps<N, B>, alpha: N, depth: N, swell: N): N {
  const floor = o.select(o.gt(alpha, o.lit(BREATHE_MIN_ALPHA)), o.lit(BREATHE_MIN_ALPHA), alpha);
  return o.max(o.mul(alpha, o.sub(o.lit(1), o.mul(o.clamp01(depth), swell))), floor);
}

/** Overview line alpha at the shipped Edge Opacity default (ADR-2181 D2). */
export const OVERVIEW_EDGE_BASE_OPACITY = 0.6;

/** Top of the Edge Opacity slider (registry look.ts `edgeOpacity`). */
export const EDGE_OPACITY_SLIDER_MAX = 0.3;

/**
 * Overview line alpha from the one Edge Opacity setting
 * (`visualisation.graphs.knowledge.edges.opacity`, the same control that sets
 * the close-zoom glass tubes). Piecewise linear so the whole slider is live:
 * [0, default] → [0, OVERVIEW_EDGE_BASE_OPACITY] (the shipped look at the default)
 * and [default, settingMax] → [OVERVIEW_EDGE_BASE_OPACITY, 1]. A plain 4× scale
 * saturated at 1 a sixth of the way below the slider's top. Clamped to [0, 1]; a
 * missing or non-finite setting gives the base alpha.
 */
export function overviewEdgeOpacity(
  setting: number | undefined,
  settingDefault: number,
  settingMax: number = EDGE_OPACITY_SLIDER_MAX,
): number {
  if (typeof setting !== 'number' || !Number.isFinite(setting) || !(settingDefault > 0)) {
    return OVERVIEW_EDGE_BASE_OPACITY;
  }
  const base = OVERVIEW_EDGE_BASE_OPACITY;
  const a = setting <= settingDefault || !(settingMax > settingDefault)
    ? (setting / settingDefault) * base
    : base + ((setting - settingDefault) / (settingMax - settingDefault)) * (1 - base);
  return a < 0 ? 0 : a > 1 ? 1 : a;
}

/** Weight at which an edge reaches `maxWidthPx` (the tube mapping's 2× cap, squared). */
export const WEIGHT_AT_MAX_WIDTH = 4;

/**
 * Width in CSS pixels from weight: `widthPx` for weight ≤ 1 (and missing or
 * bad weights), growing with √weight to `maxWidthPx` at WEIGHT_AT_MAX_WIDTH —
 * the same sqrt-area reasoning as the glass tubes' radius factor. Never under
 * 1 device pixel (the shader floors at 1 / devicePixelRatio CSS px).
 */
export function edgeWidthPx(weight: number, widthPx: number, maxWidthPx: number): number {
  const lo = widthPx > 0 ? widthPx : 1;
  const hi = maxWidthPx > lo ? maxWidthPx : lo;
  if (!(weight > 1)) return lo;
  const t = Math.min(1, (Math.sqrt(weight) - 1) / (Math.sqrt(WEIGHT_AT_MAX_WIDTH) - 1));
  return lo + (hi - lo) * t;
}

/**
 * Which planned edges to draw when the budget is short (ADR-2181 D4: highest
 * weight first). Returns plan indices: all of them, in plan order, when they
 * fit; otherwise the `capacity` heaviest, ties broken by plan order (stable).
 * Allocates — call on plan or capacity change, never per frame.
 */
export function selectDrawnEdges(weights: ArrayLike<number>, count: number, capacity: number): Uint32Array {
  const n = Math.max(0, Math.min(count, weights.length));
  const cap = Math.max(0, Math.floor(capacity));
  if (n <= cap) {
    const all = new Uint32Array(n);
    for (let i = 0; i < n; i++) all[i] = i;
    return all;
  }
  const order = new Uint32Array(n);
  for (let i = 0; i < n; i++) order[i] = i;
  const w = (i: number) => {
    const v = weights[i];
    return Number.isFinite(v) ? v : 0;
  };
  order.sort((a, b) => (w(b) - w(a)) || (a - b));
  const chosen = order.slice(0, cap);
  chosen.sort();
  return chosen;
}

/** A screen region's edge load for the overdraw model. */
export interface EdgeOverdrawScene {
  edgeCount: number;
  /** Screen area the edges fall in, px². */
  areaPx: number;
  /** Mean on-screen edge length, px. */
  meanLengthPx: number;
  /** Mean edge width, px (the shader's feathered quad covers `width` px across on average). */
  widthPx: number;
}

/**
 * Expected fraction of the background hidden by `edgeCount` alpha-blended
 * edges spread evenly over `areaPx`: each pixel sees on average
 * k = edgeCount·meanLength·width / area layers, so 1 − (1 − alpha)^k ≈
 * 1 − exp(−k·alpha). A planning model for ADR-2181 D2/D4, not a renderer
 * path: it says at what density a given alpha turns the edges into a slab.
 */
export function edgeOverdrawCoverage(s: EdgeOverdrawScene & { alpha: number }): number {
  if (!(s.areaPx > 0)) return 0;
  const exposure = (s.edgeCount * s.meanLengthPx * s.widthPx * s.alpha) / s.areaPx;
  return exposure > 0 ? 1 - Math.exp(-exposure) : 0;
}

/** Least opacity of the selected node's link tubes: they must read over every other link. */
export const SELECTED_TUBE_MIN_OPACITY = 0.6;

/** Edge settings for the selected node's tubes: the stored ones, never fainter than the floor. */
export function selectedTubeSettings<T extends { opacity?: number }>(edges: T): T {
  return { ...edges, opacity: Math.max(SELECTED_TUBE_MIN_OPACITY, edges.opacity ?? 0) };
}
