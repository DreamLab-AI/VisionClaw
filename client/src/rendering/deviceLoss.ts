/**
 * Graphics device loss (a driver reset, GPU memory pressure, a laptop waking).
 *
 * three marks the renderer lost and then returns early from every draw. It never recovers, so
 * without a listener the last picture stays on screen and looks like a settled graph.
 */

export interface DeviceLossInfo { api?: string; message?: string; reason?: string | null }

type Listener = (info: DeviceLossInfo) => void;
const listeners = new Set<Listener>();

export function onDeviceLoss(listener: Listener): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

type StartListener = (error: unknown) => void;
const startListeners = new Set<StartListener>();

/** Hear how each attempt to create a renderer ended: null when it worked, else the error. */
export function onRendererStart(listener: StartListener): () => void {
  startListeners.add(listener);
  return () => { startListeners.delete(listener); };
}

/**
 * React Three Fiber does not await its renderer factory where an error boundary could see it,
 * so a rejected factory leaves a blank canvas and no message. Report it here instead.
 */
export async function reportStart<T>(canvas: { isConnected: boolean } | undefined, create: () => Promise<T>): Promise<T> {
  // An attempt may end after its canvas was replaced; that one says nothing about the new canvas.
  const tell = (error: unknown) => {
    if (canvas?.isConnected !== false) startListeners.forEach((listener) => listener(error));
  };
  try {
    const renderer = await create();
    tell(null);
    return renderer;
  } catch (error) {
    tell(error ?? new Error('Renderer creation failed'));
    throw error;
  }
}

/** Report losses from `renderer`, whichever backend it runs on. three's own handler still runs. */
export function watchDeviceLoss(renderer: {
  onDeviceLost?: (info: DeviceLossInfo) => void;
  domElement?: { isConnected: boolean };
}): void {
  const own = renderer.onDeviceLost;
  renderer.onDeviceLost = (info) => {
    own?.call(renderer, info);
    // The browser may take the context of a canvas already replaced; nobody is looking at that.
    if (renderer.domElement?.isConnected === false) return;
    listeners.forEach((listener) => listener(info));
  };
}
