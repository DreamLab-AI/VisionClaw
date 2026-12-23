/**
 * The analytic colour formulas, written once (VC-31 / VC-56 parallel colour
 * formulas): node encoding (knowledge nodes), GemNodes (ontology and agent
 * nodes), the column encoder and its scheme legend all read these, so a hue
 * on screen and its legend swatch cannot drift. Communities and clusters take
 * their colours from `groupColours.ts`.
 */
import * as THREE from 'three';
import { ANALYTICS_CENTRALITY_OFFSET, ANALYTICS_STRIDE } from '../../analytics/analyticsLayout';

export type Rgb = readonly [r: number, g: number, b: number];

/**
 * Sequential ramp: viridis from a quarter up, its first stop lifted so the low
 * end still reads on the #000033 background (at least 3:1). Lightness rises all
 * the way, so more always looks brighter, in greyscale and to colour-blind eyes.
 */
export const SEQUENTIAL_RAMP: readonly string[] = Object.freeze([
  '#4060a0', '#2c728e', '#21918c', '#28ae80', '#5ec962', '#addc30', '#fde725',
]);
const rampColors = SEQUENTIAL_RAMP.map((h) => new THREE.Color(h));

/** Sequential ramp colour at t ∈ [0, 1] (linear RGB into `out`). */
export function rampColor(t: number, out: THREE.Color): THREE.Color {
  const x = Math.min(1, Math.max(0, Number.isFinite(t) ? t : 0)) * (rampColors.length - 1);
  const i = Math.min(rampColors.length - 2, Math.floor(x));
  return out.copy(rampColors[i]).lerp(rampColors[i + 1], x - i);
}

/** The same ramp as a CSS gradient for the legend. */
export function rampCss(): string {
  return `linear-gradient(to right, ${SEQUENTIAL_RAMP.join(', ')})`;
}

/** Sorted centralities (> 0) per analytics buffer: the store publishes a new buffer per change. */
const sortedCentrality = new WeakMap<Float32Array, Float32Array>();

/**
 * Where a centrality stands among the live ones: 0 = lowest, 1 = highest, ties
 * share their middle place. PageRank is heavy-tailed, so scaling by the maximum
 * painted all but a handful of hubs the same dark blue; the rank uses the whole
 * ramp. Values are read from `analytics`; zero means "not computed".
 */
export function centralityRank(analytics: Float32Array, value: number): number {
  let v = sortedCentrality.get(analytics);
  if (!v) {
    const all: number[] = [];
    for (let b = ANALYTICS_CENTRALITY_OFFSET; b < analytics.length; b += ANALYTICS_STRIDE) if (analytics[b] > 0) all.push(analytics[b]);
    v = Float32Array.from(all).sort();
    sortedCentrality.set(analytics, v);
  }
  if (v.length < 2) return 1;
  const below = firstIndex(v, (x) => x >= value);
  const upTo = firstIndex(v, (x) => x > value);
  return Math.min(1, Math.max(0, (below + upTo - 1) / 2 / (v.length - 1)));
}

/** First index of ascending `v` where `test` holds, else its length. */
function firstIndex(v: Float32Array, test: (x: number) => boolean): number {
  let lo = 0, hi = v.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (test(v[mid])) hi = mid; else lo = mid + 1;
  }
  return lo;
}

/** Said wherever a legend shows the centrality ramp. */
export const CENTRALITY_NOTE = 'By rank: mid-bar is the median node.';

/** Anomaly overlay: red rising with the score (clamped to 1). */
export function anomalyRgb(anomalyScore: number): Rgb {
  const t = Math.min(anomalyScore, 1.0);
  return [0.9 * t + 0.1, 0.15 * (1 - t), 0.1];
}
