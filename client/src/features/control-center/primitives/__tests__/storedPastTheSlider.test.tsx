/** Numbers as one server holds them (32-bit floats, some past the sliders of their day): the panel shows
 *  them as stored, and neither opening it nor moving the slider beside them changes one. */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

const put = vi.hoisted(() => vi.fn().mockResolvedValue({ data: {}, status: 200 }));
const served = vi.hoisted(() => ({ body: {} as Record<string, unknown> }));
vi.mock('@/services/api/UnifiedApiClient', async (original) => ({
  ...(await original<typeof import('@/services/api/UnifiedApiClient')>()),
  unifiedApiClient: { get: vi.fn(async () => ({ data: served.body, status: 200 })), put },
}));

import { autoSaveManager } from '@/store/autoSaveManager';
import { useSettingsStore } from '@/store/settingsStore';
import { ALL_FIELDS } from '../../registry/settingsRegistry';
import { PHYSICS_PREFIX as P } from '../../registry/physicsSettings';
import { applySettingWrites } from '../../state/settingWrites';
import { SettingRow } from '../SettingRow';

const STORED: Record<string, number> = {
  restLength: 221.57, maxForce: 841, maxVelocity: 419, repelK: 135.26, boundsSize: 1600, dagLevelDistance: 80,
};
const wire = Object.fromEntries(Object.entries(STORED).map(([k, v]) => [k, Math.fround(v)]));
const physics = () => useSettingsStore.getState().settings.visualisation.graphs.knowledge.physics as unknown as Record<string, unknown>;

beforeEach(async () => {
  vi.useFakeTimers();
  served.body = { ...wire, springK: 12 };
  useSettingsStore.setState({ initialized: true });
  autoSaveManager.setInitialized(true);
  applySettingWrites(Object.entries(served.body).map(([k, value]) => ({ path: P + k, value })));
  // The write that filled the store goes out; the test counts from here.
  await vi.advanceTimersByTimeAsync(2000);
  put.mockClear();
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe('stored numbers past the old sliders', () => {
  it('are shown as stored, and stay when the panel opens and a neighbour moves', async () => {
    const keys = [...Object.keys(STORED), 'springK'];
    render(<>{keys.map((k) => <SettingRow key={k} field={ALL_FIELDS.find((f) => f.path === P + k)!} groupId="layout" />)}</>);
    for (const [k, v] of Object.entries(STORED)) {
      const readout = screen.getByTestId(`setting-${P}${k}-readout`) as HTMLInputElement;
      expect(readout.value, k).toBe(String(v));
      const slider = screen.getByTestId(`setting-${P}${k}`) as HTMLInputElement;
      expect(Number(slider.max), `${k}: the thumb is not at a false place`).toBeGreaterThanOrEqual(v);
      fireEvent.focus(readout);
      fireEvent.blur(readout);
    }
    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(put).not.toHaveBeenCalled();
    expect(physics()).toMatchObject(wire);

    fireEvent.change(screen.getByTestId(`setting-${P}springK`), { target: { value: '13' } });
    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(put).toHaveBeenCalledTimes(1);
    const body = put.mock.calls[0][1] as Record<string, unknown>;
    expect(body.springK).toBe(13);
    for (const [k, v] of Object.entries(wire)) if (k in body) expect(body[k], k).toBe(v);
    expect(physics()).toMatchObject(wire);
  });
});
