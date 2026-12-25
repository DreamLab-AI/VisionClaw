import * as THREE from 'three';
import { reportStart, watchDeviceLoss, type DeviceLossInfo } from './deviceLoss';
import { installPipelineErrorWatch, installShaderErrorWatch, notifyRenderFault } from './renderFaults';
import type { RendererCapabilities } from '../features/settings/config/settings';
import { createLogger } from '../utils/loggerConfig';

const logger = createLogger('GemRenderer');

/** WebGPU adapter info shape for capabilities reporting. */
interface GPUAdapterInfo {
  description?: string;
  device?: string;
}

/** The subset of three's WebGPURenderer (three/webgpu) this factory touches. */
interface WebGPURendererInstance extends THREE.WebGLRenderer {
  backend?: {
    isWebGPUBackend?: boolean;
    isWebGLBackend?: boolean;
    gl?: WebGL2RenderingContext;
    adapter?: { info?: GPUAdapterInfo } & GPUAdapterInfo;
  };
  init: () => Promise<void>;
  dispose: () => Promise<void>;
  renderObject: (object: THREE.Object3D, ...rest: unknown[]) => void;
  onDeviceLost?: (info: DeviceLossInfo) => void;
  __resizeObserver?: ResizeObserver;
}

/**
 * Runtime renderer capabilities — populated after renderer init.
 * Read by the settings panel to display active rendering features.
 */
export let rendererCapabilities: RendererCapabilities = {
  backend: 'webgl',
  tslMaterialsActive: true,
  nodeBasedBloom: true,
  gpuAdapterName: 'unknown',
  maxTextureSize: 0,
  pixelRatio: 1,
};

/**
 * Detect XR headset user agents (Quest 3, Oculus Browser, etc.)
 * for pixel ratio capping and WebGPU init timeout.
 */
function isXRHeadsetBrowser(): boolean {
  if (typeof navigator === 'undefined') return false;
  const ua = navigator.userAgent || '';
  return /Quest|OculusBrowser|Pico|VR/i.test(ua);
}

/**
 * Resolve a max pixel ratio appropriate for the device.
 * XR headsets get capped to 1.0 to avoid GPU memory blowup on
 * the stereoscopic render targets (each eye = full resolution).
 */
function getMaxPixelRatio(): number {
  return isXRHeadsetBrowser() ? 1.0 : 2.0;
}

/**
 * Force three's WebGL2 backend even where WebGPU is available. Toggled from
 * the Effects tab and persisted in localStorage (`visionclaw-force-webgl`);
 * maps to WebGPURenderer's `forceWebGL: true`. Needs a reload: R3F cannot swap
 * the renderer of a live Canvas.
 */
export let forceWebGLOverride = typeof localStorage !== 'undefined'
  && localStorage.getItem('visionclaw-force-webgl') === 'true';

export function setForceWebGLOverride(force: boolean) {
  forceWebGLOverride = force;
  if (typeof localStorage !== 'undefined') {
    if (force) {
      localStorage.setItem('visionclaw-force-webgl', 'true');
    } else {
      localStorage.removeItem('visionclaw-force-webgl');
    }
  }
}

/**
 * WebGPU started and then failed: draw on WebGL2 until the page is loaded again. The stored
 * choice is untouched, so a passing fault does not cost the user WebGPU for good. False when the
 * renderer is on WebGL2 already and there is nothing left to fall back to.
 */
export function fallBackToWebGL(): boolean {
  if (forceWebGLOverride || !activeBackendIsWebGPU()) return false;
  logger.warn('[GemRenderer] WebGPU failed while running; using the WebGL2 backend for this visit');
  forceWebGLOverride = true;
  return true;
}

/**
 * True only for three's real WebGPU backend. Reads the backend's own
 * `isWebGPUBackend` / `isWebGLBackend` flags, never `constructor.name`:
 * production minification renames the class (ML review, 2026-11-01).
 */
