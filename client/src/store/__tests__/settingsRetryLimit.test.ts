import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const one = vi.hoisted(() => vi.fn());
const many = vi.hoisted(() => vi.fn());
vi.mock('../../api/settingsApi', () => ({
  settingsApi: { updateSettingByPath: one, updateSettingsByPaths: many },
}));

import { SettingsRetryManager } from '../settingsRetryManager';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

it.each([
  ['one write', ['a'], one],
  ['a batch', ['a', 'b'], many],
])('gives up on %s that keeps failing', async (_name, paths, call) => {
  call.mockReset().mockRejectedValue(new Error('HTTP 500'));
  const manager = new SettingsRetryManager();
  for (const path of paths) manager.addFailedUpdate(path, 1);
  await vi.advanceTimersByTimeAsync(10 * 60_000);
  expect(call).toHaveBeenCalledTimes(2); // with the first attempt, three in all
  expect(manager.getRetryStatus().queueSize).toBe(0);
});
