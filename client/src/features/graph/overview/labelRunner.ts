/**
 * Label budget glue (ADR-2186): projects the label candidates, reads their
 * highlight bits, ranks them by priority and runs `selectLabels` — at the
 * label cadence (LABEL_REFRESH_MS) and on camera stop, never per frame.
 * Shared by both InstancedLabels paths so WebGL and WebGPU pick the same
 * labels. Grow-only buffers; no per-node allocation.
 */
import * as THREE from 'three';
import type { Node as GraphNode } from '../managers/graphDataManager';
import type { GroupName } from './groupNames';
import { FOCAL_RING_PX } from '../../../rendering/materials/OverviewNodeMaterial';
import { highlightMask } from '../state/highlightMask';
import { nodeAnalyticsStore } from '../../analytics/store/nodeAnalyticsStore';
import {
  selectLabels, rankByPriority, labelPriorities, createLabelSelection, CollisionGrid,
  LABEL_REFRESH_MS, type LabelBox, type LabelBudgets, type LabelSelection,
} from './labelBudget';
import {
  assignGroups, computeClusterCandidates, createClusterCandidates, createClusterGroups, createClusterScratch,
  type ClusterCandidates,
} from './clusterLabels';

const _v = new THREE.Vector3();

/** Drawn size of one label. Ems are of the title font (`fontPx`). */
export interface LabelExtent {
  /** World units the anchor (the title's lower edge) sits above the node or centroid. */
  lift: number;
  widthEm: number;
  /** Title height above the anchor. */
  upEm: number;
  /** Extent below the anchor: metadata lines. */
  downEm: number;
}

/** What the caller draws, so the collision boxes match it. */
export interface LabelMeasure {
  node(local: number, bits: number, out: LabelExtent): void;
  cluster(candidate: number, out: LabelExtent): void;
  /** Width and height of a community name, em. */
  name(index: number, out: LabelExtent): void;
}

/** Without a caller's measure: an average glyph is about half an em, titles cut at 12.5 em. */
const ESTIMATED_EM_PER_CHAR = 0.55;
const ESTIMATED_MAX_EM = 12.5;
/** Clear space kept round every label, em. */
const LABEL_GAP_EM = 0.15;

export class LabelBudgetRunner {
  private renderIndex = new Int32Array(0);
  private priority = new Float32Array(0);
  private order: Uint32Array = new Uint32Array(0);
  private bits = new Uint8Array(0);
  private sx = new Float32Array(0);
  private sy = new Float32Array(0);
  private onScreen = new Uint8Array(0);
  private mark = new Uint8Array(0);
  private world = new Float32Array(0);
  private groups = createClusterGroups();
  private clusterScratch = createClusterScratch();
  private _clusters: ClusterCandidates = createClusterCandidates();
  private projCam: THREE.Camera | null = null;
  private projW = 1;
  private projH = 1;
  /** Projector for cluster centroids, created once (no per-run closure). */
  private readonly project = (x: number, y: number, z: number, out: { sx: number; sy: number }): boolean => {
    _v.set(x, y, z).project(this.projCam!);
    out.sx = (_v.x * 0.5 + 0.5) * this.projW;
    out.sy = (0.5 - _v.y * 0.5) * this.projH;
    return _v.z < 1 && _v.z > -1 && _v.x >= -1 && _v.x <= 1 && _v.y >= -1 && _v.y <= 1;
  };
  private grid = new CollisionGrid();
  private fontPx = 13;
  private measure: LabelMeasure | null = null;
  private nodes: readonly GraphNode[] = [];
  private names: readonly GroupName[] = [];
  private readonly extent: LabelExtent = { lift: 0, widthEm: 0, upEm: 1, downEm: 0 };

  /**
   * Screen box of a label anchored at (x, y + lift, z). Labels are camera-facing
   * quads sized from the distance to the camera, so off the view axis they draw
   * larger than `fontPx` by distance / depth; the box follows.
   */
  private boxAt(x: number, y: number, z: number, out: LabelBox): void {
    const cam = this.projCam!;
    const e = this.extent;
    _v.set(x, y, z);
    const dist = _v.distanceTo(cam.position);
    _v.y += e.lift;
    _v.applyMatrix4(cam.matrixWorldInverse);
    const depth = Math.max(1e-3, -_v.z);
    const px = this.fontPx * ((cam as THREE.PerspectiveCamera).isPerspectiveCamera ? dist / depth : 1);
    _v.applyMatrix4(cam.projectionMatrix);
    const cx = (_v.x * 0.5 + 0.5) * this.projW;
    const cy = (0.5 - _v.y * 0.5) * this.projH;
    const half = (e.widthEm * 0.5 + LABEL_GAP_EM) * px;
    out.x0 = cx - half; out.x1 = cx + half;
    out.y0 = cy - (e.upEm + LABEL_GAP_EM) * px; out.y1 = cy + (e.downEm + LABEL_GAP_EM) * px;
  }