export function backendIsWebGPU(backend: unknown): boolean {
  const b = backend as { isWebGPUBackend?: boolean; isWebGLBackend?: boolean } | null | undefined;
  return b?.isWebGPUBackend === true && b?.isWebGLBackend !== true;
}

/** Whether the live renderer runs on the WebGPU backend (false on the WebGL2 fallback). */
export function activeBackendIsWebGPU(): boolean {
  return rendererCapabilities.backend === 'webgpu';
}

/** Quest 3's Oculus Browser can hang negotiating a WebGPU adapter. */
const INIT_TIMEOUT_MS = 5000;

/**
 * Renderer factory for R3F <Canvas gl={createGemRenderer}>.
 *
 * The one desktop renderer is three's WebGPURenderer. Where WebGPU is missing
 * it runs on its own WebGL2 backend (WebGPURenderer.getFallback →
 * WebGLBackend); every material is TSL, so both backends draw the same
 * scene. `forceWebGLOverride` asks for the WebGL2 backend outright, and a
 * WebGPU init that hangs past INIT_TIMEOUT_MS is retried on it. DeviceLossGuard
 * hears the outcome through reportStart.
 */
export function createGemRenderer(defaultProps: Record<string, unknown>) {
  const canvas = defaultProps.canvas as HTMLCanvasElement;
  return reportStart(canvas, async () => {
    const renderer = await buildGemRenderer(defaultProps);
    renderers.set(canvas, renderer);
    // The canvas went while the renderer was starting: whoever took it away found nothing to release.
    if (!canvas.isConnected) void releaseRenderer(canvas);
    return renderer;
  });
}

const renderers = new WeakMap<HTMLCanvasElement, WebGPURendererInstance>();

/**
 * Let go of the renderer of a canvas that has left the page. React Three Fiber does not dispose of this
 * kind of renderer: three's own frame loop and the listeners on shared textures would then keep it, its
 * canvas and its WebGL context for good, and a browser gives a page only 16 of those.
 */
export async function releaseRenderer(canvas: HTMLCanvasElement): Promise<void> {
  const renderer = renderers.get(canvas);
  // StrictMode rehearses an unmount and keeps the canvas.
  if (!renderer || canvas.isConnected) return;
  renderers.delete(canvas);
  renderer.__resizeObserver?.disconnect();
  const gl = renderer.backend?.isWebGLBackend ? renderer.backend.gl : undefined;
  try {
    await renderer.dispose();
  } catch (err) {
    logger.warn('[GemRenderer] Disposing of a renderer failed:', err);
  }
  if (gl) giveBackContext(gl);
}

const DRAINED_POLL_MS = 250;

/**
 * three leaves the context of a canvas it was given alone, so it would wait for the garbage collector.
 * `loseContext` holds the page until every frame already queued is drawn, which took the software renderer
 * up to 30 s: ask for it once the queue is empty.
 */
function giveBackContext(gl: WebGL2RenderingContext): void {
  if (gl.isContextLost()) return;
  const queued = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
  gl.flush();
  const look = () => {
    if (gl.isContextLost()) return;
    if (queued && gl.getSyncParameter(queued, gl.SYNC_STATUS) !== gl.SIGNALED) { setTimeout(look, DRAINED_POLL_MS); return; }
    gl.getExtension('WEBGL_lose_context')?.loseContext();
  };
  setTimeout(look, 0);
}

