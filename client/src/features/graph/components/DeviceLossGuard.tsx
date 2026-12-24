import React, { useCallback, useEffect, useRef, useState } from 'react';
import { onDeviceLoss, onRendererStart } from '../../../rendering/deviceLoss';
import { fallBackToWebGL } from '../../../rendering/rendererFactory';
import { holdView, releaseView } from '../state/heldView';

/** Time for a reset driver to come back before the canvas is rebuilt. */
export const AUTO_RESTORE_DELAY_MS = 1000;
/** A loss this soon after a rebuild is the same trouble: leave the next try to the user. */
export const REPEAT_LOSS_MS = 60_000;

const MESSAGES = {
  lost: ['The graphics device was reset', 'The picture has stopped. Restore draws it again from where you were.'],
  failed: ['The graph could not be drawn', 'The browser did not provide a graphics device. Wait a moment, then try again.'],
} as const;

/**
 * Rebuilds its children, which hold the canvas, after the graphics device is lost: once by
 * itself, once more on WebGL2 if WebGPU is lost again soon, and after that only when the user
 * asks, so a device that keeps failing cannot loop.
 * A canvas that gets no renderer at all, first time or on a rebuild, also waits for the user.
 */
export const DeviceLossGuard: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [canvasKey, setCanvasKey] = useState(0);
  const [trouble, setTrouble] = useState<keyof typeof MESSAGES | null>(null);
  const lastRestore = useRef(-Infinity);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const restore = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    lastRestore.current = Date.now();
    holdView();
    setTrouble(null);
    setCanvasKey((key) => key + 1);
  }, []);

  useEffect(() => {
    const stopLoss = onDeviceLoss(() => {
      setTrouble('lost');
      if (timer.current !== null) return;
      if (Date.now() - lastRestore.current > REPEAT_LOSS_MS || fallBackToWebGL()) {
        timer.current = setTimeout(restore, AUTO_RESTORE_DELAY_MS);
      }
    });
    const stopStart = onRendererStart((error) => {
      // React Three Fiber tries again when the canvas is resized, and that try may work.
      setTrouble((now) => (error !== null ? 'failed' : now === 'failed' ? null : now));
    });
    return () => {
      stopLoss();
      stopStart();
      if (timer.current !== null) clearTimeout(timer.current);
      timer.current = null;
      releaseView();
    };
  }, [restore]);

  return (
    <>
      <React.Fragment key={canvasKey}>{children}</React.Fragment>
      {trouble && (
        <div className="pointer-events-none fixed inset-0 z-20 flex items-center justify-center">
          <div role="alert" className="pointer-events-auto max-w-sm rounded-lg border border-white/15 bg-black/80 px-6 py-5 text-center text-white">
            <p className="text-base font-semibold">{MESSAGES[trouble][0]}</p>
            <p className="mt-1 text-sm text-white/80">{MESSAGES[trouble][1]}</p>
            <button type="button" onClick={restore} className="mt-3 rounded-md bg-white/15 px-3 py-1.5 text-sm font-medium hover:bg-white/25">
              {trouble === 'lost' ? 'Restore' : 'Try again'}
            </button>
          </div>
        </div>
      )}
    </>
  );
};