  /** Box of a node's label, CSS px. Valid after `run`. */
  readonly nodeBox = (i: number, out: LabelBox): void => {
    const e = this.extent;
    e.lift = 0; e.upEm = 1; e.downEm = 0;
    if (this.measure) this.measure.node(i, this.bits[i], e);
    else e.widthEm = Math.min(ESTIMATED_MAX_EM, String(this.nodes[i].label || this.nodes[i].id).length * ESTIMATED_EM_PER_CHAR);
    this.boxAt(this.world[i * 3], this.world[i * 3 + 1], this.world[i * 3 + 2], out);
  };
  /** Box of a community name moved up by `shiftEm`; far outside the view when behind the camera. */
  private readonly nameBox = (j: number, shiftEm: number, out: LabelBox): void => {
    const n = this.names[j];
    const cam = this.projCam!;
    if (_v.set(n.x, n.y, n.z).applyMatrix4(cam.matrixWorldInverse).z > -1e-3) {
      out.x0 = out.x1 = out.y0 = out.y1 = -1e6;
      return;
    }
    const e = this.extent;
    e.lift = 0; e.upEm = 1; e.downEm = 0; e.widthEm = n.text.length * ESTIMATED_EM_PER_CHAR;
    this.measure?.name(j, e);
    e.upEm += shiftEm; e.downEm -= shiftEm;
    this.boxAt(n.x, n.y, n.z, out);
  };
  /** Box of a cluster label, CSS px. Valid after `run`. */
  readonly clusterBox = (j: number, out: LabelBox): void => {
    const e = this.extent;
    e.lift = 0; e.upEm = 1; e.downEm = 0; e.widthEm = ESTIMATED_MAX_EM;
    this.measure?.cluster(j, e);
    const c = this._clusters;
    this.boxAt(c.x[j], c.y[j], c.z[j], out);
  };
  /** Visit the box of every label of the last run's selection. */
  eachPlaced(visit: (x0: number, y0: number, x1: number, y1: number) => void): void {
    const s = this._selection;
    const b = this.placed;
    for (let k = 0; k < s.count; k++) { this.nodeBox(s.nodes[k], b); visit(b.x0, b.y0, b.x1, b.y1); }
    for (let k = 0; k < s.nameCount; k++) { this.nameBox(s.names[k], s.nameShiftEm[k], b); visit(b.x0, b.y0, b.x1, b.y1); }
    for (let k = 0; k < s.clusterCount; k++) { this.clusterBox(s.clusters[k], b); visit(b.x0, b.y0, b.x1, b.y1); }
  }
  private readonly placed: LabelBox = { x0: 0, y0: 0, x1: 0, y1: 0 };
  private _selection: LabelSelection = createLabelSelection(0);
  private rankKey: { nodes: unknown; map: unknown; cc: unknown; analytics: unknown } = { nodes: null, map: null, cc: null, analytics: null };
  private lastRunMs = -Infinity;
  private lastMaskVersion = -1;
  private wasMoving = false;
  /** 'centrality' or 'degree': what the ranking used last. */
  prioritySource: 'centrality' | 'degree' = 'degree';

  get selection(): LabelSelection { return this._selection; }
  /** Cluster label candidates of the last run; selection.clusters indexes them. */
  get clusters(): ClusterCandidates { return this._clusters; }
  /** Render index of a selected local node. */
  renderIndexOf(local: number): number { return this.renderIndex[local]; }
  screenX(local: number): number { return this.sx[local]; }
  screenY(local: number): number { return this.sy[local]; }

  /**
   * True when a refresh is due: the cadence elapsed, the camera just stopped,
   * or the mask changed. Call every frame with whether the camera is moving.
   */
  due(nowMs: number, cameraMoving: boolean): boolean {
    const stopped = this.wasMoving && !cameraMoving;
    this.wasMoving = cameraMoving;
    if (cameraMoving) return false;
    return stopped || nowMs - this.lastRunMs >= LABEL_REFRESH_MS || highlightMask.version !== this.lastMaskVersion;
  }

  private ensure(n: number, cap: number): void {
    if (this.renderIndex.length < n) {
      this.renderIndex = new Int32Array(n);
      this.priority = new Float32Array(n);
      this.bits = new Uint8Array(n);
      this.sx = new Float32Array(n);
      this.sy = new Float32Array(n);
      this.onScreen = new Uint8Array(n);
      this.mark = new Uint8Array(n);
      this.world = new Float32Array(n * 3);
      this.rankKey.nodes = null;
    }
    if (this._selection.nodes.length < cap) this._selection = createLabelSelection(cap);
  }

