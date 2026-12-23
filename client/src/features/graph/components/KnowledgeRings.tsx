/**
 * Rings on the knowledge gems.
 *
 * A ring marks a gem, so it is drawn where a gem is: every gem of a small
 * graph, the near gems of a large one (the gem LOD, ADR-2182 D2), and always
 * the selected and hovered nodes. A ring per node at overview zoom was three
 * quarters of the scene's triangles, for something smaller than its sprite.
 *
 * The spin runs in the vertex shader. A frame writes an instance only when the
 * ring set, a ringed node's position or the gems' colours changed (ADR-2182
 * D5); the colours come from the gem mesh with the highlight mask applied, so a
 * greyed-out node's ring greys with it.
 */
import React, { useRef, useMemo, useEffect, useState } from 'react';
import { useFrame } from '@react-three/fiber';
import * as THREE from 'three';
import type { GemNodesHandle, GemOverviewSource } from './GemNodes';
import { createRingGeometry, createTslRingMaterial, type RingUniforms } from '../../../rendering/materials/KnowledgeRingMaterial';
import { useOverviewMaterial } from '../overview/useOverviewMaterial';
import { SPRITE_POPULATION_MIN } from '../overview/gemLod';
import { HIGHLIGHT_HOVERED, HIGHLIGHT_SELECTED, highlightMask } from '../state/highlightMask';

interface KnowledgeRingsProps {
  /** The knowledge population, in the order GemNodes draws it. */
  nodes: Array<{ id: string }>;
  perNodeVisualModeMap: Map<string, string>;
  nodePositionsRef: React.RefObject<Float32Array | null>;
  /** The gem mesh the rings follow: which gems are drawn, and their colours. */
  nodeColorSourceRef: React.RefObject<GemNodesHandle | null>;
}

const RING_OPACITY = 0.6;
const BASE_SCALE = 1.5;
const ROTATION_SPEED = 0.5;

/**
 * Local indices of the nodes to ring, into `out`; returns how many.
 * `source.gems` is the gem LOD (1 = drawn), null while every gem is drawn.
 */
export function selectRings(
  source: GemOverviewSource, eligible: Uint8Array, mask: Uint8Array, out: Int32Array,
): number {
  const n = Math.min(source.count, eligible.length, out.length);
  const all = !source.gems && n < SPRITE_POPULATION_MIN;
  let k = 0;
  for (let i = 0; i < n; i++) {
    if (!eligible[i]) continue;
    const ri = source.renderIndex[i];
    if (ri < 0) continue;
    const on = all || (source.gems ? source.gems[i] !== 0
      : ri < mask.length && (mask[ri] & (HIGHLIGHT_SELECTED | HIGHLIGHT_HOVERED)) !== 0);
    if (on) out[k++] = i;
  }
  return k;
}

export const KnowledgeRings: React.FC<KnowledgeRingsProps> = ({ nodes, perNodeVisualModeMap, nodePositionsRef, nodeColorSourceRef }) => {
  // Only nodes positively identified as knowledge: with a knowledge-dominant
  // graph an untagged node falls back to that mode without being one.
  const eligible = useMemo(
    () => Uint8Array.from(nodes, (n) => (perNodeVisualModeMap.get(n.id) === 'knowledge_graph' ? 1 : 0)),
    [nodes, perNodeVisualModeMap],
  );
  const [capacity, setCapacity] = useState(64);
  const torus = useMemo(() => new THREE.TorusGeometry(1.2, 0.03, 8, 24), []);
  const geometry = useMemo(() => createRingGeometry(torus, capacity), [torus, capacity]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  useEffect(() => () => torus.dispose(), [torus]);
  const uniforms = useMemo<RingUniforms>(() => ({
    uAngle: { value: 0 }, uScale: { value: BASE_SCALE }, uOpacity: { value: RING_OPACITY },
  }), []);
  const material = useOverviewMaterial(geometry, uniforms, createTslRingMaterial);

  const mesh = useMemo(() => {
    if (!material) return null;
    const m = new THREE.Mesh(geometry, material);
    m.name = 'knowledge-rings';
    m.frustumCulled = false; // the centres live in instance attributes
    m.renderOrder = 4;
    m.layers.enable(1); // bloom
    m.raycast = () => {};
    return m;
  }, [geometry, material]);

  const rings = useRef({
    idx: new Int32Array(0), count: 0,
    eligible: null as Uint8Array | null, geometry: null as THREE.InstancedBufferGeometry | null,
    gemVersion: -1, maskVersion: -1, colorVersion: -1,
  });

  useFrame(({ clock }) => {
    uniforms.uAngle.value = (clock.elapsedTime * ROTATION_SPEED) % (Math.PI * 2);
    const positions = nodePositionsRef.current;
    const source = nodeColorSourceRef.current?.getOverviewSource() ?? null;
    if (!positions || !source) { geometry.instanceCount = 0; rings.current.geometry = null; return; }

    const r = rings.current;
    const fresh = r.geometry !== geometry || r.eligible !== eligible || r.gemVersion !== source.gemVersion ||
      r.maskVersion !== highlightMask.version;
    if (fresh) {
      if (r.idx.length < eligible.length) r.idx = new Int32Array(eligible.length);
      r.count = selectRings(source, eligible, highlightMask.getMask(), r.idx);
      r.geometry = geometry; r.eligible = eligible; r.gemVersion = source.gemVersion; r.maskVersion = highlightMask.version;
      // The next render brings a larger geometry; until then the first rings that fit are drawn.
      if (r.count > capacity) setCapacity(2 ** Math.ceil(Math.log2(r.count)));
    }
    const n = Math.min(r.count, capacity);

    const aCenter = geometry.getAttribute('aCenter') as THREE.InstancedBufferAttribute;
    const c = aCenter.array as Float32Array;
    let moved = fresh;
    for (let k = 0; k < n; k++) {
      const p = source.renderIndex[r.idx[k]] * 3;
      if (p + 2 >= positions.length) continue;
      const o = k * 3;
      if (c[o] === positions[p] && c[o + 1] === positions[p + 1] && c[o + 2] === positions[p + 2]) continue;
      c[o] = positions[p]; c[o + 1] = positions[p + 1]; c[o + 2] = positions[p + 2];
      moved = true;
    }
    if (moved) aCenter.needsUpdate = true;

    if (fresh || r.colorVersion !== source.colorVersion) {
      r.colorVersion = source.colorVersion;
      const aColor = geometry.getAttribute('aColor') as THREE.InstancedBufferAttribute;
      const aPhase = geometry.getAttribute('aPhase') as THREE.InstancedBufferAttribute;
      for (let k = 0; k < n; k++) {
        const i = r.idx[k];
        (aColor.array as Float32Array).set(source.colors.subarray(i * 3, i * 3 + 3), k * 3);
        // from the node, not the slot, so a ring keeps its angle as others come and go
        (aPhase.array as Float32Array)[k] = (i * 0.4) % (Math.PI * 2);
      }
      aColor.needsUpdate = true;
      aPhase.needsUpdate = true;
    }
    geometry.instanceCount = n;
  });

  return mesh ? <primitive object={mesh} /> : null;
};
