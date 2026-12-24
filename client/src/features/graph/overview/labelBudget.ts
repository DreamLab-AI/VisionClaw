/**
 * Label budget (ADR-2186 D1–D3, D5).
 *
 * Labels are chosen by importance, not proximity, in three tiers:
 *   1. selection tier (`selectedBudget`): SELECTED and HOVERED nodes always,
 *      then SEARCH_HIT, then FOCUS_NEIGHBOUR nodes by priority;
 *   1a. community names (ADR-2206 D6, groupNames.ts): placed next, outside the
 *      budgets, moved up or down a line or two when their spot is taken;
 *   1b. cluster labels (ADR-2186 D2, clusterLabels.ts): the largest server
 *      clusters named at their centroids at overview zoom, outranking node
 *      labels; at most CLUSTER_LABEL_MAX, taken out of `budget`;
 *   2. overview tier (`budget`): the top-`budget` nodes of the global priority
 *      ranking (less the cluster labels), wherever they are, drawn when on screen;
 *   3. dynamic tier (`dynamicBudget`): the most important on-screen nodes not
 *      already labelled (the viewport's own top nodes once zoomed in).
 * Greyed-out nodes (ADR-2183) never get a label. Except for selected and
 * hovered nodes, a label whose box touches a grid cell already covered by a
 * higher-priority label is skipped and the next one in the ranking is tried.
 * Every cell a box covers is tested and marked, so no two placed labels
 * overlap, however long they are; only the forced ones may.
 *
 * Priority is the wire centrality (analytics buffer) when any node has one,
 * else degree. `rankByPriority` sorts once per priority change; `selectLabels`
 * then runs in O(n) at the label cadence (LABEL_REFRESH_MS, ≈4 Hz, plus on
 * camera stop), never per frame.
 */
import {
  HIGHLIGHT_PATH,
  HIGHLIGHT_SELECTED,
  HIGHLIGHT_HOVERED,
  HIGHLIGHT_SEARCH_HIT,
  HIGHLIGHT_FOCUS_NEIGHBOUR,
  HIGHLIGHT_LEVEL_GREYED,
  highlightLevel,
} from '../state/highlightMask';
import { ANALYTICS_STRIDE, ANALYTICS_CENTRALITY_OFFSET } from '../../analytics/analyticsLayout';
import { CLUSTER_LABEL_MAX } from './clusterLabels';
import { GROUP_NAME_MAX } from './groupNames';

/** Label selection cadence (ADR-2186 D5). */
export const LABEL_REFRESH_MS = 250;

export const TIER_SELECTION = 0;
export const TIER_OVERVIEW = 1;
export const TIER_DYNAMIC = 2;
export type LabelTier = 0 | 1 | 2;

export interface LabelBudgets {
  budget: number;
  dynamicBudget: number;
  selectedBudget: number;
}

/** Glyph capacity for a budget: every label at its longest (title + metadata lines), and the community names. */
export const GLYPHS_PER_LABEL = 160;
/** The name and the line under it. */
const GLYPHS_PER_NAME = 112;
export function glyphCapacityFor(b: LabelBudgets): number {
  const labels = Math.max(0, b.budget) + Math.max(0, b.dynamicBudget) + Math.max(0, b.selectedBudget) + 2;
  return labels * GLYPHS_PER_LABEL + GROUP_NAME_MAX * GLYPHS_PER_NAME;
}

/**
 * Priority per local node (higher = more important): centrality from the
 * analytics buffer (indexed by render index) when any node has a positive one,
 * else degree. Writes `out` and returns which source was used.
 */
export function labelPriorities(
  renderIndex: ArrayLike<number>,
  count: number,
  degreeOf: (i: number) => number,
  analytics: Float32Array | null | undefined,
  out: Float32Array,
): 'centrality' | 'degree' {
  let any = false;
  if (analytics) {
    for (let i = 0; i < count; i++) {
      const o = renderIndex[i] * ANALYTICS_STRIDE + ANALYTICS_CENTRALITY_OFFSET;
      const c = o < analytics.length ? analytics[o] : 0;
      out[i] = c > 0 ? c : 0;
      if (c > 0) any = true;
    }
  }
  if (any) return 'centrality';
  for (let i = 0; i < count; i++) out[i] = degreeOf(i);
  return 'degree';
}

/** Local indices sorted by priority, highest first; ties keep input order. */
export function rankByPriority(priority: ArrayLike<number>, count: number): Uint32Array {
  const order = new Uint32Array(count);
  for (let i = 0; i < count; i++) order[i] = i;
  order.sort((a, b) => (priority[b] - priority[a]) || (a - b));
  return order;
}

/** Screen box of one label, CSS px (y down). */
export interface LabelBox { x0: number; y0: number; x1: number; y1: number }

/** Writes the box of label `i`. Called only for labels the selection considers. */
export type LabelBoxOf = (i: number, out: LabelBox) => void;

