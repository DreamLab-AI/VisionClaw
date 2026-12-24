/**
 * The desktop overview layer (ADR-2179..2183): screen-space edges and node
 * sprites over one GPU node source.
 *
 * - Owns the NodePositionTexture and refreshes it after the edge pass
 *   (priority −0.4) from the drawn positions and the highlight mask; it
 *   uploads only when either changed, so a settled graph does no per-node or
 *   per-edge CPU work.
 * - Overview edges (ADR-2181): the renderable edge plan (useEdgeBufferComputation),
 *   capacity from `graphView.overviewEdges.capacity` via
 *   resolveOverviewEdgeCapacity, the heaviest edges kept when truncated, and
 *   {capacity, drawn, total, truncated} published for the in-canvas notice.
 * - Overview sprites (ADR-2182): OverviewNodes mirrors the knowledge gem mesh.
 *
 * Exposes the position texture through OverviewTextureContext so the inferred
 * edges draw on the same path.
 */
import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef } from 'react';
import type * as THREE from 'three';
import { clearOverviewFaults, setOverviewPositions } from './overviewLive';
import { useFrame } from '@react-three/fiber';
import { useSettingsStore } from '../../../store/settingsStore';
import { DEFAULT_EDGES_SETTINGS, DEFAULT_GRAPH_VIEW } from '../../../api/settings/defaults';
import type { GraphViewSettings } from '../../settings/config/settings';
import { highlightLevel, highlightMask, HIGHLIGHT_LEVEL_GREYED } from '../state/highlightMask';
import { relationVisibility } from '../state/relationVisibility';
import { resolveOverviewEdgeCapacity } from '../state/overviewEdgeCapacity';
import type { EdgePlan } from '../hooks/edgeBufferPlan';
import type { GemNodesHandle } from '../components/GemNodes';
import { NodePositionTexture } from './nodePositionTexture';
import { selectDrawnEdges, overviewEdgeOpacity, EDGE_OPACITY_SLIDER_MAX } from './edgeStyle';
import { edgeAlphaScales, edgeGeometryStats, type EdgeGeometryStats } from './edgeDensity';
import { publishOverviewEdgeReport, resetOverviewEdgeReport } from './overviewEdgeStore';
import { OverviewEdgeLines, type OverviewEdgeData, type OverviewEdgeStyle } from './OverviewEdgeLines';
import { OverviewNodes } from './OverviewNodes';
import { useRefVersion } from '../hooks/useEdgePointsHolder';

/** Shortest time between two measurements of the edge geometry while positions move. */
const DENSITY_REMEASURE_MS = 1000;
/** The same when what is greyed out changed: the user did that and is watching. */
const DENSITY_MASK_REMEASURE_MS = 200;

/** Whether an edge is drawn normally: neither end greyed out, its relation not dimmed. */
export function litEdges(data: OverviewEdgeData): ((edge: number) => boolean) | undefined {
  const mask = highlightMask.getMask();
  const dimmed = data.typeIdx && data.types ? relationVisibility.mask(data.types) : null;
  if (highlightMask.presentFlags === 0 && !dimmed?.includes(1)) return undefined;
  const greyed = (i: number) => i < mask.length && highlightLevel(mask[i]) === HIGHLIGHT_LEVEL_GREYED;
  return (e) => !greyed(data.src[e]) && !greyed(data.tgt[e]) && !(dimmed && dimmed[data.typeIdx![e]]);
}

export const OverviewTextureContext = createContext<NodePositionTexture | null>(null);
export const useOverviewPositionTexture = () => useContext(OverviewTextureContext);

/** Resolve the stored graph-view settings with the shipped defaults under them. */
export function resolveGraphView(gv: Partial<GraphViewSettings> | undefined): GraphViewSettings {
  const d = DEFAULT_GRAPH_VIEW as unknown as GraphViewSettings;
  return {
    fitTarget: gv?.fitTarget ?? d.fitTarget,
    overviewEdges: { ...d.overviewEdges, ...(gv?.overviewEdges ?? {}) },
    nodes: { ...d.nodes, ...(gv?.nodes ?? {}) },
    explore: { ...d.explore, ...(gv?.explore ?? {}) },
    labels: { ...d.labels, ...(gv?.labels ?? {}) },
  };
}

interface Props {
  /** The edge plan holds typed arrays (one entry per edge): ref + version, never the plan as a prop. */
  planRef: React.RefObject<EdgePlan | null>;
  planVersion: number;
  nodePositionsRef: React.MutableRefObject<Float32Array | null>;
  nodeCount: number;
  /** The population drawn as sprites: the largest at knowledge-graph size (gemLod.spritePopulation). */
  spriteGemRef: React.RefObject<GemNodesHandle | null>;
  /** The other populations, drawn as gems at every distance. */
  otherGemRefs: readonly React.RefObject<GemNodesHandle | null>[];
  children?: React.ReactNode;
}

