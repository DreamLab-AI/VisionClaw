/** Each Atmosphere setting drives the layer it names, and only that one. */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const frames = new Set<() => void>();
const view = new THREE.PerspectiveCamera();
vi.mock('@react-three/fiber', () => ({
  useThree: () => ({ camera: view }),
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
  isDisposed: false, setDriftSpeed: vi.fn(), update: vi.fn(), begin: vi.fn(), paintRows: vi.fn(() => true), width: 1, height: 1,
  getPositions: () => new Float32Array(3), getOpacities: () => new Float32Array([1]), getSizes: () => new Float32Array([1]),
  getHues: () => new Float32Array([0]), getPixels: () => new Uint8Array(4),
};
/** The fog's own field: another one after a change of "Fog detail". */
const fog: { now: unknown } = { now: field };
vi.mock('../../../../hooks/useWasmSceneEffects', () => ({
  useWasmSceneEffects: () => ({ ready: true, failed: false, particles: field, wisps: field, atmosphere: fog.now, update }),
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

  /** A fog field that paints as the real one does: each painting fills the pixels with its own number, row by row. */
  const made = (size: number, first: number) => {
    const pixels = new Uint8Array(size * size * 4);
    const bands: number[] = [];
    let next = size;
    let value = first - 1;
    const paint = (rows: number) => {
      const to = Math.min(size, next + rows);
      pixels.fill(value, next * size * 4, to * size * 4);
      next = to;
      return to === size;
    };
    const start = () => { value += 1; next = 0; };
    return {
      ...field, width: size, height: size, bands,
      update: vi.fn((_dt: number) => { start(); paint(size); }),
      begin: vi.fn((_dt: number) => start()),
      paintRows: vi.fn((rows: number) => { bands.push(rows); return paint(rows); }),
      getPixels: () => pixels,
    };
  };
  const sent: THREE.DataTexture[] = [];
  const watchUploads = () => vi.spyOn(THREE.Texture.prototype, 'needsUpdate', 'set')
    .mockImplementation(function (this: THREE.Texture) { sent.push(this as THREE.DataTexture); });
  /** One frame: the textures sent in it, as [width, every value among its pixels]. */
  const frame = () => {
    sent.length = 0;
    for (const f of frames) f();
    return sent.map((t) => [t.image.width, ...new Set(t.image.data as Uint8Array)]);
  };
  const stand = (container: HTMLElement) =>
    Object.assign(container.querySelector('mesh')!, { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() });

  it('paints the fog at once, then about ten times a second, and never while it is off', () => {
    const run = (atmosphereEnabled: boolean) => {
      const own = made(64, 1);
      fog.now = own;
      const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled={atmosphereEnabled} />);
      if (container.querySelector('mesh')) stand(container);
      const count = () => own.update.mock.calls.length + own.begin.mock.calls.length;
      for (const f of frames) f();
      const first = count();
      for (let k = 0; k < 100; k++) for (const f of frames) f();
      const time = [...own.update.mock.calls, ...own.begin.mock.calls].reduce((a, c) => a + c[0], 0);
      cleanup();
      return { first, all: count(), time };
    };
    try {
      expect(run(false)).toMatchObject({ first: 0, all: 0 });
      const on = run(true); // 101 frames of 20 ms
      expect(on.first).toBe(1);
      expect(on.all).toBeGreaterThanOrEqual(17);
      expect(on.all).toBeLessThanOrEqual(21);
      expect(on.time).toBeGreaterThan(1.9); // it drifts by the clock, not by the number of paintings
      expect(on.time).toBeLessThanOrEqual(2.021);
    } finally { fog.now = field; }
  });

  it('spreads each later painting over several frames and sends it only when it is whole', () => {
    const own = made(64, 1);
    fog.now = own;
    watchUploads();
    try {
      const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled />);
      stand(container);
      expect(frame()).toEqual([[64, 1]]); // the new texture, at once
      const seen: unknown[] = [];
      const atFrame: number[] = [];
      for (let k = 1; k <= 40; k++) for (const upload of frame()) { seen.push(upload); atFrame.push(k); }
      // every upload is one whole painting, the next one each time
      expect(seen).toEqual(seen.map((_, i) => [64, i + 2]));
      expect(seen.length).toBeGreaterThanOrEqual(6);
      expect(Math.max(...own.bands)).toBe(16); // a quarter of the texture in a 20 ms frame
      expect(own.bands.length).toBeGreaterThanOrEqual(seen.length * 4);
      expect(atFrame[1] - atFrame[0]).toBeGreaterThanOrEqual(5); // ten a second, as before
      expect(atFrame[1] - atFrame[0]).toBeLessThanOrEqual(6);
    } finally { fog.now = field; }
  });

  it('paints a new texture at once after a change of detail, also in the middle of a painting', () => {
    watchUploads();
    try {
      fog.now = made(64, 7);
      const { container, rerender } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled />);
      stand(container);
      expect(frame()).toEqual([[64, 7]]);
      for (let k = 0; k < 6; k++) expect(frame()).toEqual([]); // a second painting is under way
      const next = made(4, 9);
      fog.now = next;
      rerender(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled atmosphereResolution={4} />);
      expect(frame()).toEqual([[4, 9]]);
      expect(frame()).toEqual([]);
      expect(next.paintRows).not.toHaveBeenCalled();
    } finally { fog.now = field; }
  });

  it('keeps the fog in front of the camera on every frame, also between two paintings', () => {
    const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled />);
    const plane = Object.assign(container.querySelector('mesh')!, { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() });
    field.update.mockClear();
    try {
      for (const x of [0, 10, 20]) {
        view.position.set(x, 0, 0);
        for (const f of frames) f();
        expect(plane.position.toArray()).toEqual([x, 0, -90]);
      }
      expect(field.update).toHaveBeenCalledTimes(1); // the last two frames painted nothing
    } finally { view.position.set(0, 0, 0); }
  });

  it('turns the fog with the camera', () => {
    const { container } = render(<WasmSceneEffects particleCount={1} wispCount={1} {...base} atmosphereEnabled />);
    const plane = Object.assign(container.querySelector('mesh')!, { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() });
    try {
      for (const [yaw, ahead] of [[Math.PI / 2, [-90, 0, 0]], [Math.PI, [0, 0, 90]], [0, [0, 0, -90]]] as const) {
        view.quaternion.setFromAxisAngle(new THREE.Vector3(0, 1, 0), yaw);
        for (const f of frames) f();
        expect(plane.quaternion.angleTo(view.quaternion)).toBeCloseTo(0, 6);
        plane.position.toArray().forEach((v, i) => expect(v).toBeCloseTo(ahead[i], 6));
      }
    } finally { view.quaternion.identity(); }
  });

  it('particleDrift scales the particle clock: the default is the old pace, 0 holds still', () => {
    expect([0, 0.5, 2].map((particleDrift) => look({ ...base, particleDrift }).drift)).toEqual([0, 1, 4]);
  });
});