export interface LabelFrame {
  count: number;
  /** Priority order from rankByPriority. */
  order: ArrayLike<number>;
  priority: ArrayLike<number>;
  /** Highlight bits per local node (highlightMask byte at its render index). */
  bits: ArrayLike<number>;
  /** Screen position (CSS px) per local node; ignored where onScreen[i] is 0. */
  sx: ArrayLike<number>;
  sy: ArrayLike<number>;
  onScreen: ArrayLike<number>;
  viewWidth: number;
  viewHeight: number;
  /** Box of a node's label; omitted: the point (sx, sy). */
  boxOf?: LabelBoxOf;
  /** Overlays that cover part of the view (view px): only the selected or hovered node is labelled there. */
  covered?: readonly LabelBox[] | null;
  /** Radius of the ring round a selected or hovered node, CSS px: other labels keep off it. */
  focalPx?: number;
  /** Collision cell size, CSS px. */
  cellW: number;
  cellH: number;
  /**
   * ADR-2186 D2: ranked cluster label candidates (clusterLabels.ts), screen
   * px. Placed after the selection tier and before the node tiers, out of
   * `budget`, at most CLUSTER_LABEL_MAX.
   */
  /** Community names, largest first; `boxOf` gives the box moved up by `shiftEm`. */
  names?: { count: number; boxOf: (j: number, shiftEm: number, out: LabelBox) => void } | null;
  clusters?: { count: number; sx: ArrayLike<number>; sy: ArrayLike<number>; boxOf?: LabelBoxOf } | null;
}

export interface LabelSelection {
  /** Local indices to label, in draw-priority order. */
  nodes: Uint32Array;
  tiers: Uint8Array;
  count: number;
  /** Indices into LabelFrame.clusters of the cluster labels to draw. */
  clusters: Uint32Array;
  clusterCount: number;
  /** Indices into LabelFrame.names of the names to draw, and how far each moved. */
  names: Uint32Array;
  nameShiftEm: Float32Array;
  nameCount: number;
}

/** Where a name may go when its own spot is taken, ems above the anchor; nearest first. */
const NAME_SHIFTS_EM = [0, 1.4, -1.4, 2.8, -2.8, 4.2, -4.2];

export function createLabelSelection(capacity: number): LabelSelection {
  return {
    nodes: new Uint32Array(capacity), tiers: new Uint8Array(capacity), count: 0,
    clusters: new Uint32Array(CLUSTER_LABEL_MAX), clusterCount: 0,
    names: new Uint32Array(GROUP_NAME_MAX), nameShiftEm: new Float32Array(GROUP_NAME_MAX), nameCount: 0,
  };
}

/** Grow-only collision grid. */
export class CollisionGrid {
  private cells = new Uint8Array(0);
  private cols = 0;
  private rows = 0;
  reset(viewW: number, viewH: number, cellW: number, cellH: number): void {
    this.cols = Math.max(1, Math.ceil(viewW / Math.max(1, cellW)));
    this.rows = Math.max(1, Math.ceil(viewH / Math.max(1, cellH)));
    const n = this.cols * this.rows;
    if (this.cells.length < n) this.cells = new Uint8Array(n);
    else this.cells.fill(0, 0, n);
    this.cw = Math.max(1, cellW);
    this.ch = Math.max(1, cellH);
  }
  private cw = 1;
  private ch = 1;
  private col(x: number): number { return Math.min(this.cols - 1, Math.max(0, Math.floor(x / this.cw))); }
  private row(y: number): number { return Math.min(this.rows - 1, Math.max(0, Math.floor(y / this.ch))); }
  /**
   * True when any cell under the box is covered. Two boxes that intersect share
   * a point, hence a cell, so a free box never intersects a taken one. Parts
   * outside the view fall in the border cells: conservative, never missed.
   */
  taken(b: LabelBox): boolean {
    const x1 = this.col(b.x1), y1 = this.row(b.y1);
    for (let gy = this.row(b.y0); gy <= y1; gy++) {
      for (let gx = this.col(b.x0); gx <= x1; gx++) if (this.cells[gy * this.cols + gx] === 1) return true;
    }
    return false;
  }
  /** Cover every cell under the box. */
  take(b: LabelBox): void {
    const x0 = this.col(b.x0), x1 = this.col(b.x1), y1 = this.row(b.y1);
    for (let gy = this.row(b.y0); gy <= y1; gy++) this.cells.fill(1, gy * this.cols + x0, gy * this.cols + x1 + 1);
  }
}

const _box: LabelBox = { x0: 0, y0: 0, x1: 0, y1: 0 };

/**
 * Choose the labels for this refresh. `out` must hold at least
 * budget + dynamicBudget + selectedBudget + 2 entries. No allocation.
 */
