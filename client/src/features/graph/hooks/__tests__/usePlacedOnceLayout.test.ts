import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const setMode = vi.hoisted(() => vi.fn());
vi.mock('../../../../api/layoutApi', async (original) => ({
  ...(await original<typeof import('../../../../api/layoutApi')>()),
  layoutApi: { setMode },
}));

import { useSettingsStore } from '../../../../store/settingsStore';
import { usePlacedOnceLayout } from '../usePlacedOnceLayout';

const before = useSettingsStore.getState().settings;
const choose = (layoutMode: string) =>
  act(async () => {
    useSettingsStore.setState({
      settings: { visualisation: { graphs: { knowledge: { physics: { layoutMode } } } } } as unknown as typeof before,
    });
  });
beforeEach(() => setMode.mockReset());
afterEach(() => useSettingsStore.setState({ settings: before }));

it('asks the server only for a layout it places once, and passes the positions on', async () => {
  const positions = [{ id: 1, x: 1, y: 2, z: 3 }];
  setMode.mockResolvedValue({ data: { success: true, positions, transitionMs: 500 } });
  const start = vi.fn();
  await choose('forceDirected');
  renderHook(() => usePlacedOnceLayout(start));
  await choose('radial');
  expect(setMode).not.toHaveBeenCalled();
  await choose('spectral');
  expect(setMode).toHaveBeenCalledTimes(1);
  expect(start).toHaveBeenCalledWith(positions, 500);
});

it('drops positions that arrive after the mode has changed', async () => {
  let answer: (value: unknown) => void = () => undefined;
  setMode.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
  const start = vi.fn();
  await choose('spectral');
  renderHook(() => usePlacedOnceLayout(start));
  await choose('radial');
  await act(async () => answer({ data: { success: true, positions: [{ id: 1, x: 0, y: 0, z: 0 }] } }));
  expect(start).not.toHaveBeenCalled();
});
