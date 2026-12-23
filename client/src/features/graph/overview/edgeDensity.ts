/**
 * Density-aware overview edge alpha (ADR-2243).
 *
 * One fixed alpha cannot serve both a hundred edges and twenty thousand: on the
 * live graph the shipped 0.6 covered about nine pixels in ten and hid the
 * nodes and their colours. The alpha is therefore scaled so the drawn edges
 * cover at most DENSITY_TARGET_COVERAGE of the area the graph occupies on
 * screen (the model of `edgeOverdrawCoverage`). Coming closer spreads the same
 * edges over more pixels, so they strengthen with zoom. Emphasised edges
 * (selection, hover) ignore the scale: the shader draws them at alpha 1.
 *
 * Links greyed out by a filter, a selection or the relation legend are measured
 * apart: they must not hold back the links that are left, and their own opacity
 * is scaled by the density of the whole set, or thousands of them would still
 * add up to a slab.
 *
 * The geometry is measured from a sample of edges when positions or the
 * greyed-out set change, at most every OverviewLayer DENSITY_*_MS; the per-frame
 * part is arithmetic on a few numbers.
 */
import { robustBounds } from '../../../utils/robustBounds';
import { isMerged, nearestGraphVertex, separatedFrame, Vertex, type Vec3 } from '../triLayout';
import { OVERVIEW_EDGE_BASE_OPACITY } from './edgeStyle';

export const DENSITY_TARGET_COVERAGE = 0.35;
/** Faintest line the scale may produce: still visible against the dark backdrop. */
export const DENSITY_MIN_ALPHA = 0.05;
/** Edges sampled for the mean length. */
const SAMPLE = 2000;

export interface EdgeGeometryStats {
  edgeCount: number;
  /** Mean drawn edge length, world units. */
  meanLength: number;
  /** Radius of a disc as large as the graph bodies the edges lie in, world units. */
  radius: number;
  /** Centre of each of those bodies. */
  centres: Vec3[];
}

export interface EdgeSample {
  count: number;
  src: ArrayLike<number>;
  tgt: ArrayLike<number>;
  pick?: ArrayLike<number> | null;
}

/**
 * Statistics of the edges `counts` accepts (all of them without it). The area is
 * that of the nodes those edges touch, body by body: the knowledge and ontology
 * bodies stand apart, and the empty space between them carries no lines.
 */
export function edgeGeometryStats(
  positions: ArrayLike<number>, nodeCount: number, edges: EdgeSample, counts?: (edge: number) => boolean,
): EdgeGeometryStats | null {
  const n = Math.min(nodeCount, Math.floor(positions.length / 3));
  if (n <= 0 || edges.count <= 0) return null;
  const frame = separatedFrame();
  const merged = isMerged(frame);
  const rows: [number[], number[]] = [[], []];
  const met = new Set<number>();
  const meet = (i: number, p: Vec3) => {
    if (met.has(i)) return;
    met.add(i);
    rows[!merged && nearestGraphVertex(frame, p) === Vertex.Ontology ? 1 : 0].push(p[0], p[1], p[2]);
  };
  const stride = Math.max(1, Math.floor(edges.count / SAMPLE));
  let sum = 0;
  let sampled = 0;
  let seen = 0;
  for (let k = 0; k < edges.count; k += stride) {
    sampled++;
    const i = edges.pick ? edges.pick[k] : k;
    const a = edges.src[i];
    const b = edges.tgt[i];
    if (a >= n || b >= n || (counts && !counts(i))) continue;
    const pa: Vec3 = [positions[a * 3], positions[a * 3 + 1], positions[a * 3 + 2]];
    const pb: Vec3 = [positions[b * 3], positions[b * 3 + 1], positions[b * 3 + 2]];
    const d = Math.hypot(pa[0] - pb[0], pa[1] - pb[1], pa[2] - pb[2]);
    if (!Number.isFinite(d)) continue;
    sum += d;
    seen++;
    meet(a, pa);
    meet(b, pb);
  }
  if (seen === 0) return null;
  const total = rows[0].length + rows[1].length;
  // A body with next to none of the nodes says nothing about where the lines are.
  const bounds = rows.filter((r) => r.length >= 0.1 * total).map((r) => robustBounds(r, r.length / 3)).filter((b) => b !== null);
  if (bounds.length === 0) return null;
  return {
    edgeCount: Math.round((edges.count * seen) / sampled),
    meanLength: sum / seen,
    radius: Math.sqrt(bounds.reduce((r2, b) => r2 + b.radius ** 2, 0)),
    centres: bounds.map((b) => b.centre),
  };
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

/** Distance from the camera to the nearest of the measured bodies. */
export function densityDistance(stats: EdgeGeometryStats, camera: { x: number; y: number; z: number }): number {
  return Math.min(...stats.centres.map(([x, y, z]) => Math.hypot(camera.x - x, camera.y - y, camera.z - z)));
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

/** How far the other links recede while a node is selected. */
export const SELECTION_BACKGROUND_SCALE = 0.35;

/** Factors on the two opacities the edge shader takes. */
export interface EdgeAlphaScales {
  /** On the opacity of links drawn normally. */
  lit: number;
  /** On the grey-out opacity. */
  grey: number;
}

export interface EdgeAlphaInput extends Omit<EdgeDensityView, 'distance'> {
  camera: { x: number; y: number; z: number };
  /** The stored Edge Opacity, its default and the top of its slider. */
  setting: number | undefined;
  settingDefault: number;
  settingMax: number;
  /** A node is selected: its own links are drawn at full strength, the others step back. */
  selection: boolean;
}

/** The per-frame scales from the statistics of the `lit` links and of `all` of them. */
export function edgeAlphaScales(all: EdgeGeometryStats | null, lit: EdgeGeometryStats | null, v: EdgeAlphaInput): EdgeAlphaScales {
  const scale = (stats: EdgeGeometryStats | null) => {
    if (!stats) return 1;
    const density = edgeDensityScale(stats, { ...v, distance: densityDistance(stats, v.camera) });
    return densityUserBlend(density, v.setting, v.settingDefault, v.settingMax) * (v.selection ? SELECTION_BACKGROUND_SCALE : 1);
  };
  return { lit: scale(lit), grey: scale(all) };
}