async function buildGemRenderer(defaultProps: Record<string, unknown>) {
  const canvas = defaultProps.canvas as HTMLCanvasElement;
  const maxDPR = getMaxPixelRatio();
  const { WebGPURenderer } = await import('three/webgpu') as unknown as {
    WebGPURenderer: new (opts: Record<string, unknown>) => WebGPURendererInstance;
  };
  const make = (forceWebGL: boolean) => new WebGPURenderer({
    canvas,
    antialias: true,
    alpha: true,
    powerPreference: 'high-performance',
    forceWebGL,
  });

  if (forceWebGLOverride) logger.info('[GemRenderer] WebGL2 backend asked for (stored choice, or WebGPU failed on this page)');
  let renderer = make(forceWebGLOverride);
  try {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error(`WebGPU init timed out (${INIT_TIMEOUT_MS / 1000}s)`)), INIT_TIMEOUT_MS);
    });
    try { await Promise.race([renderer.init(), timeout]); } finally { clearTimeout(timer); }
  } catch (err) {
    if (forceWebGLOverride) throw err;
    logger.warn('[GemRenderer] WebGPU init failed; retrying on the WebGL2 backend:', err);
    renderer.dispose();
    renderer = make(true);
    await renderer.init();
  }

  watchDeviceLoss(renderer);

  const webgpu = backendIsWebGPU(renderer.backend);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.0;
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.setPixelRatio(Math.min(window.devicePixelRatio, maxDPR));

  // R3F measures the container before the async init() resolves, so the
  // backend surface may be 0×0 until a resize. Apply the size now when the
  // canvas has layout, and re-apply it from a ResizeObserver otherwise.
  const rect = canvas.getBoundingClientRect();
  if (rect.width > 0 && rect.height > 0) {
    renderer.setSize(rect.width, rect.height, false);
  }
  if (typeof ResizeObserver !== 'undefined') {
    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const w = entry.contentRect.width;
      const h = entry.contentRect.height;
      if (w > 0 && h > 0) renderer.setSize(w, h, false);
    });
    ro.observe(canvas);
    renderer.__resizeObserver = ro;
  }

  // ADR-2181 D4, no silent skip. Pipeline (WebGPU) and program (WebGL2)
  // failures never throw; route them to the per-material fault handlers.
  installPipelineErrorWatch(
    THREE.setConsoleFunction as unknown as Parameters<typeof installPipelineErrorWatch>[0],
    THREE.getConsoleFunction as unknown as Parameters<typeof installPipelineErrorWatch>[1],
  );
  installShaderErrorWatch(renderer);

  // A draw that throws (transient invalid draw parameters during async init,
  // third-party geometry) skips that object instead of killing the frame.
  // Objects that must not vanish silently count every throw; their handlers
  // fall back after repeated throws (renderFaults.debounceFault).
  const origRenderObject = renderer.renderObject.bind(renderer);
  const warnedObjects = new WeakSet<object>();
  renderer.renderObject = function (object: THREE.Object3D, ...rest: unknown[]) {
    try {
      return origRenderObject(object, ...rest);
    } catch (err: unknown) {
      if (!warnedObjects.has(object)) {
        warnedObjects.add(object);
        console.warn(
          '[GemRenderer] renderObject skipped:',
          object?.name || object?.type || object?.uuid,
          err instanceof Error ? err.message : err,
        );
      }
      notifyRenderFault(object, err);
    }
  };

  const pixelRatio = Math.min(window.devicePixelRatio, maxDPR);
  if (webgpu) {
    const adapterInfo = (renderer.backend?.adapter?.info ?? renderer.backend?.adapter ?? {}) as GPUAdapterInfo;
    rendererCapabilities = {
      backend: 'webgpu',
      tslMaterialsActive: true,
      nodeBasedBloom: true,
      gpuAdapterName: adapterInfo.description || adapterInfo.device || 'WebGPU',
      maxTextureSize: 16384, // WebGPU minimum guaranteed
      pixelRatio,
    };
  } else {
    const gl2 = renderer.backend?.gl;
    rendererCapabilities = {
      backend: 'webgl',
      tslMaterialsActive: true,
      nodeBasedBloom: true,
      gpuAdapterName: (gl2?.getParameter(gl2.RENDERER) as string) || 'WebGL2',
      maxTextureSize: (gl2?.getParameter(gl2.MAX_TEXTURE_SIZE) as number) || 4096,
      pixelRatio,
    };
  }

  if (isXRHeadsetBrowser()) logger.info('[GemRenderer] XR headset detected — pixel ratio capped to', maxDPR);
  logger.info(`[GemRenderer] WebGPURenderer initialised on the ${webgpu ? 'WebGPU' : 'WebGL2'} backend`);
  return renderer;
}
