import React, { useRef, useMemo } from 'react';
import { useFrame, useThree } from '@react-three/fiber';
import * as THREE from 'three';
import { createGlyphAtlas, type GlyphAtlasResult } from '../../../rendering/text/GlyphAtlas';
import { layoutTextInline, LINE_SPACING } from '../../../rendering/text/textLayout';
import { createTextUniforms, createTslTextMaterial } from '../../../rendering/text/createTextMaterial';
import { debounceFault, onPipelineError, onRenderFault } from '../../../rendering/renderFaults';
import { isOverviewFaulted, markOverviewFault } from '../overview/overviewLive';
import type { Node as GraphNode } from '../managers/graphDataManager';
import type { GraphVisualMode } from '../hooks/useGraphVisualState';
import { nodeWorldScale } from '../utils/nodeScaling';
import type { GraphTypeVisualsSettings } from '../../settings/config/settings';

import { domainWords, getDomainColor } from '../utils/domainColors';
import { useSettingsStore } from '../../../store/settingsStore';
import type { GraphViewSettings } from '../../settings/config/settings';
import { DEFAULT_GRAPH_VIEW, DEFAULT_LABELS_SETTINGS, DEFAULT_NODES_SETTINGS } from '../../../api/settings/defaults';
import { nameplatesStand, reserveFocusLabel, reserveLabel, reserveLabelsBegin, reserveLabelsEnd, type FocusLabelBox } from '../../bots/nameplateTier';
import { occluderRects } from '../utils/sceneOccluders';
import { FOCAL_RING_PX } from '../../../rendering/materials/OverviewNodeMaterial';
import { LabelBudgetRunner, worldPerPx, labelMaxWidth, type LabelMeasure } from '../overview/labelRunner';
import { HIGHLIGHT_HOVERED, HIGHLIGHT_SELECTED, highlightMask } from '../state/highlightMask';
import { fitTitle, measureEm } from '../../../rendering/text/textLayout';
import { clusterLabelText } from '../overview/clusterLabels';
import { groupNames } from '../overview/groupNames';
import { linkWords, SOURCE_COLOUR, type NodeDistances } from '../paths/pathStore';
import { glyphCapacityFor, type LabelBudgets } from '../overview/labelBudget';

/** ADR-2186 label settings, defaults under the stored values. */
function useLabelBudgets(): LabelBudgets & { fontPx: number; clusterMinDistance: number } {
  const l = useSettingsStore(s => s.get<GraphViewSettings['labels']>('visualisation.graphView.labels'));
  // ADR-2186 D2: cluster labels at overview zoom = beyond the gem LOD distance.
  const lod = useSettingsStore(s => s.get<number>('visualisation.graphView.nodes.gemLodDistance'));
  const d = DEFAULT_GRAPH_VIEW.labels;
  const clusterMinDistance = lod ?? DEFAULT_GRAPH_VIEW.nodes.gemLodDistance;
  return React.useMemo(() => ({
    budget: l?.budget ?? d.budget,
    dynamicBudget: l?.dynamicBudget ?? d.dynamicBudget,
    selectedBudget: l?.selectedBudget ?? d.selectedBudget,
    fontPx: l?.fontPx ?? d.fontPx,
    clusterMinDistance,
  }), [l?.budget, l?.dynamicBudget, l?.selectedBudget, l?.fontPx, d.budget, d.dynamicBudget, d.selectedBudget, d.fontPx, clusterMinDistance]);
}

/** Nodes the user is on: only these carry metadata lines. */
const METADATA_BITS = HIGHLIGHT_SELECTED | HIGHLIGHT_HOVERED;

/**
 * One title colour for every node: the node's own colour already says what it
 * is, and a domain-tinted title falls below readable contrast on the backdrop.
 * The server stores its old grey default as if a user had picked it, so that
 * one value reads as "not set"; any other stored colour is kept.
 */
const LABEL_TITLE_COLOR = DEFAULT_LABELS_SETTINGS.textColor;
const RETIRED_DEFAULT_TITLE_COLOR = '#676565';
export function titleColor(stored: string | undefined): string {
  return stored && stored.toLowerCase() !== RETIRED_DEFAULT_TITLE_COLOR ? stored : LABEL_TITLE_COLOR;
}

/** Cluster labels: a touch larger than node titles, a cool tint (ADR-2186 D2). */
const CLUSTER_FONT_SCALE = 1.25;
const CLUSTER_LABEL_COLOR = '#9fd3ff';

/** Community names: the largest text in the scene, in the community's colour (ADR-2206 D6). */
const NAME_FONT_SCALE = 1.4;
const NO_NODES: GraphNode[] = [];

/** The cluster labels of the runner's last selection, as label lines + world centroid. */
function forEachClusterLabel(
  runner: LabelBudgetRunner, nodes: readonly GraphNode[], fontSize: number,
  fn: (line: LabelLine, x: number, y: number, z: number, sx: number, sy: number) => void,
): void {
  const sel = runner.selection;
  const c = runner.clusters;
  for (let k = 0; k < sel.clusterCount; k++) {
    const j = sel.clusters[k];
    const top = nodes[c.top[j]];
    const name = top ? String(top.label || top.id) : `Cluster ${c.id[j]}`;
    fn({ text: clusterLabelText(name, c.members[j]), color: CLUSTER_LABEL_COLOR, fontSize: fontSize * CLUSTER_FONT_SCALE },
      c.x[j], c.y[j], c.z[j], c.sx[j], c.sy[j]);
  }
}

