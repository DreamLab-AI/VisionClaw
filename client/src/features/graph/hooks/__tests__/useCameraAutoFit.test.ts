/** ADR-2243: the first fit follows late panels and a growing graph, and stops for the user. */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const three = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('@react-three/fiber', () => ({ useThree: () => three.current }));

import { requestFit, useCameraAutoFit } from '../useCameraAutoFit';
import { highlightMask } from '../../state/highlightMask';
import { sharedNodeIndexResolver } from '../../state/nodeIndex';
import { exploreStore } from '../../explore/exploreStore';
import { showPathNodes } from '../../explore/filterRegistry';
import type { Node } from '../../managers/graphDataManager';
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
  // A cloud of 195, and five of another domain close together, well away from it.
  const FAR = [900, 300, 300];
  const rows = [195, 196, 197, 198, 199];
  const scene = () => {
    const p = cube(200, 100);
    rows.forEach((r, k) => p.set([FAR[0] + k, FAR[1] - k, FAR[2] + k], r * 3));
    return p;
  };
  const nodes = Array.from({ length: 200 }, (_, i) => ({
    id: String(i), label: `n${i}`, position: { x: 0, y: 0, z: 0 },
    metadata: { type: 'page', domain: i >= 195 ? 'far' : 'near', maturity: 'draft' },
  })) as unknown as Node[];
  const index = new Map(nodes.map((n, i) => [String(n.id), i]));
  beforeEach(() => {
    highlightMask.setIndexResolver(() => index);
    exploreStore.setTable({ nodes, indexMap: index, nodeFilter: { includeLinkedPages: false } });
  });
  afterEach(() => { showPathNodes(null); exploreStore.reset(); highlightMask.setIndexResolver(sharedNodeIndexResolver); });

  const only = (column: string, ...values: string[]) => exploreStore.setClause('categories', { kind: 'values', column, values });
  const fit = (m: ReturnType<typeof mount>) => { requestFit('matches'); m.hook.result.current.tickFit(); };
  const from = (p: number[]) => camera.position.distanceTo(new THREE.Vector3(...p));
  const nudge = (m: ReturnType<typeof mount>) => { m.ref.current = m.ref.current.map((v) => v + 0.01); };

  it('brings exactly them into view', () => {
    const m = mount(200, scene());
    only('domain', 'far');
    fit(m);
    expect(from(FAR)).toBeLessThan(100);
    only('domain', 'near');
    fit(m);
    expect(from(FAR)).toBeGreaterThan(400);
    expect(from([300, 300, 300])).toBeLessThan(400);
  });

  it('frames them also while a path is shown or a node is selected', () => {
    const m = mount(200, scene());
    only('domain', 'far');
    showPathNodes(['1', '2']);
    exploreStore.setGraphSelection(['1', '2']);
    fit(m);
    expect(from(FAR)).toBeLessThan(100);
  });

  it('frames every node where all of them pass, and moves nothing where none does', () => {
    const m = mount(200, scene());
    only('maturity', 'draft');
    fit(m);
    expect(moved(m.at)).toBe(true);
    expect(from(FAR)).toBeGreaterThan(100);
    const at = camera.position.clone();
    only('domain', 'nowhere');
    fit(m);
    expect(moved(at)).toBe(false);
  });

  it('leaves out a match the layout has not placed', () => {
    const p = scene();
    p.set([0, 0, 0], 199 * 3);
    const m = mount(200, p);
    only('domain', 'far');
    fit(m);
    expect(from(FAR)).toBeLessThan(100);
  });

  it('follows its matches, but never to those of another filter', () => {
    const m = mount(200, scene());
    only('domain', 'far');
    fit(m);
    let at = camera.position.clone();
    m.ref.current = m.ref.current.map((v) => v + 50);
    vi.advanceTimersByTime(1500);
    expect(moved(at)).toBe(true);

    at = camera.position.clone();
    only('domain', 'near');
    nudge(m);
    vi.advanceTimersByTime(3000);
    window.dispatchEvent(new Event(LAYOUT_PLACED_EVENT));
    m.hook.result.current.tickFit();
    expect(moved(at)).toBe(false);
  });
});
