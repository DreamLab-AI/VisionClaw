import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const made: boolean[] = [];
vi.mock('three/webgpu', () => ({
  WebGPURenderer: class {
    backend: object;
    constructor({ forceWebGL }: { forceWebGL: boolean }) {
      made.push(forceWebGL);
      this.backend = forceWebGL ? { isWebGLBackend: true } : { isWebGPUBackend: true };
    }
    init = async () => undefined;
    setPixelRatio() {}
    setSize() {}
    renderObject() {}
    dispose() {}
    debug = {};
  },
}));

beforeEach(() => {
  made.length = 0;
  localStorage.clear();
  vi.resetModules();
  vi.stubGlobal('ResizeObserver', undefined);
});
afterEach(() => vi.unstubAllGlobals());

it('turns a page that ran on WebGPU to WebGL2, once, without storing it', async () => {
  const { activeBackendIsWebGPU, createGemRenderer, fallBackToWebGL } = await import('../rendererFactory');
  expect(fallBackToWebGL()).toBe(false); // nothing has run yet
  const canvas = document.createElement('canvas');
  await createGemRenderer({ canvas });
  expect(activeBackendIsWebGPU()).toBe(true);
  expect(fallBackToWebGL()).toBe(true);
  await createGemRenderer({ canvas });
  expect(made).toEqual([false, true]);
  expect(activeBackendIsWebGPU()).toBe(false);
  expect(fallBackToWebGL()).toBe(false);
  expect(localStorage.getItem('visionclaw-force-webgl')).toBeNull();
});
