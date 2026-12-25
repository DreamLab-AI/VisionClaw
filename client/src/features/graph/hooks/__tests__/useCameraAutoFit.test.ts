/** ADR-2243: the first fit follows late panels and a growing graph, and stops for the user. */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const three = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('@react-three/fiber', () => ({ useThree: () => three.current }));

import { requestFit, useCameraAutoFit } from '../useCameraAutoFit';
import { highlightMask } from '../../state/highlightMask';
import { sharedNodeIndexResolver } from '../../state/nodeIndex';
import { LAYOUT_PLACED_EVENT } from '../../managers/dataManager/layoutFollow';

/** `n` nodes in a cube of half-size `r`, far from the origin so every row counts as placed. */
const cube = (n: number, r: number) => Float32Array.from({ length: n * 3 }, (_, i) =>
  (((i * 7919) % 1000) / 500 - 1) * r + 300);

let canvas: HTMLCanvasElement;
let camera: THREE.PerspectiveCamera;
let panel: HTMLElement;
const panelRect = { left: 0, top: 0, width: 0, height: 0 };

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
  canvas = document.createElement('canvas');
  Object.defineProperty(canvas, 'clientWidth', { value: 1280 });
  Object.defineProperty(canvas, 'clientHeight', { value: 800 });
  panel = document.createElement('div');
  panel.setAttribute('data-scene-occluder', '');
  Object.assign(panelRect, { left: 0, top: 0, width: 0, height: 0 });
  panel.getBoundingClientRect = () => ({ ...panelRect, right: panelRect.left + panelRect.width, bottom: panelRect.top + panelRect.height }) as DOMRect;
  document.body.append(canvas, panel);
  camera = new THREE.PerspectiveCamera(75, 1.6, 0.1, 5000);
  three.current = { camera, controls: { target: new THREE.Vector3(), update: () => {} }, gl: { domElement: canvas } };
});
afterEach(() => { cleanup(); panel.remove(); canvas.remove(); vi.useRealTimers(); });

function mount(count = 200, positions = cube(count, 100)) {
  const ref = { current: positions };
  const hook = renderHook(({ n }) => useCameraAutoFit(ref, n), { initialProps: { n: count } });
  hook.result.current.tickFit();
  return { ref, hook, at: camera.position.clone() };
}
const moved = (from: THREE.Vector3) => camera.position.distanceTo(from) > 1;
const openPanel = () => Object.assign(panelRect, { left: 880, top: 0, width: 400, height: 800 });

describe('useCameraAutoFit follow-up', () => {
  it('reframes once a panel has settled, not while nothing changes', () => {
    const { at } = mount();
    vi.advanceTimersByTime(3000);
    expect(moved(at)).toBe(false);
    openPanel();
    vi.advanceTimersByTime(500);
    expect(moved(at)).toBe(false);
    vi.advanceTimersByTime(1000);
    expect(moved(at)).toBe(true);
  });

  it('reframes a graph that grows after the first fit, with the rows it has now', () => {
    const { ref, hook, at } = mount(50, cube(50, 40));
    ref.current = cube(400, 200);
    hook.rerender({ n: 400 });
    vi.advanceTimersByTime(1500);
    expect(moved(at)).toBe(true);
    const grown = camera.position.clone();
    // as far away as a fresh fit of the grown graph would be
    const fresh = mount(400, cube(400, 200)).at;
    expect(grown.distanceTo(fresh)).toBeLessThan(1);
  });

  it.each([
    ['a press on the canvas', () => canvas.dispatchEvent(new Event('pointerdown'))],
    ['the wheel', () => canvas.dispatchEvent(new Event('wheel'))],
    ['a camera moved by anything else', () => camera.position.x += 5],
  ])('%s ends it', (_name, touch) => {
    mount();
    touch();
    const at = camera.position.clone();
    openPanel();
    vi.advanceTimersByTime(5000);
    expect(moved(at)).toBe(false);
  });

  it('holdCamera and unmounting end it; it ends by itself after a while', () => {
    const { hook } = mount();
    expect(vi.getTimerCount()).toBe(1);
    hook.result.current.holdCamera();
    expect(vi.getTimerCount()).toBe(0);
    const second = mount();
    expect(vi.getTimerCount()).toBe(1);
    second.hook.unmount();
    expect(vi.getTimerCount()).toBe(0);
    mount();
    vi.advanceTimersByTime(21_000);
    expect(vi.getTimerCount()).toBe(0);
  });
});