export const OverviewLayer: React.FC<Props> = ({ planRef, planVersion, nodePositionsRef, nodeCount, spriteGemRef, otherGemRefs, children }) => {
  const stored = useSettingsStore((s) => s.get<GraphViewSettings>('visualisation.graphView'));
  const gv = useMemo(() => resolveGraphView(stored), [stored]);
  const nodeSize = useSettingsStore((s) => s.get<number>('visualisation.graphs.knowledge.nodes.nodeSize')) ?? 1.0;
  const background = useSettingsStore((s) => s.get<string>('visualisation.rendering.backgroundColor')) ?? '#000000';

  const positions = useMemo(() => new NodePositionTexture(), []);
  useEffect(() => () => positions.dispose(), [positions]);

  // Edge geometry for the density-aware alpha: re-measured when the drawn set
  // changes, soon after what is greyed out changes, and at most once a second
  // while positions move.
  const densityRef = useRef<{ all: EdgeGeometryStats | null; lit: EdgeGeometryStats | null }>({ all: null, lit: null });
  const densityAge = useRef({ at: 0, data: null as OverviewEdgeData | null, mask: -1, relations: -1, stale: true });
  const edgeDataForDensity = useRef<OverviewEdgeData | null>(null);

  useFrame(() => {
    const p = nodePositionsRef.current;
    if (!p || nodeCount === 0) return;
    const age = densityAge.current;
    if (positions.update(p, nodeCount, highlightMask.getMask(), highlightMask.version)) age.stale = true;
    // GraphManager publishes nodePositionsRef only once the stream has delivered
    // non-zero positions, so from here the texture holds the real layout.
    setOverviewPositions(true);
    const data = edgeDataForDensity.current;
    const now = performance.now();
    const greying = highlightMask.version !== age.mask || relationVisibility.version !== age.relations;
    const wait = greying ? DENSITY_MASK_REMEASURE_MS : DENSITY_REMEASURE_MS;
    if (data !== age.data || ((age.stale || greying) && now - age.at >= wait)) {
      const all = data ? edgeGeometryStats(p, nodeCount, data) : null;
      const lit = data ? litEdges(data) : undefined;
      densityRef.current = { all, lit: data && lit ? edgeGeometryStats(p, nodeCount, data, lit) : all };
      densityAge.current = { at: now, data, mask: highlightMask.version, relations: relationVisibility.version, stale: false };
    }
  }, -0.4);
  useEffect(() => () => setOverviewPositions(false), []);

  // ADR-2181 D4: capacity from the data, heaviest first when the budget is short.
  const oe = gv.overviewEdges;
  const plan = planRef.current;
  const edgeData = useMemo<OverviewEdgeData | null>(() => {
    if (!plan || !oe.enabled) return null;
    const cap = resolveOverviewEdgeCapacity(oe.capacity, plan.count);
    const pick = cap.truncated ? selectDrawnEdges(plan.weights, plan.count, cap.capacity) : null;
    return { count: cap.drawn, src: plan.srcIdx, tgt: plan.tgtIdx, colors: plan.colors, weights: plan.weights, pick, typeIdx: plan.typeIdx, types: plan.types };
  }, [planVersion, oe.enabled, oe.capacity]);

  edgeDataForDensity.current = edgeData;
  const { ref: edgeDataRef, version: edgeDataVersion } = useRefVersion(edgeData);

  useEffect(() => {
    if (!plan || !oe.enabled) { resetOverviewEdgeReport(); return; }
    const cap = resolveOverviewEdgeCapacity(oe.capacity, plan.count);
    publishOverviewEdgeReport({ capacity: cap.capacity, drawn: cap.drawn, total: plan.count, truncated: cap.truncated });
  }, [planVersion, oe.enabled, oe.capacity]);
  useEffect(() => () => { resetOverviewEdgeReport(); clearOverviewFaults(); }, []);

  // ADR-2183 D3: the scene blends in linear space on both backends, so the
  // setting is used as is.
  const greyOpacity = gv.explore.greyoutOpacity;
  // The one Edge Opacity control (Look › Edges, and the chat) drives the
  // overview lines as well as the close-zoom tubes.
  const edgeOpacitySetting = useSettingsStore((s) => s.get<number>('visualisation.graphs.knowledge.edges.opacity'));
  const edgeOpacity = overviewEdgeOpacity(edgeOpacitySetting, DEFAULT_EDGES_SETTINGS.opacity);
  const edgeStyle = useMemo<OverviewEdgeStyle>(() => ({
    widthPx: oe.widthPx,
    maxWidthPx: oe.maxWidthPx,
    fadeNearPx: oe.fadeNearPx,
    fadeFarPx: oe.fadeFarPx,
    minOpacity: oe.minOpacity,
    opacity: edgeOpacity,
    greyoutOpacity: greyOpacity,
  }), [oe.widthPx, oe.maxWidthPx, oe.fadeNearPx, oe.fadeFarPx, oe.minOpacity, edgeOpacity, greyOpacity]);

  const alphaScale = useCallback((camera: THREE.Camera, viewHeightPx: number) => edgeAlphaScales(
    densityRef.current.all, densityRef.current.lit, {
      camera: camera.position,
      fovDeg: (camera as THREE.PerspectiveCamera).fov ?? 75,
      viewHeightPx,
      widthPx: oe.widthPx,
      setting: edgeOpacitySetting,
      settingDefault: DEFAULT_EDGES_SETTINGS.opacity,
      settingMax: EDGE_OPACITY_SLIDER_MAX,
      selection: positions.hasSelection,
    },
  ), [edgeOpacitySetting, oe.widthPx, positions]);

  const nodeStyle = useMemo(() => ({
    spriteSizePx: gv.nodes.spriteSizePx,
    nodeSize,
    greyoutOpacity: greyOpacity,
    background,
    halo: gv.nodes.bloomScope !== 'off',
  }), [gv.nodes.spriteSizePx, gv.nodes.bloomScope, nodeSize, greyOpacity, background]);

  return (
    <OverviewTextureContext.Provider value={positions}>
      <OverviewEdgeLines positions={positions} dataRef={edgeDataRef} dataVersion={edgeDataVersion} style={edgeStyle} visible={oe.enabled} publishLive alphaScale={alphaScale} />
      <OverviewNodes positions={positions} sourceRef={spriteGemRef} otherSourceRefs={otherGemRefs} style={nodeStyle} />
      {children}
    </OverviewTextureContext.Provider>
  );
};
