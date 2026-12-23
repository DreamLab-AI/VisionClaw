/**
 * The DOM overlays that cover part of the canvas: panels, dock, legend, notice.
 * They mark themselves with SCENE_OCCLUDER_ATTR; the camera frames what matters
 * in the part they leave free, and labels are not drawn underneath them.
 */
import type { Rect } from './sceneFitBounds';

/** attribute marking a DOM overlay the fit keeps the scene out from under */
export const SCENE_OCCLUDER_ATTR = 'data-scene-occluder';

/** canvas-relative rects of the visible overlays marked SCENE_OCCLUDER_ATTR */
export function occluderRects(canvas: HTMLElement): Rect[] {
  if (typeof document === 'undefined') return [];
  const c = canvas.getBoundingClientRect();
  const out: Rect[] = [];
  document.querySelectorAll(`[${SCENE_OCCLUDER_ATTR}]`).forEach((el) => {
    const b = el.getBoundingClientRect();
    if (b.width <= 0 || b.height <= 0) return;
    out.push({ left: b.left - c.left, top: b.top - c.top, right: b.right - c.left, bottom: b.bottom - c.top });
  });
  return out;
}

/** The overlays and the canvas size as one comparable key: it changes when the free area may have. */
export function occluderKey(canvas: HTMLElement): string {
  return [`${canvas.clientWidth}x${canvas.clientHeight}`,
    ...occluderRects(canvas).map((r) => [r.left, r.top, r.right, r.bottom].map(Math.round).join(','))].join(';');
}