/** ADR-2251: a client without the stream is moved long after the first fit stopped following. */
describe('useCameraAutoFit after a later layout is placed', () => {
  const place = (m: ReturnType<typeof mount>) => {
    m.ref.current = cube(200, 400);
    window.dispatchEvent(new Event(LAYOUT_PLACED_EVENT));
    m.hook.result.current.tickFit();
  };

  it('reframes an untouched camera, although the follow-up of the first fit has ended', () => {
    const m = mount();
    vi.advanceTimersByTime(60_000);
    place(m);
    expect(moved(m.at)).toBe(true);
  });

  it.each([
    ['the user has pressed on the canvas', () => canvas.dispatchEvent(new Event('pointerdown'))],
    ['the user has used the wheel', () => canvas.dispatchEvent(new Event('wheel'))],
    ['the camera has been moved', () => { camera.position.x += 5; }],
  ])('leaves it alone when %s', (_name, touch) => {
    const m = mount();
    vi.advanceTimersByTime(60_000);
    touch();
    const at = camera.position.clone();
    place(m);
    vi.advanceTimersByTime(5000);
    expect(moved(at)).toBe(false);
  });

  it('stops listening when unmounted', () => {
    const removed = vi.spyOn(window, 'removeEventListener');
    mount().hook.unmount();
    expect(removed.mock.calls.map(([type]) => type)).toContain(LAYOUT_PLACED_EVENT);
    removed.mockRestore();
  });
});

describe('a fit to the matches of a filter', () => {
  const ids = Array.from({ length: 200 }, (_, i) => String(i));
  beforeEach(() => highlightMask.setIndexResolver(() => new Map(ids.map((id, i) => [id, i]))));
  afterEach(() => { highlightMask.clearSource('t'); highlightMask.setIndexResolver(sharedNodeIndexResolver); });
  const fit = (m: ReturnType<typeof mount>) => { requestFit('matches'); m.hook.result.current.tickFit(); };
  const onScreen = (p: Float32Array, i: number) => {
    camera.updateMatrixWorld();
    const v = new THREE.Vector3(p[i * 3], p[i * 3 + 1], p[i * 3 + 2]).project(camera);
    return Math.abs(v.x) <= 1 && Math.abs(v.y) <= 1 && v.z < 1;
  };

  it('brings them into view, closer than the whole', () => {
    const positions = cube(200, 100);
    const m = mount(200, positions);
    const whole = camera.position.distanceTo(new THREE.Vector3(300, 300, 300));
    const found = ids.filter((_, i) => positions[i * 3] > 360).slice(0, 5);
    highlightMask.setFilter('t', found);
    fit(m);
    expect(found.every((id) => onScreen(positions, Number(id)))).toBe(true);
    const centre = found.reduce((c, id) => c.add(new THREE.Vector3(...positions.subarray(Number(id) * 3, Number(id) * 3 + 3))), new THREE.Vector3()).divideScalar(found.length);
    expect(camera.position.distanceTo(centre)).toBeLessThan(whole);
  });

  it('leaves the camera alone where nothing passes, or no filter is on', () => {
    const m = mount();
    fit(m);
    expect(moved(m.at)).toBe(false);
    highlightMask.setFilter('t', []);
    fit(m);
    expect(moved(m.at)).toBe(false);
  });
});