  run(
    nowMs: number,
    nodes: readonly GraphNode[],
    nodeIdToIndexMap: ReadonlyMap<string, number>,
    connectionCountMap: ReadonlyMap<string, number>,
    positions: Float32Array | null | undefined,
    camera: THREE.Camera,
    view: { width: number; height: number },
    budgets: LabelBudgets,
    fontPx: number,
    /** ADR-2186 D2: clusters closer than this to the camera get no cluster label (0 = always). */
    clusterMinDistance = 0,
    measure: LabelMeasure | null = null,
    names: readonly GroupName[] = [],
    /** Overlays covering part of the view, view px. */
    covered: readonly LabelBox[] | null = null,
  ): LabelSelection {
    this.nodes = nodes; this.names = names; this.measure = measure; this.fontPx = fontPx;
    this.lastRunMs = nowMs;
    this.lastMaskVersion = highlightMask.version;
    const n = nodes.length;
    this.ensure(n, Math.max(0, budgets.budget) + Math.max(0, budgets.dynamicBudget) + Math.max(0, budgets.selectedBudget) + 2);

    // Ranking: only when the population, the index, degrees or analytics change.
    const analytics = nodeAnalyticsStore.getIndexedBuffer(nodeIdToIndexMap as Map<string, number>);
    const k = this.rankKey;
    if (k.nodes !== nodes || k.map !== nodeIdToIndexMap || k.cc !== connectionCountMap || k.analytics !== analytics) {
      k.nodes = nodes; k.map = nodeIdToIndexMap; k.cc = connectionCountMap; k.analytics = analytics;
      for (let i = 0; i < n; i++) this.renderIndex[i] = nodeIdToIndexMap.get(String(nodes[i].id)) ?? -1;
      this.prioritySource = labelPriorities(
        this.renderIndex, n, (i) => connectionCountMap.get(String(nodes[i].id)) ?? 0, analytics, this.priority,
      );
      this.order = rankByPriority(this.priority, n);
      assignGroups(this.renderIndex, n, analytics, this.groups);
    }

    // Projection + bits.
    const mask = highlightMask.getMask();
    const W = view.width || 1;
    const H = view.height || 1;
    camera.updateMatrixWorld();
    for (let i = 0; i < n; i++) {
      const ri = this.renderIndex[i];
      this.bits[i] = ri >= 0 && ri < mask.length ? mask[ri] : 0;
      let x: number, y: number, z: number;
      if (positions && ri >= 0 && ri * 3 + 2 < positions.length) {
        x = positions[ri * 3]; y = positions[ri * 3 + 1]; z = positions[ri * 3 + 2];
      } else {
        const p = nodes[i].position;
        x = p?.x ?? 0; y = p?.y ?? 0; z = p?.z ?? 0;
      }
      this.world[i * 3] = x; this.world[i * 3 + 1] = y; this.world[i * 3 + 2] = z;
      _v.set(x, y, z).project(camera);
      const on = _v.z < 1 && _v.z > -1 && _v.x >= -1 && _v.x <= 1 && _v.y >= -1 && _v.y <= 1;
      this.onScreen[i] = on ? 1 : 0;
      this.sx[i] = (_v.x * 0.5 + 0.5) * W;
      this.sy[i] = (0.5 - _v.y * 0.5) * H;
    }

    this.projCam = camera; this.projW = W; this.projH = H;
    const cp = camera.position;
    computeClusterCandidates({
      count: n, groups: this.groups, order: this.order, bits: this.bits, world: this.world,
      camX: cp.x, camY: cp.y, camZ: cp.z, minDistance: clusterMinDistance, project: this.project,
    }, this.clusterScratch, this._clusters);

    return selectLabels({
      count: n, order: this.order, priority: this.priority, bits: this.bits,
      sx: this.sx, sy: this.sy, onScreen: this.onScreen, viewWidth: W, viewHeight: H,
      boxOf: this.nodeBox,
      covered,
      focalPx: FOCAL_RING_PX / 2,
      names: { count: names.length, boxOf: this.nameBox },
      clusters: { count: this._clusters.count, sx: this._clusters.sx, sy: this._clusters.sy, boxOf: this.clusterBox },
      // Finer than a label, so a box marks little more than it covers.
      cellW: Math.max(6, fontPx), cellH: Math.max(4, fontPx * 0.5),
    }, budgets, this.grid, this.mark, this._selection);
  }
}

/** World units per CSS px at `distance` for a perspective camera (labels sized in px). */
export function worldPerPx(camera: THREE.Camera, distance: number, viewHeightPx: number): number {
  const p = camera as THREE.PerspectiveCamera;
  if (!p.isPerspectiveCamera || !(viewHeightPx > 0)) return 0.01;
  return (2 * Math.tan((p.fov * Math.PI) / 360) * Math.max(distance, 1e-3)) / viewHeightPx;
}

/**
 * The world-unit font size `labels.maxLabelWidth` was calibrated against
 * before ADR-2186 sized labels in px (`desktopFontSize` default 0.4): the
 * stored width is in units of 1/0.4 em, so the default 5.0 ≈ 12.5 em.
 */
const LEGACY_LABEL_FONT_SIZE = 0.4;

/**
 * Glyph-layout wrap width (world units) for a line of `fontSize` world units.
 * Scales with the font, so a label truncates at the same number of ems near
 * or far; a fixed world width (the pre-ADR-2186 behaviour) is narrower than
 * one glyph once labels are px-sized at overview distance, and no label draws.
 */
export function labelMaxWidth(maxLabelWidth: number, fontSize: number): number {
  return (maxLabelWidth / LEGACY_LABEL_FONT_SIZE) * fontSize;
}
