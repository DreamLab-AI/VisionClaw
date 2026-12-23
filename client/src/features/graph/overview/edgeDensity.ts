/**
 * Density-aware overview edge alpha (ADR-2241).
 *
 * One fixed alpha cannot serve both a hundred edges and twenty thousand: on the
 * live graph the shipped 0.6 covered about nine pixels in ten and hid the
 * nodes and their colours. The alpha is therefore scaled so the drawn edges
 * cover at most DENSITY_TARGET_COVERAGE of the area the graph occupies on
 * screen (the model of `edgeOverdrawCoverage`). Coming closer spreads the same
 * edges over more pixels, so they strengthen with zoom. Emphasised edges
 * (selection, hover) ignore the scale: the shader draws them at alpha 1.
 *
 * The geometry is measured when positions change (at most once a second, a
 * sample of edges); the per-frame part is arithmetic on three numbers.
 */
import { robustBounds } from '../../../utils/robustBounds';
import { OVERVIEW_EDGE_BASE_OPACITY } from './edgeStyle';

export const DENSITY_TARGET_COVERAGE = 0.25;
/** Faintest line the scale may produce: still visible against the dark backdrop. */
export const DENSITY_MIN_ALPHA = 0.035;
/** Edges sampled for the mean length. */
const SAMPLE = 2000;

export interface EdgeGeometryStats {
  edgeCount: number;
  /** Mean drawn edge length, world units. */
  meanLength: number;
  /** Robust radius of the node body, world units, and its centre. */
  radius: number;
  centre: [number, number, number];
}

export interface EdgeSample {
  count: number;
  src: ArrayLike<number>;
  tgt: ArrayLike<number>;
  pick?: ArrayLike<number> | null;
}

export function edgeGeometryStats(positions: ArrayLike<number>, nodeCount: number, edges: EdgeSample): EdgeGeometryStats | null {
  const n = Math.min(nodeCount, Math.floor(positions.length / 3));
  if (n <= 0 || edges.count <= 0) return null;
  const bounds = robustBounds(positions, n);
  if (!bounds) return null;
  const stride = Math.max(1, Math.floor(edges.count / SAMPLE));
  let sum = 0;
  let seen = 0;
  for (let k = 0; k < edges.count; k += stride) {
    const i = edges.pick ? edges.pick[k] : k;
    const a = edges.src[i] * 3;
    const b = edges.tgt[i] * 3;
    const d = Math.hypot(positions[a] - positions[b], positions[a + 1] - positions[b + 1], positions[a + 2] - positions[b + 2]);
    if (!Number.isFinite(d)) continue;
    sum += d;
    seen++;
  }
  return seen ? { edgeCount: edges.count, meanLength: sum / seen, radius: bounds.radius, centre: bounds.centre } : null;
}

/**
 * Factor in (0, 1] for `alpha`, given the exposure the edges would have at
 * alpha 1 (mean layers per pixel).
 */
export function densityAlphaScale(exposure: number, alpha: number): number {
  if (!(exposure > 0) || !(alpha > 0)) return 1;
  const wanted = Math.max(DENSITY_MIN_ALPHA, -Math.log(1 - DENSITY_TARGET_COVERAGE) / exposure);
  return Math.min(1, wanted / alpha);
}

export interface EdgeDensityView {
  /** Camera distance to the graph. */
  distance: number;
  fovDeg: number;
  viewHeightPx: number;
  widthPx: number;
}

/** The scale for the shipped overview alpha at this zoom. */
export function edgeDensityScale(stats: EdgeGeometryStats | null, view: EdgeDensityView): number {
  if (!stats || !(view.distance > 0) || !(view.viewHeightPx > 0)) return 1;
  const pxPerUnit = view.viewHeightPx / (2 * Math.tan((view.fovDeg * Math.PI) / 360) * view.distance);
  const area = Math.PI * (stats.radius * pxPerUnit) ** 2;
  if (!(area > 0)) return 1;
  const exposure = (stats.edgeCount * stats.meanLength * pxPerUnit * view.widthPx) / area;
  return densityAlphaScale(exposure, OVERVIEW_EDGE_BASE_OPACITY);
}

/**
 * A stored Edge Opacity keeps its meaning: at or below the default it scales
 * the density-aware alpha in proportion; raised above the default the density
 * scale gives way, so the top of the slider draws as strong as it always did.
 */
export function densityUserBlend(scale: number, setting: number | undefined, settingDefault: number, settingMax: number): number {
  if (typeof setting !== 'number' || !(setting > settingDefault) || !(settingMax > settingDefault)) return scale;
  const t = Math.min(1, (setting - settingDefault) / (settingMax - settingDefault));
  return scale + (1 - scale) * t;
}
