/**
 * useDockCompact — fold the dock's dials into one menu when the dock does not fit, or
 * when the window is low: the dials make the dock nearly twice as high, and on a laptop
 * that height is the graph's.
 *
 * The dock body is capped at the viewport width (control-center.css
 * `.cc-dock-body`). When its content overflows that cap, `narrow` turns on and
 * MacroBar renders the five dials behind a single "Dials" button. It turns off
 * again only when the viewport is clearly wider than the width at which the
 * overflow happened (hysteresis), so the dock does not flicker at the boundary.
 * At 1024 px the old dock started 74 px off-screen (audit finding 4); this makes
 * that state impossible rather than tuning one breakpoint.
 */
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { observeResize } from '../primitives/observeResize';

const HYSTERESIS_PX = 48;

/** A browser window on a laptop of 768 or 900 lines, or of 1080 at 125 %. */
const LOW_WINDOW = '(max-height: 800px)';

const lowQuery = (): MediaQueryList | null =>
  typeof window !== 'undefined' && typeof window.matchMedia === 'function' ? window.matchMedia(LOW_WINDOW) : null;
const watchLow = (changed: () => void): (() => void) => {
  const query = lowQuery();
  query?.addEventListener?.('change', changed);
  return () => query?.removeEventListener?.('change', changed);
};
const isLow = (): boolean => lowQuery()?.matches ?? false;

export function useDockCompact<T extends HTMLElement>(): {
  ref: React.RefObject<T | null>;
  compact: boolean;
  /** The window is too narrow, not just low: words are left out or set below their controls. */
  narrow: boolean;
} {
  const ref = useRef<T>(null);
  const [narrow, setNarrow] = useState(false);
  const overflowAtRef = useRef<number | null>(null);
  const low = useSyncExternalStore(watchLow, isLow, () => false);
  const measuredLowRef = useRef(low);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || typeof window === 'undefined') return;
    // The element whose width is capped: the dock body (GlassPanel), else the bar itself.
    const box = (el.closest('.cc-dock-body') as HTMLElement | null) ?? el;

    // Another height draws another dock: what was too wide before says nothing about this one.
    if (measuredLowRef.current !== low) {
      measuredLowRef.current = low;
      overflowAtRef.current = null;
      if (narrow) { setNarrow(false); return; }
    }

    const check = () => {
      const overflowing = box.scrollWidth > box.clientWidth + 1;
      if (!narrow && overflowing) {
        overflowAtRef.current = window.innerWidth;
        setNarrow(true);
      } else if (narrow && overflowAtRef.current !== null && window.innerWidth > overflowAtRef.current + HYSTERESIS_PX) {
        overflowAtRef.current = null;
        setNarrow(false);
      }
    };

    check();
    return observeResize(box, check);
  }, [narrow, low]);

  return { ref, compact: narrow || low, narrow };
}
