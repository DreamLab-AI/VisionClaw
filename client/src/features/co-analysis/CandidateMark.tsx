/**
 * Marks the pages of the question that is open in the panel, or else of one that somebody shows the
 * room (ADR-2282, points 5 and 7). Only one's own dims the rest of the view: what somebody else opens
 * does not change how the graph looks here. The panel has a switch for it (`dimming.ts`).
 *
 * It adds nothing to the graph: it reads which nodes are drawn, and draws over them. With no question
 * open it is not mounted. With one, there is no work per frame here: a handful of instances are
 * written when the question, the nodes drawn or their sizes change, and the graphics card reads where
 * the nodes are from the texture that the overview keeps.
 *
 * Mount it inside OverviewLayer, which has that texture.
 */
import React, { useEffect, useMemo, useSyncExternalStore } from 'react';
import { useThree } from '@react-three/fiber';
import * as THREE from 'three';
import { debounceFault, onPipelineError, onRenderFault } from '../../rendering/renderFaults';
import type { Node as GraphNode } from '../graph/managers/graphDataManager';
import type { NodePositionTexture } from '../graph/overview/nodePositionTexture';
import { overviewPositionsReady, useOverviewLive } from '../graph/overview/overviewLive';
import { useOverviewPositionTexture } from '../graph/overview/OverviewLayer';
import { useOverviewMaterial } from '../graph/overview/useOverviewMaterial';
import { nodeEncoding } from '../graph/state/nodeEncoding';
import { pageIdFrom } from '../graph/utils/graphIndex';
import { instanceCount, layoutMark, markedPages, writeInstances, type MarkedQuestion } from './candidateMarkLayout';
import { useDimming } from './dimming';
import { useMarkStore } from './markStore';
import {
  createQuestionMarkGeometry,
  createQuestionMarkMaterial,
  MARK_RENDER_ORDER,
  type QuestionMarkUniforms,
} from './questionMarkMaterial';

interface Props {
  /** The nodes that the graph draws now. */
  nodes: readonly GraphNode[];
  nodeIdToIndexMap: ReadonlyMap<string, number>;
}

/** The node meshes have this radius before they are scaled by their size. */
const UNIT_RADIUS = 0.5;
const nothingToHit = (): void => {};
const failed = (): void => useMarkStore.setState({ failed: true });

/** Render index of each of `pages` that has a node among `nodes`. */
function indexPages(pages: readonly string[], { nodes, nodeIdToIndexMap }: Props): Map<string, number> {
  const wanted = new Set(pages);
  const found = new Map<string, number>();
  for (const node of nodes) {
    const page = pageIdFrom(node);
    if (page === undefined || !wanted.has(page) || found.has(page)) continue;
    const index = nodeIdToIndexMap.get(String(node.id));
    if (index !== undefined) found.set(page, index);
    if (found.size === wanted.size) break;
  }
  return found;
}

const Mark: React.FC<Props & { question: MarkedQuestion; veiled: boolean; positions: NodePositionTexture }> = ({
  question, veiled, positions, nodes, nodeIdToIndexMap,
}) => {
  const size = useThree((s) => s.size);
  const invalidate = useThree((s) => s.invalidate);

  const layout = useMemo(() => {
    const found = indexPages(markedPages(question), { nodes, nodeIdToIndexMap });
    return layoutMark(question, (page) => found.get(page));
  }, [question, nodes, nodeIdToIndexMap]);
  useEffect(() => {
    useMarkStore.setState({ notInView: layout.notInView });
  }, [layout]);
  useEffect(() => () => useMarkStore.setState({ notInView: null, failed: false }), []);

  const count = instanceCount(layout, veiled);
  const capacity = 2 ** Math.ceil(Math.log2(Math.max(1, count)));
  const geometry = useMemo(() => createQuestionMarkGeometry(capacity), [capacity]);
  useEffect(() => () => geometry.dispose(), [geometry]);

  const uniforms = useMemo<QuestionMarkUniforms>(() => ({
    uPos: { value: positions.texture },
    uTexWidth: { value: positions.width },
    uResolution: { value: new THREE.Vector2(1, 1) },
  }), [positions]);
  useEffect(() => {
    const take = (): void => { uniforms.uPos.value = positions.texture; };
    take();
    return positions.onReallocate(take);
  }, [positions, uniforms]);
  useEffect(() => {
    uniforms.uResolution.value.set(size.width || 1, size.height || 1);
    invalidate();
  }, [size, uniforms, invalidate]);

  const sizes = useSyncExternalStore(
    (changed) => nodeEncoding.subscribe(changed),
    () => nodeEncoding.version,
  );
  useEffect(() => {
    const ends = geometry.getAttribute('aEnds') as THREE.InstancedBufferAttribute;
    const look = geometry.getAttribute('aLook') as THREE.InstancedBufferAttribute;
    const radiusOf = (index: number): number => (nodeEncoding.sizes[index] ?? 0) * UNIT_RADIUS;
    geometry.instanceCount = writeInstances(layout, veiled, radiusOf, {
      ends: ends.array as Float32Array,
      look: look.array as Float32Array,
    });
    ends.needsUpdate = true;
    look.needsUpdate = true;
    invalidate();
  }, [layout, veiled, geometry, sizes, invalidate]);

  const material = useOverviewMaterial(geometry, uniforms, createQuestionMarkMaterial, failed);
  const mesh = useMemo(() => {
    if (!material) return null;
    const m = new THREE.Mesh(geometry, material);
    m.name = 'question-mark';
    m.frustumCulled = false;
    m.renderOrder = MARK_RENDER_ORDER;
    m.raycast = nothingToHit;
    return m;
  }, [geometry, material]);
  useEffect(() => {
    if (!mesh || !material) return undefined;
    const fault = (): void => { mesh.visible = false; failed(); };
    onRenderFault(mesh, debounceFault(fault));
    onPipelineError(material, fault);
    return () => { onRenderFault(mesh, null); onPipelineError(material, null); };
  }, [mesh, material]);

  // Before the first positions arrive, all nodes are at the origin of the texture.
  useOverviewLive();
  return mesh && count > 0 && overviewPositionsReady() ? <primitive object={mesh} /> : null;
};

export const CandidateMark: React.FC<Props> = (props) => {
  const own = useMarkStore((s) => s.question);
  const inRoom = useMarkStore((s) => s.inRoom);
  const question = own ?? inRoom;
  const dims = useDimming();
  const positions = useOverviewPositionTexture();
  return question && positions ? <Mark question={question} veiled={own !== null && dims} positions={positions} {...props} /> : null;
};
