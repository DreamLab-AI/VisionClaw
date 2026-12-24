import { useEffect, useRef } from 'react';
import { useFrame } from '@react-three/fiber';
import { useSettingsStore } from '../../../store/settingsStore';
import { MAX_EFFECTS_REDUCTION, setEffectsReduction } from '../state/effectsReduction';

interface FpsMonitorState {
  samples: number[];
  lastDegradeTime: number;
  lastRestoreTime: number;
  degradeLevel: number; // see effectsReduction.ts
}

const SAMPLE_SIZE = 60; // ~1 second at 60fps
const DEGRADE_SUSTAIN_MS = 2000;
const RESTORE_SUSTAIN_MS = 3000;

/**
 * Watches the frame rate inside the render loop and draws fewer scene effects while it stays below
 * `qualityGates.minFpsThreshold`, if `qualityGates.autoAdjust` is on. Only what this page draws
 * changes: the settings are shared, and one slow machine must not change them for everyone.
 */
export function useFpsMonitor() {
  const stateRef = useRef<FpsMonitorState>({
    samples: [],
    lastDegradeTime: 0,
    lastRestoreTime: 0,
    degradeLevel: 0,
  });

  useFrame((_rootState, delta) => {
    // Read settings outside of React subscription to avoid re-renders
    const settings = useSettingsStore.getState().settings;
    const autoAdjust = settings?.qualityGates?.autoAdjust;

    if (!autoAdjust) {
      if (stateRef.current.degradeLevel > 0) {
        stateRef.current = {
          samples: [],
          lastDegradeTime: 0,
          lastRestoreTime: 0,
          degradeLevel: 0,
        };
        setEffectsReduction(0);
      }
      return;
    }

    const minFps = settings?.qualityGates?.minFpsThreshold ?? 30;
    const now = performance.now();
    const fps = delta > 0 ? 1 / delta : 60;
    const state = stateRef.current;

    // Rolling FPS average (ring-buffer style via shift)
    state.samples.push(fps);
    if (state.samples.length > SAMPLE_SIZE) {
      state.samples.shift();
    }

    // Wait until we have a meaningful window before making decisions
    if (state.samples.length < SAMPLE_SIZE / 2) return;

    const avgFps =
      state.samples.reduce((sum, v) => sum + v, 0) / state.samples.length;

    // --- Degrade path: sustained low FPS ---
    if (avgFps < minFps && state.degradeLevel < MAX_EFFECTS_REDUCTION) {
      if (state.lastDegradeTime === 0) {
        state.lastDegradeTime = now;
      } else if (now - state.lastDegradeTime > DEGRADE_SUSTAIN_MS) {
        state.degradeLevel++;
        state.lastDegradeTime = now;
        state.lastRestoreTime = 0;
        setEffectsReduction(state.degradeLevel);
      }
    } else if (avgFps >= minFps) {
      // FPS recovered above threshold -- reset degrade timer
      state.lastDegradeTime = 0;
    }

    // --- Restore path: sustained high FPS (with hysteresis band of +10) ---
    if (avgFps > minFps + 10 && state.degradeLevel > 0) {
      if (state.lastRestoreTime === 0) {
        state.lastRestoreTime = now;
      } else if (now - state.lastRestoreTime > RESTORE_SUSTAIN_MS) {
        state.degradeLevel--;
        state.lastRestoreTime = now;
        state.lastDegradeTime = 0;
        setEffectsReduction(state.degradeLevel);
      }
    } else if (avgFps <= minFps + 10) {
      // Not yet high enough -- reset restore timer
      state.lastRestoreTime = 0;
    }
  });

  // The next canvas starts at full quality and measures for itself.
  useEffect(() => () => setEffectsReduction(0), []);
}
