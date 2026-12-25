/**
 * The gem's place is applied once.
 *
 * Until the GPU transform has loaded, gems are placed by their instance
 * matrices; from then on the material's positionNode places them. three applies
 * the instance matrix BEFORE positionNode, so matrices left over from the first
 * frames placed every gem twice: away from its links, its label and the point
 * where a click finds it.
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

// The transform augment answers when the test says so: after some frames, as a cold module load does.
const transform = vi.hoisted(() => ({ waiting: [] as (() => void)[] }));
vi.mock('../../../../rendering/materials/GemNodeMaterial', async (orig) => {
  const real = await orig<typeof import('../../../../rendering/materials/GemNodeMaterial')>();
  return { ...real, applyTslInstanceTransform: () => new Promise<boolean>((r) => { transform.waiting.push(() => r(true)); }) };
});

import { GemNodes, type GemNodesHandle } from '../GemNodes';
import type { Node as GraphNode } from '../../managers/graphDataManager';
import { attentionHeat } from '../../../visualisation/attentionHeat';
import { heatGain } from '../../../visualisation/heatColor';
import { agentStatusActivity } from '../../../bots/agentVisualConstants';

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

const IDENTITY = new THREE.Matrix4();

/** Where the shader draws instance i's centre: positionNode over the instance matrix. */
function drawnAt(mesh: THREE.InstancedMesh, i: number): number[] {
  const m = new THREE.Matrix4();
  mesh.getMatrixAt(i, m);
  const t = (mesh.userData.xformTex as THREE.DataTexture).image.data as unknown as Float32Array;
  return new THREE.Vector3().applyMatrix4(m).multiplyScalar(t[i * 4 + 3])
    .add(new THREE.Vector3(t[i * 4], t[i * 4 + 1], t[i * 4 + 2])).toArray();
}

describe.each([['plain', false], ['StrictMode', true]])('GemNodes when the GPU transform takes over: %s', (_name, strict) => {
  beforeEach(() => { frameSubs.clear(); scene.clear(); });
  afterEach(() => cleanup());

  it('draws each gem at its node, not at its node twice', async () => {
    const n = 20;
    const positions = new Float32Array(n * 3).map((_, i) => 10 + i);
    const ref = React.createRef<GemNodesHandle>();
    const el = <GemNodes ref={ref} {...props(makeNodes(n), { current: positions })} />;
    render(strict ? <React.StrictMode>{el}</React.StrictMode> : el);
    tick();
    const mesh = ref.current!.getMesh()!;
    const before = new THREE.Matrix4();
    mesh.getMatrixAt(3, before);
    expect(before.elements.slice(12, 15), 'placed by matrix at first').toEqual([19, 20, 21]);

    await act(async () => { for (const answer of transform.waiting.splice(0)) answer(); });
    const uploaded = mesh.instanceMatrix.version;
    tick();
    // The identity matrices reach the GPU only if the attribute is flagged for upload.
    expect(mesh.instanceMatrix.version).toBeGreaterThan(uploaded);

    const after = new THREE.Matrix4();
    for (let i = 0; i < n; i++) {
      mesh.getMatrixAt(i, after);
      expect(after.equals(IDENTITY), `instance ${i} matrix`).toBe(true);
    }
    expect(drawnAt(mesh, 3)).toEqual([19, 20, 21]);
  });
});

type Mode = 'knowledge_graph' | 'ontology' | 'agent';

/** One mounted set of `nodes`, drawn with `visualisation` as its settings. */
function mount(mode: Mode, nodes: GraphNode[], visualisation: Record<string, unknown> = {}) {
  const ref = React.createRef<GemNodesHandle>();
  const at = { current: new Float32Array(nodes.length * 3).map((_, i) => i) };
  const el = (list: GraphNode[], vis: Record<string, unknown>, as = mode) =>
    <GemNodes ref={ref} {...props(list, at)} graphMode={as} forceMode={as} settings={{ visualisation: vis }} />;
  const view = render(el(nodes, visualisation));
  tick();
  return {
    mesh: () => ref.current!.getMesh()!,
    update: (list: GraphNode[], vis = visualisation, as = mode) => { view.rerender(el(list, vis, as)); tick(); },
  };
}

