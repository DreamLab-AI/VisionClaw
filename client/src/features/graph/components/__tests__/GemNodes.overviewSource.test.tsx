/**
 * GemNodesHandle.getOverviewSource on a mounted knowledge gem mesh (ADR-2182 D1).
 *
 * OverviewNodes mirrors this source; a handle that yields null leaves the
 * sprites at 4,096 / instanceCount 0 (see overview/__tests__/
 * OverviewNodes.handoff.test.tsx). This checks the source across the states
 * the live app passes through: mounted before any frame, after the first
 * frame's colour pass, and while the stream grows the population past the
 * initial 4,096-instance mesh (which recreates it).
 */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

// --- @react-three/fiber: frames are driven by hand -------------------------
type FrameSub = { cb: React.MutableRefObject<(s: unknown) => void>; prio: number };
const frameSubs = new Set<FrameSub>();
const scene = new THREE.Scene();
const frameState = {
  clock: new THREE.Clock(false),
  camera: new THREE.PerspectiveCamera(50, 1280 / 900, 0.1, 1e5),
  scene,
  size: { width: 1280, height: 900 },
};
frameState.camera.position.set(0, 0, 500);
shared.scene = scene;
vi.mock('@react-three/fiber', () => ({
  useThree: () => frameState,
  useFrame: (cb: (s: unknown) => void, prio = 0) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => {
      const sub = { cb: ref, prio };
      frameSubs.add(sub);
      return () => { frameSubs.delete(sub); };
    }, [prio]);
  },
}));

// --- <primitive>: R3F attaches the committed object and calls its ref with it.
// Under react-dom the tag would be a DOM element and the callback ref would get
// that element, so stand in for R3F's commit-time attach. Built inside the
// factory: the JSX runtime is mocked before this file's own bindings exist.
const shared = vi.hoisted(() => ({ scene: null as unknown as { add: (o: unknown) => void; remove: (o: unknown) => void } }));
async function jsxRuntimeWithPrimitive<R extends object>(real: R, names: (keyof R)[]): Promise<R> {
  const { useLayoutEffect: ule } = await import('react');
  function Primitive({ object, ref }: { object: unknown; ref?: (o: unknown) => void }) {
    ule(() => {
      shared.scene.add(object);
      ref?.(object);
      return () => { shared.scene.remove(object); ref?.(null); };
    }, [object, ref]);
    return null;
  }
  const out = { ...real } as Record<string, unknown>;
  for (const n of names) {
    const fn = real[n] as unknown as (...a: unknown[]) => unknown;
    out[n as string] = (type: unknown, ...rest: unknown[]) => fn(type === 'primitive' ? Primitive : type, ...rest);
  }
  return out as R;
}
vi.mock('react/jsx-dev-runtime', async (orig) =>
  jsxRuntimeWithPrimitive(await orig<typeof import('react/jsx-dev-runtime')>(), ['jsxDEV']));
vi.mock('react/jsx-runtime', async (orig) =>
  jsxRuntimeWithPrimitive(await orig<typeof import('react/jsx-runtime')>(), ['jsx', 'jsxs']));

// --- the async TSL augments load three/webgpu; not under test ----------------
vi.mock('../../../../rendering/materials/GemNodeMaterial', async (orig) => {
  const real = await orig<typeof import('../../../../rendering/materials/GemNodeMaterial')>();
  return { ...real, applyTslInstanceTransform: async () => false };
});

const cyclic = vi.hoisted(() => ({ ids: null as Set<string> | null }));
vi.mock('../../hooks/useCyclicNodeIds', () => ({ useCyclicNodeIds: () => cyclic.ids }));

import { GemNodes, type GemNodesHandle } from '../GemNodes';
import { nodeAnalyticsStore } from '../../../analytics/store/nodeAnalyticsStore';
import { useSettingsStore } from '../../../../store/settingsStore';
import type { Node as GraphNode } from '../../managers/graphDataManager';

function makeNodes(n: number): GraphNode[] {
  return Array.from({ length: n }, (_, i) => ({
    id: String(i), label: `n${i}`, position: { x: i, y: 0, z: 0 },
  }) as unknown as GraphNode);
}

function props(nodes: GraphNode[], positionsRef: React.MutableRefObject<Float32Array | null>) {
  const nodeIdToIndexMap = new Map(nodes.map((n, i) => [String(n.id), i]));
  const noop = () => {};
  return {
    nodes, edgeCount: 0, graphMode: 'knowledge_graph' as const, forceMode: 'knowledge_graph' as const,
    perNodeVisualModeMap: new Map(), nodePositionsRef: positionsRef,
    nodeSizes: { shared: 0.4, largestSet: 1, largestMode: null },
    connectionCountMap: new Map(), hierarchyMap: new Map(), nodeIdToIndexMap,
    settings: undefined, distances: null, selectedNodeId: null,
    onPointerDown: noop, onPointerMove: noop, onPointerUp: noop, onPointerMissed: noop, onDoubleClick: noop,
  };
}

function tick(): void {
  act(() => {
    for (const s of [...frameSubs].sort((a, b) => a.prio - b.prio)) s.cb.current(frameState);
  });
}

