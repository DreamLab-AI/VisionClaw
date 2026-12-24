import { useEffect, useRef } from 'react';
import { isPlacedOnce, layoutApi, type LayoutPosition } from '../../../api/layoutApi';
import { useSettingsStore } from '../../../store/settingsStore';
import { createLogger } from '../../../utils/loggerConfig';

const logger = createLogger('usePlacedOnceLayout');
const TRANSITION_MS = 800;

/**
 * Fetches the positions of a layout the server computes once (spectral, temporal) and hands them
 * to `start`. The stored mode is `physics.layoutMode` (ADR-2140); whoever changes it also tells the
 * server (settingWrites.ts), so for every other mode a request from here would be a write that does
 * nothing, and is refused for a Viewer.
 */
export function usePlacedOnceLayout(start: (positions: LayoutPosition[], durationMs: number) => void): void {
  const mode = useSettingsStore(
    (s) => s.settings?.visualisation?.graphs?.knowledge?.physics?.layoutMode as string | undefined,
  );
  const latest = useRef(start);
  latest.current = start;

  useEffect(() => {
    if (!mode || !isPlacedOnce(mode)) return;
    let current = true;
    layoutApi.setMode(mode, TRANSITION_MS).then(
      ({ data }) => {
        if (current && data.success && data.positions?.length) {
          latest.current(data.positions, data.transitionMs ?? TRANSITION_MS);
        }
      },
      (err) => logger.warn('Layout positions not fetched:', err),
    );
    return () => { current = false; };
  }, [mode]);
}
