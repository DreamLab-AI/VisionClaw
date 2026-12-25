import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const three = vi.hoisted(() => ({ made: [] as Array<{ dispose: ReturnType<typeof vi.fn> }>, starting: Promise.resolve() as Promise<void>, lost: vi.fn(), drawn: true }));
vi.mock('three/webgpu', () => ({
  WebGPURenderer: class {
    backend = { isWebGLBackend: true, gl: { getParameter: () => 1, isContextLost: () => three.lost.mock.calls.length > 0, getExtension: () => ({ loseContext: three.lost }),
      SIGNALED: 1, fenceSync: () => ({}), flush: () => undefined, getSyncParameter: () => (three.drawn ? 1 : 0) } };
    dispose = vi.fn(async () => undefined);
    debug = {};
    constructor() { three.made.push(this); }
    init = () => three.starting;
    setPixelRatio() {}
    setSize() {}
    renderObject() {}
  },
}));
const watching = new Set<object>();
class Observer { observe() { watching.add(this); } disconnect() { watching.delete(this); } }

import { createGemRenderer, releaseRenderer } from '../rendererFactory';

const canvasOnPage = () => document.body.appendChild(document.createElement('canvas'));

beforeEach(() => {
  three.made.length = 0;
  three.starting = Promise.resolve();
  three.lost.mockClear();
  three.drawn = true;
  watching.clear();
  vi.stubGlobal('ResizeObserver', Observer);
});
afterEach(() => { vi.unstubAllGlobals(); document.body.replaceChildren(); });

it('disposes of the renderer of a canvas that left the page, and gives its context back, once', async () => {
  const canvas = canvasOnPage();
  await createGemRenderer({ canvas });
  expect(watching.size).toBe(1);
  canvas.remove();
  await releaseRenderer(canvas);
  await releaseRenderer(canvas);
  await vi.waitFor(() => expect(three.lost).toHaveBeenCalledTimes(1));
  expect(three.made[0].dispose).toHaveBeenCalledTimes(1);
  expect(watching.size).toBe(0);
});

it('leaves a renderer alone while its canvas is on the page', async () => {
  const canvas = canvasOnPage();
  await createGemRenderer({ canvas });
  await releaseRenderer(canvas);
  expect(three.made[0].dispose).not.toHaveBeenCalled();
  expect(three.lost).not.toHaveBeenCalled();
});

it('releases a renderer that was still starting when its canvas went', async () => {
  let started: () => void = () => undefined;
  three.starting = new Promise((resolve) => { started = resolve; });
  const canvas = canvasOnPage();
  const renderer = createGemRenderer({ canvas });
  await vi.waitFor(() => expect(three.made).toHaveLength(1));
  canvas.remove();
  await releaseRenderer(canvas); // nothing to release yet
  started();
  await renderer;
  await vi.waitFor(() => expect(three.lost).toHaveBeenCalledTimes(1));
  expect(three.made[0].dispose).toHaveBeenCalledTimes(1);
});

it('gives the context back also when disposing fails', async () => {
  const canvas = canvasOnPage();
  await createGemRenderer({ canvas });
  three.made[0].dispose.mockRejectedValueOnce(new Error('half gone'));
  canvas.remove();
  await releaseRenderer(canvas);
  await vi.waitFor(() => expect(three.lost).toHaveBeenCalledTimes(1));
});

it('does not take the context back while frames are still queued, for that would hold up the page', async () => {
  const canvas = canvasOnPage();
  await createGemRenderer({ canvas });
  canvas.remove();
  three.drawn = false;
  vi.useFakeTimers();
  try {
    await releaseRenderer(canvas);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(three.lost).not.toHaveBeenCalled();
    three.drawn = true;
    await vi.advanceTimersByTimeAsync(500);
    expect(three.lost).toHaveBeenCalledTimes(1);
  } finally { vi.useRealTimers(); }
});
