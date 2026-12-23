import React, { useCallback, useEffect, useRef, useState } from 'react';
import { onDeviceLoss } from '../../../rendering/deviceLoss';
import { holdView, releaseView } from '../state/heldView';

/** Time for a reset driver to come back before the canvas is rebuilt. */
export const AUTO_RESTORE_DELAY_MS = 1000;
/** A loss this soon after a rebuild is the same trouble: leave the next try to the user. */
export const REPEAT_LOSS_MS = 60_000;

/**
 * Rebuilds its children, which hold the canvas, after the graphics device is lost: once by
 * itself, and again only when the user asks, so a device that keeps failing cannot loop.
 */
export const DeviceLossGuard: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [canvasKey, setCanvasKey] = useState(0);
  const [lost, setLost] = useState(false);
  const lastRestore = useRef(-Infinity);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const restore = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    lastRestore.current = Date.now();
    holdView();
    setLost(false);
    setCanvasKey((key) => key + 1);
  }, []);

  useEffect(() => {
    const stop = onDeviceLoss(() => {
      setLost(true);
      if (timer.current === null && Date.now() - lastRestore.current > REPEAT_LOSS_MS) {
        timer.current = setTimeout(restore, AUTO_RESTORE_DELAY_MS);
      }
    });
    return () => {
      stop();
      if (timer.current !== null) clearTimeout(timer.current);
      timer.current = null;
      releaseView();
    };
  }, [restore]);

  return (
    <>
      <React.Fragment key={canvasKey}>{children}</React.Fragment>
      {lost && (
        <div className="pointer-events-none fixed inset-0 z-20 flex items-center justify-center">
          <div role="alert" className="pointer-events-auto max-w-sm rounded-lg border border-white/15 bg-black/80 px-6 py-5 text-center text-white">
            <p className="text-base font-semibold">The graphics device was reset</p>
            <p className="mt-1 text-sm text-white/80">The picture has stopped. Restore draws it again from where you were.</p>
            <button type="button" onClick={restore} className="mt-3 rounded-md bg-white/15 px-3 py-1.5 text-sm font-medium hover:bg-white/25">
              Restore
            </button>
          </div>
        </div>
      )}
    </>
  );
};
