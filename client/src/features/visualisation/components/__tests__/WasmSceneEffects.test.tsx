/** Each Atmosphere setting drives the layer it names, and only that one. */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const frames = new Set<() => void>();
vi.mock('@react-three/fiber', () => ({
  useThree: () => ({ camera: new THREE.PerspectiveCamera() }),
  useFrame: (cb: (s: unknown, dt: number) => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => {
      const run = () => ref.current({ camera: new THREE.PerspectiveCamera(), clock: { elapsedTime: 1 } }, 0.02);
      frames.add(run);
      return () => { frames.delete(run); };
    }, []);
  },
}));

const update = vi.fn();
const field = {
  isDisposed: false, setDriftSpeed: vi.fn(), update: vi.fn(), width: 1, height: 1,
  getPositions: () => new Float32Array(3), getOpacities: () => new Float32Array([1]), getSizes: () => new Float32Array([1]),
  getHues: () => new Float32Array([0]), getPixels: () => new Uint8Array(4),
};
vi.mock('../../../../hooks/useWasmSceneEffects', () => ({
  useWasmSceneEffects: () => ({ ready: true, failed: false, particles: field, wisps: field, atmosphere: field, update }),
}));

import WasmSceneEffects, { type WasmSceneEffectsProps } from '../WasmSceneEffects';

/** Brightest particle and wisp channel, the fog plane's opacity and the drift handed to the simulation. */
function look(props: WasmSceneEffectsProps) {
  const meshes: THREE.InstancedMesh[] = [];
  const real = THREE.InstancedMesh.prototype.setColorAt;
  const spy = vi.spyOn(THREE.InstancedMesh.prototype, 'setColorAt').mockImplementation(function (this: THREE.InstancedMesh, i, c) {
    if (!meshes.includes(this)) meshes.push(this);
    return real.call(this, i, c);
  });
  const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...props} />);
  // the fog plane is a DOM element here; give it the transform its frame writes
  Object.assign(container.querySelector('mesh')!, { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() });
  update.mockClear();
  for (const f of frames) f();
  spy.mockRestore();
  // particles use a 0.15 icosahedron, wisps a 0.3 one
  const level = (r: number) => Math.max(...meshes
    .filter((m) => (m.geometry as THREE.IcosahedronGeometry).parameters.radius === r)
    .map((m) => Math.max(...(m.instanceColor!.array as Float32Array))).slice(-1));
  const out = {
    particles: level(0.15), wisps: level(0.3),
    fog: Number(container.querySelector('meshbasicmaterial')?.getAttribute('opacity')),
    drift: update.mock.calls[0][4] as number,
  };
  cleanup();
  return out;
}

describe('WasmSceneEffects settings', () => {
  beforeEach(() => { vi.spyOn(console, 'error').mockImplementation(() => {}); }); // three elements in a DOM tree
  afterEach(() => { cleanup(); vi.restoreAllMocks(); });
  const base = { intensity: 0.3, wispOpacity: 0.4, fogOpacity: 0.05, particleDrift: 0.5 };

  it('fogOpacity is the fog plane opacity and nothing else', () => {
    const a = look(base), b = look({ ...base, fogOpacity: 0.15 });
    expect([a.fog, b.fog]).toEqual([0.05, 0.15]);
    expect({ ...b, fog: a.fog }).toEqual(a);
  });

  it('wispOpacity dims the wisps and nothing else', () => {
    const a = look(base), b = look({ ...base, wispOpacity: 0.2 });
    expect(b.wisps).toBeCloseTo(a.wisps / 2, 5);
    expect({ ...b, wisps: a.wisps }).toEqual(a);
  });

  it('particle opacity leaves the wisps and the fog alone', () => {
    const a = look(base), b = look({ ...base, intensity: 0.6 });
    expect(b.particles).toBeCloseTo(a.particles * 2, 5);
    expect({ ...b, particles: a.particles }).toEqual(a);
  });

  it('paints the fog at once, then about ten times a second, and never while it is off', () => {
    const run = (atmosphereEnabled: boolean) => {
      field.update.mockClear();
      const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled={atmosphereEnabled} />);
      const plane = container.querySelector('mesh');
      if (plane) Object.assign(plane, { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() });
      const calls: number[] = [];
      for (let k = 0; k < 101; k++) { for (const f of frames) f(); if (k === 0) calls.push(field.update.mock.calls.length); }
      calls.push(field.update.mock.calls.length);
      const time = field.update.mock.calls.reduce((a, c) => a + (c[0] as number), 0);
      cleanup();
      return { calls, time };
    };
    expect(run(false).calls).toEqual([0, 0]);
    const on = run(true); // 101 frames of 20 ms
    expect(on.calls[0]).toBe(1);
    expect(on.calls[1]).toBeGreaterThanOrEqual(17);
    expect(on.calls[1]).toBeLessThanOrEqual(21);
    expect(on.time).toBeGreaterThan(1.9); // it drifts by the clock, not by the number of paintings
    expect(on.time).toBeLessThanOrEqual(2.021);
  });

  it('particleDrift scales the particle clock: the default is the old pace, 0 holds still', () => {
    expect([0, 0.5, 2].map((particleDrift) => look({ ...base, particleDrift }).drift)).toEqual([0, 1, 4]);
  });
});
