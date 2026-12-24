// Import and reset with the real save managers: neither may leave an older value to be sent later.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const one = vi.hoisted(() => vi.fn(async () => undefined));
const many = vi.hoisted(() => vi.fn());
const reset = vi.hoisted(() => vi.fn());
vi.mock('../../api/settingsApi', () => ({
  settingsApi: {
    updateSettingByPath: one,
    updateSettingsByPaths: many,
    resetSettings: reset,
    importSettings: (json: string) => JSON.parse(json),
    getSettingsByPaths: async () => ({}),
  },
}));

import { autoSaveManager } from '../autoSaveManager';
import { settingsRetryManager } from '../settingsRetryManager';
import { useSettingsStore } from '../settingsStore';
import { useSettingsSyncStatus } from '../settingsSyncStatus';

const GLOW = 'visualisation.glow.intensity';
const file = JSON.stringify({ visualisation: { glow: { intensity: 9 } } });

beforeEach(async () => {
  vi.useFakeTimers();
  reset.mockReset().mockResolvedValue(undefined);
  many.mockReset().mockRejectedValueOnce(new Error('HTTP 503')).mockResolvedValue(undefined);
  useSettingsSyncStatus.getState().clear();
  autoSaveManager.setInitialized(true);
  autoSaveManager.queueChange(GLOW, 1);
  await vi.advanceTimersByTimeAsync(600);
  expect(settingsRetryManager.getRetryStatus().queueSize).toBe(1);
  many.mockClear();
  one.mockClear();
});
afterEach(() => {
  autoSaveManager.discardAll();
  settingsRetryManager.stopRetryProcessor();
  vi.useRealTimers();
});

it('an import ends when it is saved, and the older value is not sent after it', async () => {
  await useSettingsStore.getState().importSettings(file);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(many.mock.calls).toEqual([[[{ path: GLOW, value: 9 }]]]);
  expect(one).not.toHaveBeenCalled();
  expect(useSettingsSyncStatus.getState().unsaved[GLOW]).toBeUndefined();
});

it('an import the server did not save says so', async () => {
  many.mockRejectedValueOnce(new Error('HTTP 503'));
  await expect(useSettingsStore.getState().importSettings(file)).rejects.toThrow('did not save');
  expect(useSettingsSyncStatus.getState().unsaved[GLOW]).toBe('failed');
});

it('a reset drops what was waiting and its unsaved marks', async () => {
  await useSettingsStore.getState().resetSettings().catch(() => undefined);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(many).not.toHaveBeenCalled();
  expect(one).not.toHaveBeenCalled();
  expect(useSettingsSyncStatus.getState().unsaved).toEqual({});
});

it('a reset that fails keeps what was waiting', async () => {
  reset.mockRejectedValueOnce(new Error('HTTP 503'));
  await expect(useSettingsStore.getState().resetSettings()).rejects.toThrow('503');
  expect(settingsRetryManager.getRetryStatus().queueSize).toBe(1);
  expect(useSettingsSyncStatus.getState().unsaved[GLOW]).toBe('failed');
});