describe('what a node glows with', () => {
  beforeEach(() => { frameSubs.clear(); scene.clear(); });
  afterEach(() => cleanup());

  it.each<Mode>(['knowledge_graph', 'ontology'])('%s: its own colour, as strongly as Gem Glow and Gem Pulse say', async (mode) => {
    const vis = (gemGlow: number, gemPulse: number, pulseEnabled: boolean) => ({
      graphTypeVisuals: { knowledgeGraph: { gemGlow, gemPulse } }, animations: { pulseEnabled, pulseSpeed: 1 },
      // The bloom is no part of it.
      glow: { intensity: 9 },
    });
    const nodes = makeNodes(3);
    const { mesh, update } = mount(mode, nodes, vis(0.7, 0.2, false));
    const material = mesh().material as THREE.MeshStandardMaterial & { emissiveNode?: unknown };
    await vi.waitFor(() => expect(material.emissiveNode).toBeTruthy());
    expect(material.emissiveIntensity).toBeCloseTo(0.7);
    frameState.clock.elapsedTime = Math.PI / 2;
    update(nodes, vis(0.3, 0.2, true));
    expect(material.emissiveIntensity, 'at the height of the pulse').toBeCloseTo(0.5);
    frameState.clock.elapsedTime = 0;
  });
});

describe('a node an agent touches', () => {
  let now = 0;
  beforeEach(() => {
    frameSubs.clear(); scene.clear(); attentionHeat.clear();
    now = 10_000;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
  });
  afterEach(() => { cleanup(); attentionHeat.clear(); vi.restoreAllMocks(); });

  it.each<Mode>(['knowledge_graph', 'ontology'])('%s: brightens, past a full channel if need be, and cools again', (mode) => {
    const { mesh } = mount(mode, makeNodes(3));
    const colour = (i: number) => { const c = new THREE.Color(); mesh().getColorAt(i, c); return c.toArray(); };
    const [base, other] = [colour(1), colour(2)];
    attentionHeat.touch(1);
    now += 600;
    tick();
    const gain = heatGain(attentionHeat.getHeat(1));
    expect(gain).toBeGreaterThan(1.3);
    colour(1).forEach((v, k) => expect(v).toBeCloseTo(base[k] * gain, 4));
    expect(colour(2)).toEqual(other);
    if (mode === 'ontology') expect(Math.max(...colour(1)), 'its strongest channel is near full').toBeGreaterThan(1);

    now += 10 * 60_000; // long cold
    tick();
    now += 600;
    tick();
    colour(1).forEach((v, k) => expect(v).toBeCloseTo(base[k], 4));
  });
});

describe("an agent's status", () => {
  beforeEach(() => { frameSubs.clear(); scene.clear(); });
  afterEach(() => cleanup());

  const agents = (status: string, n = 2) => makeNodes(n).map((node) => ({ ...node, metadata: { status } }) as unknown as GraphNode);
  const texture = (mesh: THREE.InstancedMesh) => mesh.userData.metaTex as THREE.DataTexture;
  const activity = (mesh: THREE.InstancedMesh, i: number) => (texture(mesh).image.data as unknown as Float32Array)[i * 4 + 3];

  it('reaches its material at once, when it changes, and on a mesh made anew', () => {
    const { mesh, update } = mount('agent', agents('idle'));
    expect(activity(mesh(), 1)).toBeCloseTo(agentStatusActivity('idle'));

    const uploaded = texture(mesh()).version;
    update(agents('active'));
    expect(activity(mesh(), 1)).toBeCloseTo(agentStatusActivity('active'));
    expect(texture(mesh()).version, 'uploaded').toBeGreaterThan(uploaded);

    // The same agents on a new mesh: nothing else has changed.
    const old = mesh();
    update(agents('active'), {}, 'ontology');
    update(agents('active'));
    expect(mesh()).not.toBe(old);
    expect(activity(mesh(), 1)).toBeCloseTo(agentStatusActivity('active'));
  });
});