export function selectLabels(f: LabelFrame, b: LabelBudgets, grid: CollisionGrid, mark: Uint8Array, out: LabelSelection): LabelSelection {
  const n = Math.min(f.count, mark.length);
  mark.fill(0, 0, n);
  grid.reset(f.viewWidth, f.viewHeight, f.cellW, f.cellH);
  if (f.covered) {
    for (const r of f.covered) {
      if (r.x1 > 0 && r.y1 > 0 && r.x0 < f.viewWidth && r.y0 < f.viewHeight) grid.take(r);
    }
  }
  // A label cut by the edge of the view cannot be read, so it does not take a place in the budget.
  const cut = (b: LabelBox) => b.x0 < 0 || b.y0 < 0 || b.x1 > f.viewWidth || b.y1 > f.viewHeight;
  const blocked = (b: LabelBox) => cut(b) || grid.taken(b);
  const nodeBox = (i: number): LabelBox => {
    if (f.boxOf) f.boxOf(i, _box);
    else { _box.x0 = _box.x1 = f.sx[i]; _box.y0 = _box.y1 = f.sy[i]; }
    return _box;
  };
  let k = 0;
  const cap = out.nodes.length;
  const push = (i: number, tier: LabelTier) => {
    if (k >= cap) return;
    out.nodes[k] = i;
    out.tiers[k] = tier;
    k++;
    mark[i] = 1;
    grid.take(nodeBox(i));
  };
  const eligible = (i: number) => f.onScreen[i] !== 0 && highlightLevel(f.bits[i]) !== HIGHLIGHT_LEVEL_GREYED;

  // 1. selection tier
  let sel = 0;
  const selCap = Math.max(0, b.selectedBudget);
  for (let i = 0; i < n; i++) {
    // selected / hovered: always (highlightLevel never greys them)
    if ((f.bits[i] & (HIGHLIGHT_SELECTED | HIGHLIGHT_HOVERED | HIGHLIGHT_PATH)) && f.onScreen[i] !== 0) {
      push(i, TIER_SELECTION); sel++;
      // Only a selected or hovered node carries the ring its name has to clear.
      if (f.focalPx && f.bits[i] & (HIGHLIGHT_SELECTED | HIGHLIGHT_HOVERED)) grid.take({ x0: f.sx[i] - f.focalPx, x1: f.sx[i] + f.focalPx, y0: f.sy[i] - f.focalPx, y1: f.sy[i] + f.focalPx });
    }
  }
  for (let r = 0; r < n && sel < selCap; r++) {
    const i = f.order[r];
    if (mark[i] || !eligible(i) || !(f.bits[i] & HIGHLIGHT_SEARCH_HIT) || blocked(nodeBox(i))) continue;
    push(i, TIER_SELECTION); sel++;
  }
  for (let r = 0; r < n && sel < selCap; r++) {
    const i = f.order[r];
    if (mark[i] || !eligible(i) || !(f.bits[i] & HIGHLIGHT_FOCUS_NEIGHBOUR)) continue;
    if (blocked(nodeBox(i))) continue;
    push(i, TIER_SELECTION); sel++;
  }

  // 1a. community names: what the map is read by, so they come before node titles
  let nn = 0;
  const names = f.names;
  if (names) {
    for (let j = 0; j < names.count && nn < out.names.length; j++) {
      for (const shift of NAME_SHIFTS_EM) {
        names.boxOf(j, shift, _box);
        if (_box.x1 < 0 || _box.y1 < 0 || _box.x0 > f.viewWidth || _box.y0 > f.viewHeight) break; // off screen
        if (blocked(_box)) continue;
        grid.take(_box);
        out.names[nn] = j;
        out.nameShiftEm[nn++] = shift;
        break;
      }
    }
  }
  out.nameCount = nn;

  // 1b. cluster labels (ADR-2186 D2): outrank node labels, out of `budget`
  let nc = 0;
  const c = f.clusters;
  if (c) {
    const cCap = Math.min(CLUSTER_LABEL_MAX, Math.max(0, b.budget), out.clusters.length);
    for (let j = 0; j < c.count && nc < cCap; j++) {
      if (c.boxOf) c.boxOf(j, _box);
      else { _box.x0 = _box.x1 = c.sx[j]; _box.y0 = _box.y1 = c.sy[j]; }
      if (blocked(_box)) continue;
      grid.take(_box);
      out.clusters[nc++] = j;
    }
  }
  out.clusterCount = nc;

  // 2. overview tier: the global top-`budget` (less the cluster labels), drawn where on screen
  const overviewSlots = Math.max(0, b.budget) - nc;
  let ov = 0;
  const top = Math.min(n, Math.max(0, b.budget));
  for (let r = 0; r < top && ov < overviewSlots; r++) {
    const i = f.order[r];
    if (mark[i] || !eligible(i) || blocked(nodeBox(i))) continue;
    push(i, TIER_OVERVIEW); ov++;
  }

  // 3. dynamic tier: the viewport's most important remaining nodes
  let dyn = 0;
  const dynCap = Math.max(0, b.dynamicBudget);
  for (let r = 0; r < n && dyn < dynCap; r++) {
    const i = f.order[r];
    if (mark[i] || !eligible(i) || blocked(nodeBox(i))) continue;
    push(i, TIER_DYNAMIC); dyn++;
  }
  out.count = k;
  return out;
}