/** Font size factor of the title line relative to the metadata lines' base. */
const META_SCALE = 0.8;

const getQualityStars = (quality?: number | string): string => {
  if (quality === undefined || quality === null) return '';
  const score = typeof quality === 'string' ? parseFloat(quality) : quality;
  if (isNaN(score)) return '';
  const normalized = score <= 1 ? score * 5 : Math.min(score, 5);
  const filled = Math.round(normalized);
  return '\u2605'.repeat(filled) + '\u2606'.repeat(5 - filled);
};

const getRecencyText = (lastModified?: string | number | Date): string => {
  if (!lastModified) return '';
  const modDate = lastModified instanceof Date ? lastModified : new Date(lastModified);
  if (isNaN(modDate.getTime())) return '';
  const diffMs = Date.now() - modDate.getTime();
  if (diffMs < 0) return 'Updated just now';
  const minutes = Math.floor(diffMs / 60000);
  if (minutes < 1) return 'Updated just now';
  if (minutes < 60) return `Updated ${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `Updated ${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `Updated ${days}d ago`;
  const months = Math.floor(days / 30);
  if (months < 12) return `Updated ${months}mo ago`;
  return `Updated ${Math.floor(months / 12)}y ago`;
};

const getRecencyColor = (lastModified?: string | number | Date): string => {
  if (!lastModified) return '#666666';
  const modDate = lastModified instanceof Date ? lastModified : new Date(lastModified);
  if (isNaN(modDate.getTime())) return '#666666';
  const diffDays = (Date.now() - modDate.getTime()) / 86400000;
  if (diffDays < 1) return '#4FC3F7';
  if (diffDays < 7) return '#81C784';
  if (diffDays < 30) return '#FFD54F';
  if (diffDays < 90) return '#FFB74D';
  return '#90A4AE';
};

const ONTOLOGY_DEPTH_HEX = ['#FF6B6B', '#FFD93D', '#4ECDC4', '#AA96DA', '#95E1D3'];
const getOntologyDepthHex = (depth: number): string =>
  ONTOLOGY_DEPTH_HEX[Math.min(depth, ONTOLOGY_DEPTH_HEX.length - 1)];

const getOntologyCategory = (node: GraphNode): 'class' | 'property' | 'instance' => {
  const meta = node.metadata ?? {};
  const role = meta.role ?? meta.type ?? '';
  const rawNodeType = (node as unknown as { nodeType?: string }).nodeType;
  if (role === 'property' || rawNodeType === 'property') return 'property';
  if (role === 'instance' || rawNodeType === 'instance') return 'instance';
  return 'class';
};

const ONTOLOGY_CATEGORY_DISPLAY: Record<string, string> = {
  class: '\u25C9 Class', property: '\u25C7 Property', instance: '\u25CB Instance',
};

const AGENT_STATUS_HEX: Record<string, string> = {
  active: '#2ECC71', busy: '#F39C12', idle: '#95A5A6', error: '#E74C3C', queen: '#FFD700',
};
const getAgentStatusHex = (status?: string): string =>
  AGENT_STATUS_HEX[status ?? 'idle'] ?? '#95A5A6';

// --- End metadata overlay helpers ---

interface LabelLine {
  text: string;
  color: string;
  fontSize: number;
}

/** Minimal hierarchy node shape */
interface HierarchyNodeLike {
  depth?: number;
  childIds: string[];
}

export interface InstancedLabelsProps {
  nodes: GraphNode[];
  nodeIdToIndexMap: Map<string, number>;
  nodePositionsRef?: React.MutableRefObject<Float32Array | null>;
  labelPositionsRef: React.MutableRefObject<Array<{ x: number; y: number; z: number }>>;
  settings: Record<string, unknown> | undefined;
  graphMode: GraphVisualMode;
  perNodeVisualModeMap: Map<string, GraphVisualMode>;
  connectionCountMap: Map<string, number>;
  hierarchyMap: Map<string, HierarchyNodeLike>;
  graphTypeVisuals: GraphTypeVisualsSettings | undefined;
  distances: NodeDistances | null;
}

/** Hard ceiling of the glyph buffer; the live size is glyphCapacityFor(budgets) (ADR-2186 D1). */
const MAX_GLYPHS = 32768;
const _tempVec3 = new THREE.Vector3();
const _tempColor = new THREE.Color();
const _focusAt = new THREE.Vector3();


// Build label lines for a node (pure function, extracted from GraphManager NodeLabels useMemo)
export function buildLabelLines(
  node: GraphNode,
  mode: GraphVisualMode,
  labelText: string,
  textColor: string,
  fontSize: number,
  metaFontSize: number,
  showMetadata: boolean,
  connectionCountMap: Map<string, number>,
  hierarchyMap: Map<string, HierarchyNodeLike>,
  distances: NodeDistances | null,
): LabelLine[] {
  const lines: LabelLine[] = [];

  if (distances) {
    const hops = distances.hops.get(String(node.id));
    lines.push({ text: labelText, color: textColor, fontSize });
    lines.push({
      text: hops === undefined ? 'not joined' : hops === 0 ? 'start' : `${linkWords(hops)} away`,
      color: hops === undefined ? '#B0BEC5' : hops === 0 ? SOURCE_COLOUR : '#FFFFFF', fontSize: fontSize * 0.7,
    });
    return lines;
  }

  if (mode === 'knowledge_graph') {
    const sourceDomain = node.metadata?.source_domain ?? '';
    const domainColor = getDomainColor(sourceDomain);
    const qualityStars = getQualityStars(node.metadata?.quality ?? node.metadata?.quality_score);
    const connectionCount = connectionCountMap.get(node.id) ?? 0;
    const recencyField = node.metadata?.lastModified ?? node.metadata?.last_modified ?? node.metadata?.updated_at;
    const recencyText = getRecencyText(recencyField);
    const recencyColor = getRecencyColor(recencyField);

    const line2Parts: string[] = [];
    if (sourceDomain) line2Parts.push(`\u25CF ${domainWords(sourceDomain)}`);
    if (qualityStars) line2Parts.push(qualityStars);
    const line2 = line2Parts.join('  ');
    const line3 = `\u27E8${connectionCount} link${connectionCount !== 1 ? 's' : ''}\u27E9`;

    lines.push({ text: labelText, color: textColor, fontSize });
    if (showMetadata && line2) lines.push({ text: line2, color: sourceDomain ? domainColor : '#B0BEC5', fontSize: metaFontSize });
    if (showMetadata) lines.push({ text: line3, color: '#B0BEC5', fontSize: metaFontSize * 0.9 });
    if (showMetadata && recencyText) lines.push({ text: recencyText, color: recencyColor, fontSize: metaFontSize * 0.85 });
  } else if (mode === 'ontology') {
    const depth = node.metadata?.hierarchyDepth ?? node.metadata?.depth;
    const instanceCount = node.metadata?.instanceCount;
    const category = getOntologyCategory(node);
    const categoryDisplay = ONTOLOGY_CATEGORY_DISPLAY[category];
    const depthColor = getOntologyDepthHex(depth ?? 0);
    const violations = node.metadata?.violations ?? 0;
    // Only what the server sent: a class without these fields is not a root with no instances.
    const depthLine = [
      depth !== undefined && `\u21B3 Depth ${depth}`,
      instanceCount !== undefined && `${instanceCount} instance${Number(instanceCount) !== 1 ? 's' : ''}`,
    ].filter(Boolean).join(' \u00B7 ');
    const constraintLine = violations > 0
      ? `\u26A0 ${violations} violation${violations !== 1 ? 's' : ''}`
      : (node.metadata?.constraintValid !== undefined ? '\u2713 Valid' : '');
    const constraintColor = violations > 0 ? '#F39C12' : '#2ECC71';

    lines.push({ text: labelText, color: textColor, fontSize });
    if (showMetadata && depthLine) lines.push({ text: depthLine, color: depthColor, fontSize: metaFontSize });
    if (showMetadata) lines.push({ text: categoryDisplay, color: '#B0BEC5', fontSize: metaFontSize * 0.9 });
    if (showMetadata && constraintLine) lines.push({ text: constraintLine, color: constraintColor, fontSize: metaFontSize * 0.85 });
  } else if (mode === 'agent') {
    const agentType = (node.metadata?.agentType ?? node.metadata?.type ?? 'unknown').toUpperCase();
    const status = node.metadata?.status ?? 'idle';
    const statusColor = getAgentStatusHex(status);
    const { health, tokenRate } = node.metadata ?? {};
    const activeTasks = node.metadata?.tasksActive ?? node.metadata?.tasks;
    const statusLabel = status.charAt(0).toUpperCase() + status.slice(1);
    // Only what was told: an unknown figure is left out.
    const agentLine2 = `\u25CF ${statusLabel}${health == null ? '' : `  \u2665 ${health}%`}`;
    const agentLine3 = [
      tokenRate == null ? '' : `\u26A1 ${tokenRate} tok/min`,
      activeTasks == null ? '' : `${activeTasks} task${Number(activeTasks) !== 1 ? 's' : ''}`,
    ].filter(Boolean).join(' \u00B7 ');

    lines.push({ text: agentType, color: textColor, fontSize });
    if (showMetadata) lines.push({ text: agentLine2, color: statusColor, fontSize: metaFontSize });
    if (showMetadata && agentLine3) lines.push({ text: agentLine3, color: '#B0BEC5', fontSize: metaFontSize * 0.9 });
  } else {
    lines.push({ text: labelText, color: textColor, fontSize });
  }

  return lines;
}

// ===== Instanced glyph labels =====
// ADR-2186 D4: labels are instanced glyph quads with one TSL material
// (createTslTextMaterial), compiled by WebGPURenderer for either backend. There
// is no DOM label layer: while the material builds no labels draw, and a
// failed build or faulting draw hides them and reports a `labels` fault on the
// canvas notice (overviewLive, OverviewEdgeNotice).


/**
 * Phase 6 (ADR-04 D7 / T4): the wrapper forwards through an intermediate
 * `InstancedLabelsProps`-typed object literal. A missing field in the
 * literal is a TypeScript compile error (the object literal is annotated
 * with the full prop type, so any missing required field fails strict
 * type-checking). This prevents the historical class of "forgot to forward
 * nodePositionsRef" bugs that caused labels to lag behind SAB positions.
 */
export const InstancedLabels: React.FC<InstancedLabelsProps> = (props) => {
  // Build a fully-typed forwarding object. TypeScript enforces that every
  // required InstancedLabelsProps field is present on this literal.
  const forwardedProps: InstancedLabelsProps = {
    nodes: props.nodes,
    nodeIdToIndexMap: props.nodeIdToIndexMap,
    nodePositionsRef: props.nodePositionsRef,
    labelPositionsRef: props.labelPositionsRef,
    settings: props.settings,
    graphMode: props.graphMode,
    perNodeVisualModeMap: props.perNodeVisualModeMap,
    connectionCountMap: props.connectionCountMap,
    hierarchyMap: props.hierarchyMap,
    graphTypeVisuals: props.graphTypeVisuals,
    distances: props.distances,
  };

  return <InstancedLabelsGlyph {...forwardedProps} />;
};

// The wrapper `InstancedLabels` builds a typed forwarding object so missing
// props are compile errors (ADR-04 D7). The runtime guard below (for
// `nodePositionsRef` absent) remains as a developer sanity check that emits a
// single warn.
type GlyphProps = InstancedLabelsProps;

const InstancedLabelsGlyph: React.FC<GlyphProps> = ({
  nodes: allNodes, nodeIdToIndexMap, nodePositionsRef, labelPositionsRef,
  settings, graphMode, perNodeVisualModeMap, connectionCountMap,
  hierarchyMap, graphTypeVisuals, distances,
}) => {
  const { camera, size, gl } = useThree();
  const meshRef = useRef<THREE.Mesh>(null);
  const budgets = useLabelBudgets();
  const runnerRef = useRef(new LabelBudgetRunner());
  // ADR-2186 D1: the glyph buffer is sized from the budget, not MAX_GLYPHS.
  const glyphCap = Math.min(MAX_GLYPHS, glyphCapacityFor(budgets));
  const frameCountRef = useRef(0);
  const diagLoggedRef = useRef(false);
  const prevCameraRef = useRef({
    x: 0, y: 0, z: 0,
    qx: 0, qy: 0, qz: 0, qw: 1,
  });
  const motionStateRef = useRef({ lastFastTime: 0 });

  // Per-node glyph tracking: for each visible node, store the glyph index range
  // and the Y offset so positions can be patched every frame without full layout rebuild.
  const nodeGlyphMapRef = useRef<Array<{
    nodeId: string;
    physicsIndex: number;     // index into labelPositionsRef
    glyphStart: number;       // first glyph index in the attribute buffers
    glyphCount: number;       // number of glyphs for this node
    labelOffsetY: number;     // Y offset above node center
  }>>([]);

  /** Fitted titles by local node index; width measurement is the costly part of a collision box. */
  const titleCacheRef = useRef<{ nodes: unknown; maxEm: number; titles: Map<number, { text: string; em: number }> }>({ nodes: null, maxEm: 0, titles: new Map() });

  // Create atlas, material, and geometry once
  const { geometry, uniforms, atlas } = useMemo(() => {
    const a = createGlyphAtlas();
    // Fresh uniforms; the TSL material binds to this geometry and is built below.
    const uniforms = createTextUniforms(a.texture);

    // Unit quad: two triangles, 4 vertices with positions in 0..1
    const geo = new THREE.InstancedBufferGeometry();
    const quadPositions = new Float32Array([
      0, 0, 0,  1, 0, 0,  1, 1, 0,  0, 1, 0,
    ]);
    const quadIndices = new Uint16Array([0, 1, 2, 0, 2, 3]);
    geo.setIndex(new THREE.BufferAttribute(quadIndices, 1));
    geo.setAttribute('position', new THREE.BufferAttribute(quadPositions, 3));

    // Pre-allocate instanced attributes for MAX_GLYPHS
    const aLabelPos = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap * 3), 3);
    const aLocalOffset = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap * 2), 2);
    const aScale = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap * 2), 2);
    const aUVRect = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap * 4), 4);
    const aColor = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap * 3), 3);
    const aOpacity = new THREE.InstancedBufferAttribute(new Float32Array(glyphCap), 1);

    aLabelPos.setUsage(THREE.DynamicDrawUsage);
    aLocalOffset.setUsage(THREE.DynamicDrawUsage);
    aScale.setUsage(THREE.DynamicDrawUsage);
    aUVRect.setUsage(THREE.DynamicDrawUsage);
    aColor.setUsage(THREE.DynamicDrawUsage);
    aOpacity.setUsage(THREE.DynamicDrawUsage);

    geo.setAttribute('aLabelPos', aLabelPos);
    geo.setAttribute('aLocalOffset', aLocalOffset);
    geo.setAttribute('aScale', aScale);
    geo.setAttribute('aUVRect', aUVRect);
    geo.setAttribute('aColor', aColor);
    geo.setAttribute('aOpacity', aOpacity);

    geo.instanceCount = 0;

    return { geometry: geo, uniforms, atlas: a };
  }, [glyphCap]);

  // Dispose on unmount
  React.useEffect(() => {
    return () => {
      geometry.dispose();
    };
  }, [geometry]);

  // ADR-2186 D4: the glyph material for the live renderer. WebGL uses the
  // GLSL one at once; WebGPU builds the TSL twin, and reports 'failed' (the
  // DOM fallback takes over) if it cannot.
  // A TSL material is paired with the geometry it binds: after a glyphCap
  // change the new geometry never draws with the previous material.
  const [tslBuilt, setTslBuilt] = React.useState<{ material: THREE.Material; geometry: THREE.InstancedBufferGeometry } | null>(null);
  const material = tslBuilt && tslBuilt.geometry === geometry ? tslBuilt.material : null;
  React.useEffect(() => {
    let cancelled = false;
    let built: THREE.Material | null = null;
    createTslTextMaterial(uniforms, geometry).then((m) => {
      if (cancelled) { m.dispose(); return; }
      built = m;
      setTslBuilt({ material: m, geometry });
    }).catch((err) => {
      if (cancelled) return;
      console.warn('[InstancedLabels] glyph material failed to build; labels hidden:', err);
      markOverviewFault('labels', err instanceof Error ? err.message : String(err));
    });
    return () => { cancelled = true; built?.dispose(); setTslBuilt(null); };
  }, [uniforms, geometry]);

  // A draw that throws (renderObject guard) or a shader that fails on the GPU
  // hides the labels and reports the fault.
  React.useEffect(() => {
    const mesh = meshRef.current;
    if (!mesh || !material) return;
    const fault = (err: unknown) => {
      mesh.visible = false;
      console.warn('[InstancedLabels] glyph draw faulted; labels hidden:', err);
      markOverviewFault('labels', err instanceof Error ? err.message : String(err));
    };
    onRenderFault(mesh, debounceFault(fault));
    onPipelineError(material, fault);
    return () => { onRenderFault(mesh, null); onPipelineError(material, null); };
  }, [material]);

  /** The selected node's block, in world units: where no agent's name may stand. */
  const focusBlockRef = useRef<{ at: THREE.Vector3; physicsIndex: number; offsetY: number; half: number; up: number; down: number } | null>(null);
  const focusRectRef = useRef<FocusLabelBox>({ left: 0, right: 0, top: 0, bottom: 0 });

  // Priority 0 (default): runs after GraphManager (-2) and GemNodes (-1),
  // ensuring nodePositionsRef.current is populated for this frame.
  useFrame(() => {
    const mesh = meshRef.current;
    if (!mesh) return;
    if (isOverviewFaulted('labels')) { mesh.visible = false; return; }

    // --- Camera uniforms (always needed for billboard orientation) ---
    camera.updateMatrixWorld();
    uniforms.uCamRight.value.setFromMatrixColumn(camera.matrixWorld, 0);
    uniforms.uCamUp.value.setFromMatrixColumn(camera.matrixWorld, 1);

    // --- Camera motion detection: re-selection waits until the camera rests ---
    frameCountRef.current++;
    const prev = prevCameraRef.current;
    const cdx = camera.position.x - prev.x;
    const cdy = camera.position.y - prev.y;
    const cdz = camera.position.z - prev.z;
    const posDelta = Math.sqrt(cdx * cdx + cdy * cdy + cdz * cdz);
    const rotDot = Math.abs(
      camera.quaternion.x * prev.qx + camera.quaternion.y * prev.qy +
      camera.quaternion.z * prev.qz + camera.quaternion.w * prev.qw
    );
    const rotDelta = 1.0 - rotDot;
    prev.x = camera.position.x; prev.y = camera.position.y; prev.z = camera.position.z;
    prev.qx = camera.quaternion.x; prev.qy = camera.quaternion.y;
    prev.qz = camera.quaternion.z; prev.qw = camera.quaternion.w;
    const cameraMovingFast = posDelta > 0.5 || rotDelta > 0.001;

    const now = performance.now();
    if (cameraMovingFast) motionStateRef.current.lastFastTime = now;
    // ADR-2186 D5: label selection at ~4 Hz and on camera stop, never per frame.
    const labelDue = runnerRef.current.due(now, cameraMovingFast || now - motionStateRef.current.lastFastTime < 150);
    // --- EVERY FRAME: patch label world positions from the drawn array, so the glyphs
    // already laid out stay on their nodes while the camera moves ---
    const labelPosAttr = geometry.getAttribute('aLabelPos') as THREE.InstancedBufferAttribute;
    const labelPosArr = labelPosAttr.array as Float32Array;
    const nodeMap = nodeGlyphMapRef.current;

    const rawPositions = nodePositionsRef?.current;
    // Phase 6 (ADR-04 D7): single warn if the runtime fallback fires —
    // means upstream forgot to forward nodePositionsRef. Should never happen
    // in practice because the wrapper enforces it at compile time.
    if (!rawPositions && !diagLoggedRef.current && nodeMap.length > 0) {
      console.warn(
        '[InstancedLabels] nodePositionsRef absent — falling back to labelPositionsRef. ' +
        'This is a bug upstream: the parent should always forward nodePositionsRef.'
      );
      diagLoggedRef.current = true;
    }
    if (nodeMap.length > 0 && rawPositions && rawPositions.length > 0) {
      for (const entry of nodeMap) {
        if (entry.physicsIndex < 0) continue;
        const pi3 = entry.physicsIndex * 3;
        if (pi3 + 2 >= rawPositions.length) continue;
        const wx = rawPositions[pi3];
        const wy = rawPositions[pi3 + 1] + entry.labelOffsetY;
        const wz = rawPositions[pi3 + 2];
        for (let g = entry.glyphStart; g < entry.glyphStart + entry.glyphCount; g++) {
          const i3 = g * 3;
          labelPosArr[i3] = wx;
          labelPosArr[i3 + 1] = wy;
          labelPosArr[i3 + 2] = wz;
        }
      }
      labelPosAttr.needsUpdate = true;
    } else if (nodeMap.length > 0) {
      const currentLabelPositions = labelPositionsRef.current;
      if (currentLabelPositions.length > 0) {
        for (const entry of nodeMap) {
          const pos = currentLabelPositions[entry.physicsIndex];
          if (!pos) continue;
          const wx = pos.x;
          const wy = pos.y + entry.labelOffsetY;
          const wz = pos.z;
          for (let g = entry.glyphStart; g < entry.glyphStart + entry.glyphCount; g++) {
            const i3 = g * 3;
            labelPosArr[i3] = wx;
            labelPosArr[i3 + 1] = wy;
            labelPosArr[i3 + 2] = wz;
          }
        }
        labelPosAttr.needsUpdate = true;
      }
    }

    // The text follows its node and the camera between layouts, so the space it takes does too.
    const reserveFocusBlock = (): void => {
      const b = focusBlockRef.current;
      if (!b) { reserveFocusLabel(null); return; }
      const i = b.physicsIndex * 3;
      if (rawPositions && i >= 0 && i + 2 < rawPositions.length) b.at.set(rawPositions[i], rawPositions[i + 1] + b.offsetY, rawPositions[i + 2]);
      const unit = 1 / worldPerPx(camera, b.at.distanceTo(camera.position), size.height);
      _tempVec3.copy(b.at).project(camera);
      if (_tempVec3.z >= 1) { reserveFocusLabel(null); return; }
      const x = (_tempVec3.x + 1) * 0.5 * size.width, y = (1 - _tempVec3.y) * 0.5 * size.height;
      const r = focusRectRef.current;
      r.left = x - b.half * unit; r.right = x + b.half * unit; r.top = y - b.up * unit; r.bottom = y + b.down * unit;
      reserveFocusLabel(r);
    };
    reserveFocusBlock();

    // ADR-2186 D5: the layout runs with the label selection (LABEL_REFRESH_MS,
    // ≈4 Hz, and on camera stop); between refreshes only positions are patched.
    if (!labelDue) return;

    // Reuse rawPositions captured above (same drawn-array snapshot for consistency)
    const rawPositionsForLayout = rawPositions;
    const currentLabelPositions = labelPositionsRef.current;

    const labelSettings = (settings as any)?.visualisation?.graphs?.knowledge?.labels ?? (settings as any)?.visualisation?.labels;
    // Community names have their own switch (clusterHulls.labelsEnabled): with node
    // labels off they are all that is laid out.
    const nodesOn = !!labelSettings?.enableLabels;
    const names = groupNames.list;
    if (allNodes.length === 0 || (!nodesOn && names.length === 0)) {
      geometry.instanceCount = 0;
      nodeGlyphMapRef.current = [];
      focusBlockRef.current = null;
      reserveFocusLabel(null);
      return;
    }

    const nodeSettingsObj = (settings as any)?.visualisation?.graphs?.knowledge?.nodes ?? (settings as any)?.visualisation?.nodes;
    const nodeSize = nodeSettingsObj?.nodeSize ?? DEFAULT_NODES_SETTINGS.nodeSize;
    const nodes = nodesOn ? allNodes : NO_NODES;
    const metadataEnabled = labelSettings?.showMetadata !== false;
    const textColor = titleColor(labelSettings?.textColor);
    const textPadding = labelSettings?.textPadding ?? DEFAULT_LABELS_SETTINGS.textPadding;
    const maxWidthEm = labelSettings?.maxWidthEm ?? DEFAULT_LABELS_SETTINGS.maxWidthEm;

    // Get attribute arrays for direct writing
    const localOffArr = (geometry.getAttribute('aLocalOffset') as THREE.InstancedBufferAttribute).array as Float32Array;
    const scaleArr = (geometry.getAttribute('aScale') as THREE.InstancedBufferAttribute).array as Float32Array;
    const uvRectArr = (geometry.getAttribute('aUVRect') as THREE.InstancedBufferAttribute).array as Float32Array;
    const colorArr = (geometry.getAttribute('aColor') as THREE.InstancedBufferAttribute).array as Float32Array;
    const opacityArr = (geometry.getAttribute('aOpacity') as THREE.InstancedBufferAttribute).array as Float32Array;

    let glyphIdx = 0;
    let visibleNodeCount = 0;
    const newNodeMap: typeof nodeGlyphMapRef.current = [];

    // ADR-2186: priority-ranked, budgeted selection (selection / overview /
    // dynamic tiers, greyed nodes excluded, screen collisions removed) —
    // the same selection the WebGPU path draws.
    const runner = runnerRef.current;
    const maxEm = labelMaxWidth(maxWidthEm, 1);
    const cache = titleCacheRef.current;
    if (cache.nodes !== nodes || cache.maxEm !== maxEm) { cache.nodes = nodes; cache.maxEm = maxEm; cache.titles.clear(); }
    const titleOf = (i: number): { text: string; em: number } => {
      let t = cache.titles.get(i);
      if (!t) {
        const text = fitTitle(String(nodes[i].label || nodes[i].id), atlas, maxEm);
        t = { text, em: measureEm(text, atlas) };
        cache.titles.set(i, t);
      }
      return t;
    };
    const modeOf = (node: GraphNode): GraphVisualMode => perNodeVisualModeMap.get(String(node.id)) || graphMode;
    const radiusOf = (node: GraphNode, mode: GraphVisualMode): number =>
      nodeWorldScale(node, connectionCountMap, mode, hierarchyMap, graphTypeVisuals, nodeSize);
    const linesOf = (i: number, bits: number, fontSize: number): LabelLine[] => {
      const node = nodes[i];
      return buildLabelLines(
        node, modeOf(node), titleOf(i).text, textColor, fontSize, fontSize * META_SCALE,
        metadataEnabled && (bits & METADATA_BITS) !== 0, connectionCountMap, hierarchyMap, distances,
      );
    };
    /**
     * Height of the title's lower edge above the node. With detail lines under the
     * title the whole block goes up, clear of the node and the ring round it.
     */
    const liftOf = (node: GraphNode, bits: number, lines: readonly LabelLine[], fontSize: number): number => {
      const plain = radiusOf(node, modeOf(node)) + textPadding * fontSize;
      if ((bits & METADATA_BITS) === 0 || lines.length < 2) return plain;
      const ring = (FOCAL_RING_PX / 2 / budgets.fontPx) * fontSize;
      return lines.slice(1).reduce((h, l) => h + atlas.lineHeight * LINE_SPACING * l.fontSize, Math.max(plain, ring));
    };
    const measure: LabelMeasure = {
      node: (i, bits, out) => {
        const ri = runner.renderIndexOf(i);
        _tempVec3.set(0, 0, 0);
        const p = nodes[i].position;
        if (rawPositionsForLayout && ri >= 0 && ri * 3 + 2 < rawPositionsForLayout.length) _tempVec3.fromArray(rawPositionsForLayout, ri * 3);
        else if (p) _tempVec3.set(p.x, p.y, p.z);
        const em = budgets.fontPx * worldPerPx(camera, _tempVec3.distanceTo(camera.position), size.height);
        const node = nodes[i];
        const mode = modeOf(node);
        out.lift = radiusOf(node, mode) + textPadding * em;
        out.upEm = atlas.lineHeight;
        if (mode !== 'agent' && !distances && (bits & METADATA_BITS) === 0) { out.widthEm = titleOf(i).em; return; }
        // More than a plain title: measure the lines that will be drawn.
        out.widthEm = 0;
        const lines = linesOf(i, bits, 1);
        out.lift = liftOf(node, bits, linesOf(i, bits, em), em);
        lines.forEach((line, k) => {
          out.widthEm = Math.max(out.widthEm, Math.min(maxEm, measureEm(line.text, atlas) * line.fontSize));
          if (k > 0) out.downEm += atlas.lineHeight * LINE_SPACING * line.fontSize;
        });
      },
      cluster: (j, out) => {
        const top = nodes[runner.clusters.top[j]];
        const name = top ? String(top.label || top.id) : `Cluster ${runner.clusters.id[j]}`;
        out.widthEm = Math.min(maxEm, measureEm(clusterLabelText(name, runner.clusters.members[j]), atlas)) * CLUSTER_FONT_SCALE;
        out.upEm = atlas.lineHeight * CLUSTER_FONT_SCALE;
      },
      name: (j, out) => {
        out.widthEm = measureEm(names[j].text, atlas) * NAME_FONT_SCALE;
        out.upEm = atlas.lineHeight * NAME_FONT_SCALE;
        const { detail } = names[j];
        if (!detail) return;
        out.widthEm = Math.max(out.widthEm, measureEm(detail, atlas) * META_SCALE);
        out.downEm += atlas.lineHeight * LINE_SPACING * META_SCALE;
      },
    };
    const sel = runner.run(now, nodes, nodeIdToIndexMap, connectionCountMap, rawPositionsForLayout, camera, size, budgets, budgets.fontPx, budgets.clusterMinDistance, measure, names,
      occluderRects(gl.domElement).map((r) => ({ x0: r.left, y0: r.top, x1: r.right, y1: r.bottom })));
    // Agents' names stand clear of these. Read here, at the pace of the labels, not in every frame.
    if (nameplatesStand()) {
      reserveLabelsBegin();
      runner.eachPlaced(reserveLabel);
      reserveLabelsEnd();
    }
    const mask = highlightMask.getMask();
    focusBlockRef.current = null;

    for (let k = 0; k < sel.count; k++) {
      const nodeIdx = sel.nodes[k];
      const node = nodes[nodeIdx];
      if (glyphIdx >= glyphCap - 200) break; // Reserve headroom

      const originalIndex = runner.renderIndexOf(nodeIdx);
      // Prefer the drawn-positions array (same frame as GemNodes), fall back to labelPositionsRef
      let px: number, py: number, pz: number;
      if (rawPositionsForLayout && originalIndex !== -1 && originalIndex * 3 + 2 < rawPositionsForLayout.length) {
        const pi3 = originalIndex * 3;
        px = rawPositionsForLayout[pi3];
        py = rawPositionsForLayout[pi3 + 1];
        pz = rawPositionsForLayout[pi3 + 2];
      } else {
        const physicsPos = originalIndex !== -1 ? currentLabelPositions[originalIndex] : undefined;
        const fallback = physicsPos || node.position || { x: 0, y: 0, z: 0 };
        px = fallback.x; py = fallback.y; pz = fallback.z;
      }

      _tempVec3.set(px, py, pz);
      const distanceToCamera = _tempVec3.distanceTo(camera.position);
      // Labels are sized in CSS px (graphView.labels.fontPx) at this node's depth.
      const fontSize = budgets.fontPx * worldPerPx(camera, distanceToCamera, size.height);
      const opacity = 1;
      const bits = originalIndex >= 0 && originalIndex < mask.length ? mask[originalIndex] : 0;
      const lines = linesOf(nodeIdx, bits, fontSize);
      const labelOffsetY = liftOf(node, bits, lines, fontSize);

      // Zero-alloc layout: write glyphs directly into attribute buffers
      const glyphStart = glyphIdx;
      const glyphCount = layoutTextInline(
        lines, atlas, labelMaxWidth(maxWidthEm, fontSize),
        localOffArr, scaleArr, uvRectArr, colorArr, opacityArr, labelPosArr,
        px, py + labelOffsetY, pz,
        opacity, glyphIdx, glyphCap,
        _tempColor as unknown as { r: number; g: number; b: number; set(c: string): void },
      );

      if (glyphCount === 0) continue;
      glyphIdx += glyphCount;
      visibleNodeCount++;

      if (bits & HIGHLIGHT_SELECTED) {
        focusBlockRef.current = {
          at: _focusAt.set(px, py + labelOffsetY, pz), physicsIndex: originalIndex, offsetY: labelOffsetY,
          half: Math.max(...lines.map((l) => Math.min(maxEm * fontSize, measureEm(l.text, atlas) * l.fontSize))) / 2,
          up: atlas.lineHeight * fontSize,
          down: lines.slice(1).reduce((h, l) => h + atlas.lineHeight * LINE_SPACING * l.fontSize, 0),
        };
      }

      // Record this node's glyph range for fast per-frame position patching
      newNodeMap.push({
        nodeId: String(node.id),
        physicsIndex: originalIndex,
        glyphStart,
        glyphCount,
        labelOffsetY,
      });
    }

    // ADR-2206 D6: community names, refreshed with the selection like cluster labels.
    for (let k = 0; k < sel.nameCount && glyphIdx < glyphCap - 200; k++) {
      const n = names[sel.names[k]];
      const em = budgets.fontPx * worldPerPx(camera, _tempVec3.set(n.x, n.y, n.z).distanceTo(camera.position), size.height);
      const glyphStart = glyphIdx;
      const glyphCount = layoutTextInline(
        [
          { text: n.text, color: n.color, fontSize: em * NAME_FONT_SCALE },
          ...(n.detail ? [{ text: n.detail, color: textColor, fontSize: em * META_SCALE }] : []),
        ], atlas, Infinity,
        localOffArr, scaleArr, uvRectArr, colorArr, opacityArr, labelPosArr,
        n.x, n.y, n.z, 1, glyphIdx, glyphCap,
        _tempColor as unknown as { r: number; g: number; b: number; set(c: string): void },
      );
      for (let g = glyphStart; g < glyphStart + glyphCount; g++) localOffArr[g * 2 + 1] += sel.nameShiftEm[k] * em;
      glyphIdx += glyphCount;
    }

    // ADR-2186 D2: cluster labels at their centroids, sized in px at their depth.
    // Not position-patched per frame (no single node): they refresh with the
    // selection at the label cadence.
    forEachClusterLabel(runner, nodes, 1, (line, cx, cy, cz) => {
      if (glyphIdx >= glyphCap - 200) return;
      _tempVec3.set(cx, cy, cz);
      const fs = budgets.fontPx * worldPerPx(camera, _tempVec3.distanceTo(camera.position), size.height);
      const glyphStart = glyphIdx;
      const glyphCount = layoutTextInline(
        [{ ...line, fontSize: line.fontSize * fs }], atlas, labelMaxWidth(maxWidthEm, line.fontSize * fs),
        localOffArr, scaleArr, uvRectArr, colorArr, opacityArr, labelPosArr,
        cx, cy, cz, 1, glyphIdx, glyphCap,
        _tempColor as unknown as { r: number; g: number; b: number; set(c: string): void },
      );
      if (glyphCount === 0) return;
      glyphIdx += glyphCount;
      newNodeMap.push({ nodeId: `cluster:${line.text}`, physicsIndex: -1, glyphStart, glyphCount, labelOffsetY: 0 });
    });

    nodeGlyphMapRef.current = newNodeMap;
    reserveFocusBlock();

    // Diagnostic log (rate-limited to 1 Hz to track declutter effectiveness)
    const _now = performance.now();
    const _last = (diagLoggedRef as any).lastLogMs as number | undefined;
    if (glyphIdx > 0 && (_last === undefined || _now - _last > 1000)) {
      (diagLoggedRef as any).lastLogMs = _now;
      console.debug('[InstancedLabels] layout:', {
        totalNodes: nodes.length,
        labelled: visibleNodeCount,
        budget: budgets,
        priority: runner.prioritySource,
        glyphCount: glyphIdx,
        glyphCapacity: glyphCap,
      });
    }

    // Update instance count and mark all buffers dirty
    geometry.instanceCount = glyphIdx;

    labelPosAttr.needsUpdate = true;
    (geometry.getAttribute('aLocalOffset') as THREE.InstancedBufferAttribute).needsUpdate = true;
    (geometry.getAttribute('aScale') as THREE.InstancedBufferAttribute).needsUpdate = true;
    (geometry.getAttribute('aUVRect') as THREE.InstancedBufferAttribute).needsUpdate = true;
    (geometry.getAttribute('aColor') as THREE.InstancedBufferAttribute).needsUpdate = true;
    (geometry.getAttribute('aOpacity') as THREE.InstancedBufferAttribute).needsUpdate = true;
  });

  return (
    material ? <mesh ref={meshRef} geometry={geometry} material={material} frustumCulled={false} renderOrder={10} /> : null
  );
};
