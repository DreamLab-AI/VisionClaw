import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const one = vi.hoisted(() => vi.fn());
const many = vi.hoisted(() => vi.fn());
vi.mock('../../api/settingsApi', () => ({
  settingsApi: { updateSettingByPath: one, updateSettingsByPaths: many },
}));

import { SettingsRetryManager } from '../settingsRetryManager';

const MINUTE = 60_000;
let manager: SettingsRetryManager;
beforeEach(() => {
  vi.useFakeTimers();
  one.mockReset();
  many.mockReset();
  manager = new SettingsRetryManager();
});
afterEach(() => vi.useRealTimers());

it('outlasts a server that is away for five minutes', async () => {
  const back = Date.now() + 5 * MINUTE;
  one.mockImplementation(async () => {
    if (Date.now() < back) throw new Error('HTTP 503');
  });
  manager.addFailedUpdate('a', 1);
  await vi.advanceTimersByTimeAsync(6 * MINUTE);
  expect(one).toHaveBeenLastCalledWith('a', 1);
  expect(manager.getRetryStatus().queueSize).toBe(0);
  expect(one.mock.calls.length).toBeLessThan(16); // it backs off
});

it.each([
  ['one write', ['a'], one],
  ['a batch', ['a', 'b'], many],
])('gives up in the end on %s that keeps failing', async (_name, paths, call) => {
  call.mockRejectedValue(new Error('HTTP 500'));
  for (const path of paths) manager.addFailedUpdate(path, 1);
  await vi.advanceTimersByTimeAsync(60 * MINUTE);
  expect(call).toHaveBeenCalledTimes(19); // with the first attempt, twenty in all
  expect(manager.getRetryStatus().queueSize).toBe(0);
});

it('does not repeat a write the server refuses', async () => {
  one.mockRejectedValue(Object.assign(new Error('Forbidden'), { status: 403 }));
  manager.addFailedUpdate('a', 1);
  await vi.advanceTimersByTimeAsync(10 * MINUTE);
  expect(one).toHaveBeenCalledTimes(1);
});

it('a new value starts with all its attempts', () => {
  manager.addFailedUpdate('a', 1);
  manager.addFailedUpdate('a', 1);
  manager.addFailedUpdate('a', 2);
  expect(manager.getRetryStatus().items).toEqual([expect.objectContaining({ path: 'a', attempts: 1 })]);
});
