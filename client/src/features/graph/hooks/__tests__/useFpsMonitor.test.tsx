import { renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

let frame: (state: unknown, delta: number) => void = () => undefined;
vi.mock('@react-three/fiber', () => ({ useFrame: (f: typeof frame) => { frame = f; } }));

import { useSettingsStore } from '../../../../store/settingsStore';
import { reducedEffects, useEffectsReduction } from '../../state/effectsReduction';
import { useFpsMonitor } from '../useFpsMonitor';

const before = useSettingsStore.getState().settings;
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['performance'] });
  useSettingsStore.setState({
    settings: { ...before, qualityGates: { ...before?.qualityGates, autoAdjust: true, minFpsThreshold: 30 } } as typeof before,
  });
});
afterEach(() => {
  vi.useRealTimers();
  useSettingsStore.setState({ settings: before });
});

const run = (fps: number, seconds: number) => {
  for (let i = 0; i < fps * seconds; i++) {
    vi.advanceTimersByTime(1000 / fps);
    frame({}, 1 / fps);
  }
};

it('a slow machine draws fewer effects and leaves the shared settings alone', () => {
  const settings = useSettingsStore.getState().settings;
  const monitor = renderHook(() => useFpsMonitor());
  const level = renderHook(() => useEffectsReduction());
  run(10, 30);
  level.rerender();
  expect(level.result.current).toBe(3);
  run(60, 30);
  level.rerender();
  expect(level.result.current).toBe(0);
  run(10, 30);
  monitor.unmount();
  level.rerender();
  expect(level.result.current).toBe(0);
  expect(useSettingsStore.getState().settings).toBe(settings);
});

it('never draws more than was chosen', () => {
  const chosen = { enabled: true, particleCount: 96, wispsEnabled: false, atmosphereResolution: 128 };
  expect(reducedEffects(chosen, 0)).toBe(chosen);
  expect(reducedEffects(chosen, 1)).toEqual({ ...chosen, atmosphereResolution: 64 });
  expect(reducedEffects(chosen, 2)).toEqual({ ...chosen, particleCount: 64, atmosphereResolution: 64 });
  expect(reducedEffects({ ...chosen, enabled: false }, 1)?.enabled).toBe(false);
  expect(reducedEffects(undefined, 3)?.enabled).toBe(false);
});
