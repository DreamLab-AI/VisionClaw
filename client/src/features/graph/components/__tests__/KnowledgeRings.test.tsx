/** Which nodes get a ring, and that a settled frame uploads nothing (ADR-2182 D5). */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

let frame: ((s: unknown) => void) | null = null;
let clock = 0;
vi.mock('@react-three/fiber', () => ({
  useFrame: (cb: (s: unknown) => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { frame = (s) => ref.current(s); return () => { frame = null; }; }, []);
  },
}));
let geometry: THREE.InstancedBufferGeometry;
let uniforms: { uAngle: { value: number } };
vi.mock('../../overview/useOverviewMaterial', () => ({
  useOverviewMaterial: (g: THREE.InstancedBufferGeometry, u: typeof uniforms) => { geometry = g; uniforms = u; return null; },
}));

import { KnowledgeRings } from '../KnowledgeRings';
import type { GemNodesHandle, GemOverviewSource } from '../GemNodes';
import { highlightMask, HIGHLIGHT_SELECTED } from '../../state/highlightMask';

const N = 1200;
const nodes = Array.from({ length: N }, (_, i) => ({ id: String(i) }));
const modes = new Map(nodes.map((n) => [n.id, n.id === '7' ? 'ontology' : 'knowledge_graph']));
let positions: Float32Array;
let source: GemOverviewSource;
let mask: Uint8Array;
let maskVersion: number;

const mount = (list = nodes) => render(
  <KnowledgeRings nodes={list} perNodeVisualModeMap={modes} nodePositionsRef={{ current: positions }}
    nodeColorSourceRef={{ current: { getOverviewSource: () => source } as unknown as GemNodesHandle }} />,
);
const tick = () => act(() => { frame!({ clock: { elapsedTime: (clock += 0.1) } }); });
const attr = (name: string) => geometry.getAttribute(name) as THREE.InstancedBufferAttribute;
const uploads = () => ['aCenter', 'aColor', 'aPhase'].map((n) => attr(n).version);
const centres = () => Array.from({ length: geometry.instanceCount }, (_, k) => attr('aCenter').array[k * 3]);

beforeEach(() => {
  positions = Float32Array.from({ length: N * 3 }, (_, i) => (i % 3 === 0 ? i / 3 : 0));
  source = {
    renderIndex: Int32Array.from(nodes, (_, i) => i), colors: new Float32Array(N * 3).fill(0.5), count: N, colorVersion: 1,
    gems: new Uint8Array(N), gemVersion: 1,
  };
  mask = new Uint8Array(N); maskVersion = 1;
  vi.spyOn(highlightMask, 'getMask').mockImplementation(() => mask);
  vi.spyOn(highlightMask, 'version', 'get').mockImplementation(() => maskVersion);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('KnowledgeRings', () => {
  it('rings only the drawn gems of a large graph, never a node of another kind', () => {
    source.gems![3] = source.gems![7] = source.gems![9] = 1;
    mount(); tick();
    expect(centres()).toEqual([3, 9]);
  });

  it('while no gem LOD runs, a large graph rings the selection and a small one every gem', () => {
    source.gems = null;
    mask[5] = HIGHLIGHT_SELECTED;
    const { unmount } = mount(); tick();
    expect(centres()).toEqual([5]);
    unmount();
    source.count = 20;
    mount(nodes.slice(0, 20)); tick();
    expect(geometry.instanceCount).toBe(19);
  });

  it('a settled frame spins the rings without writing an instance', () => {
    source.gems![3] = 1;
    mount(); tick();
    const before = uploads(), angle = uniforms.uAngle.value;
    for (let i = 0; i < 5; i++) tick();
    expect(uploads()).toEqual(before);
    expect(uniforms.uAngle.value).not.toBe(angle);
  });

  it('a moved node moves its ring; a mask recolour of the gems recolours it', () => {
    source.gems![3] = 1;
    mount(); tick();
    const [c, col] = uploads();
    positions[9] = 42;
    tick();
    expect(centres()).toEqual([42]);
    expect(uploads()).toEqual([c + 1, col, expect.any(Number)]);
    source.colors.fill(0.05); source.colorVersion = 2;
    tick();
    expect(attr('aColor').array[0]).toBeCloseTo(0.05);
  });

  it('grows past its first capacity', () => {
    source.gems!.fill(1);
    mount(); tick(); tick();
    expect(geometry.instanceCount).toBe(N - 1);
  });
});
