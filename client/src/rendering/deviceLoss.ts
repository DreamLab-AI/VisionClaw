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