describe.each([
  ['plain', false],
  ['StrictMode (as main.tsx mounts the app)', true],
])('GemNodes.getOverviewSource — %s', (_name, strict) => {
  beforeEach(() => { frameSubs.clear(); scene.clear(); });
  afterEach(() => cleanup());

  const wrap = (el: React.ReactElement) => (strict ? <React.StrictMode>{el}</React.StrictMode> : el);

  it('(a) is null before any frame runs, (b) holds all 200 nodes after the first frame', () => {
    const nodes = makeNodes(200);
    const positionsRef = { current: new Float32Array(200 * 3) };
    const ref = React.createRef<GemNodesHandle>();
    render(wrap(<GemNodes ref={ref} {...props(nodes, positionsRef)} />));

    expect(ref.current, 'handle attached').not.toBeNull();
    expect(ref.current!.getOverviewSource(), '(a) before the colour pass').toBeNull();

    tick();
    const src = ref.current!.getOverviewSource();
    expect(src, '(b) after the first frame').not.toBeNull();
    expect(src!.count).toBe(200);
    expect(src!.renderIndex[199]).toBe(199);
    // The source is the mesh that is actually in the scene.
    expect(ref.current!.getMesh()!.parent).toBe(scene);
  });

  it('fills one object, and tells when other nodes are drawn at the same count', () => {
    const ref = React.createRef<GemNodesHandle>();
    const positionsRef = { current: new Float32Array(20 * 3) };
    const all = makeNodes(20);
    const index = new Map(all.map((n, i) => [String(n.id), i]));
    const draw = (nodes: GraphNode[]) => wrap(<GemNodes ref={ref} {...props(nodes, positionsRef)} nodeIdToIndexMap={index} />);
    const { rerender } = render(draw(all.slice(0, 10)));
    tick(); tick();
    const src = ref.current!.getOverviewSource()!;
    const { memberVersion } = src;
    tick();
    expect(ref.current!.getOverviewSource()).toBe(src);
    expect(src.memberVersion).toBe(memberVersion);
    rerender(draw(all.slice(10)));
    tick();
    expect(ref.current!.getOverviewSource()!.memberVersion).toBeGreaterThan(memberVersion);
    expect([...ref.current!.getOverviewSource()!.renderIndex.slice(0, 10)]).toEqual([10, 11, 12, 13, 14, 15, 16, 17, 18, 19]);
  });

  it('(c) follows the stream past the 4,096-instance mesh: 1,680 → 9,595 nodes', () => {
    const ref = React.createRef<GemNodesHandle>();
    const positionsRef: React.MutableRefObject<Float32Array | null> = { current: new Float32Array(9595 * 3) };
    const { rerender } = render(wrap(<GemNodes ref={ref} {...props(makeNodes(1680), positionsRef)} />));
    tick();
    expect(ref.current!.getOverviewSource()?.count).toBe(1680);
    const first = ref.current!.getMesh();

    rerender(wrap(<GemNodes ref={ref} {...props(makeNodes(9595), positionsRef)} />));
    tick();
    const mesh = ref.current!.getMesh();
    expect(mesh, 'the mesh was recreated at 16,384').not.toBe(first);
    expect(mesh!.instanceMatrix.count).toBe(16384);
    expect(mesh!.parent).toBe(scene);
    const src = ref.current!.getOverviewSource();
    expect(src, 'source after growth').not.toBeNull();
    expect(src!.count).toBe(9595);
    expect(src!.colors).toBe(mesh!.instanceColor!.array);
  });
});

it('colours all nodes again when their analysis changes, and not every 30 frames', () => {
  frameSubs.clear(); scene.clear(); nodeAnalyticsStore.clear();
  const get = useSettingsStore.getState().get;
  useSettingsStore.setState({ get: ((path: string) => path.endsWith('nodes.colorScheme') ? 'community' : get(path as never)) as never });
  try {
    const nodes = makeNodes(20);
    const frame = (community: number) => nodes.map((n) => ({ nodeId: Number(n.id), communityId: community }));
    nodeAnalyticsStore.ingest(frame(1));
    const ref = React.createRef<GemNodesHandle>();
    render(<GemNodes ref={ref} {...props(nodes, { current: new Float32Array(60) })} />);
    for (let i = 0; i < 40; i++) tick();
    const painted = vi.spyOn(ref.current!.getMesh()!, 'setColorAt');
    for (let i = 0; i < 90; i++) { nodeAnalyticsStore.ingest(frame(1)); tick(); }
    expect(painted).not.toHaveBeenCalled();
    nodeAnalyticsStore.ingest(frame(2));
    for (let i = 0; i < 30; i++) tick();
    expect(painted).toHaveBeenCalledTimes(20);
  } finally { useSettingsStore.setState({ get }); cleanup(); nodeAnalyticsStore.clear(); }
});

it('colours again when another cycle report names as many other nodes', () => {
  frameSubs.clear(); scene.clear();
  const get = useSettingsStore.getState().get;
  useSettingsStore.setState({ get: ((path: string) => path.endsWith('nodes.colorScheme') ? 'cycles' : get(path as never)) as never });
  try {
    const nodes = makeNodes(4);
    const ref = React.createRef<GemNodesHandle>();
    const p = props(nodes, { current: new Float32Array(12) });
    const colourOf = (i: number) => { const c = new THREE.Color(); ref.current!.getMesh()!.getColorAt(i, c); return c.getHexString(); };
    cyclic.ids = new Set(['0']);
    const { rerender } = render(<GemNodes ref={ref} {...p} />);
    tick(); tick();
    const [on, off] = [colourOf(0), colourOf(1)];
    expect(on).not.toBe(off);
    cyclic.ids = new Set(['1']);
    rerender(<GemNodes ref={ref} {...p} selectedNodeId={null} settings={{} as never} />);
    tick();
    expect([colourOf(0), colourOf(1)]).toEqual([off, on]);
    // The same report again colours nothing: a colour put there by hand stays.
    ref.current!.getMesh()!.setColorAt(0, new THREE.Color('#123456'));
    rerender(<GemNodes ref={ref} {...p} selectedNodeId={null} settings={{} as never} />);
    tick(); tick();
    expect(colourOf(0)).toBe('123456');
  } finally { cyclic.ids = null; useSettingsStore.setState({ get }); cleanup(); }
});
