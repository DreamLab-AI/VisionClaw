import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const one = vi.hoisted(() => vi.fn());
const many = vi.hoisted(() => vi.fn());
vi.mock('../../api/settingsApi', () => ({
  settingsApi: { updateSettingByPath: one, updateSettingsByPaths: many },
}));

import { AutoSaveManager } from '../autoSaveManager';
import { SettingsRetryManager, settingsRetryManager } from '../settingsRetryManager';
import { useSettingsSyncStatus } from '../settingsSyncStatus';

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
  const stored = vi.fn();
  one.mockImplementation(async (path: string, value: unknown) => {
    if (Date.now() < back) throw new Error('HTTP 503');
    stored(path, value);
  });
  manager.addFailedUpdate('a', 1);
  await vi.advanceTimersByTimeAsync(6 * MINUTE);
  expect(stored.mock.calls).toEqual([['a', 1]]);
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

it('sends the settings of a refused batch one by one, so the valid ones are saved', async () => {
  const refused = Object.assign(new Error('Bad Request'), { status: 400 });
  many.mockRejectedValue(refused);
  one.mockImplementation(async (path: string) => {
    if (path === 'bad') throw refused;
  });
  manager.addFailedUpdate('bad', 1);
  manager.addFailedUpdate('good', 2);
  await vi.advanceTimersByTimeAsync(10 * MINUTE);
  expect(many).toHaveBeenCalledTimes(1);
  expect(one.mock.calls).toEqual([['bad', 1], ['good', 2]]);
  expect(manager.getRetryStatus().queueSize).toBe(0);
});

it('never sends an old value after a newer one was saved', async () => {
  const stored: Record<string, unknown> = {};
  const back = Date.now() + 100_000;
  const write = (path: string, value: unknown) => {
    if (Date.now() < back) throw new Error('HTTP 503');
    stored[path] = value;
  };
  one.mockImplementation(async (path: string, value: unknown) => write(path, value));
  many.mockImplementation(async (all: { path: string; value: unknown }[]) => all.forEach((u) => write(u.path, u.value)));
  const saver = new AutoSaveManager();
  saver.setInitialized(true);
  saver.queueChange('a', 'old');
  await vi.advanceTimersByTimeAsync(101_000);
  saver.queueChange('a', 'new');
  await vi.advanceTimersByTimeAsync(10 * MINUTE);
  expect(stored).toEqual({ a: 'new' });
  settingsRetryManager.stopRetryProcessor();
});

it('a newer save waits for a slow retry, so the newer value is the last to arrive', async () => {
  const arrived: unknown[] = [];
  one.mockImplementation(async (_path: string, value: unknown) => {
    await new Promise((resolve) => setTimeout(resolve, 3_000));
    arrived.push(value);
  });
  many.mockImplementation(async (all: { value: unknown }[]) => { arrived.push(all[0].value); });
  const saver = new AutoSaveManager();
  saver.setInitialized(true);
  settingsRetryManager.addFailedUpdate('a', 'old');
  await vi.advanceTimersByTimeAsync(5_100);
  saver.queueChange('a', 'new');
  await vi.advanceTimersByTimeAsync(MINUTE);
  expect(arrived).toEqual(['old', 'new']);
  settingsRetryManager.stopRetryProcessor();
});

it('goes on retrying after a retry that never ends', async () => {
  one.mockReturnValueOnce(new Promise(() => undefined)).mockResolvedValue(undefined);
  manager.addFailedUpdate('a', 1);
  await vi.advanceTimersByTimeAsync(5 * MINUTE);
  expect(one).toHaveBeenCalledTimes(2);
  expect(manager.getRetryStatus().queueSize).toBe(0);
});

it('forgets a queued setting inside one that is written whole', () => {
  manager.addFailedUpdate('a.b', 1);
  manager.addFailedUpdate('ab', 1);
  manager.forget(['a']);
  expect(manager.getRetryStatus().items.map((i) => i.path)).toEqual(['ab']);
});

it('a retry in flight does not mark a newer value as saved', async () => {
  let answer: () => void = () => undefined;
  one.mockReturnValueOnce(new Promise<void>((resolve) => { answer = resolve; }));
  useSettingsSyncStatus.getState().markUnsaved(['a'], 'failed');
  manager.addFailedUpdate('a', 1);
  await vi.advanceTimersByTimeAsync(5_000);
  manager.addFailedUpdate('a', 2);
  answer();
  await vi.advanceTimersByTimeAsync(0);
  expect(useSettingsSyncStatus.getState().unsaved.a).toBe('failed');
  expect(manager.getRetryStatus().queueSize).toBe(1);
});

it('a new value starts with all its attempts', () => {
  manager.addFailedUpdate('a', 1);
  manager.addFailedUpdate('a', 1);
  manager.addFailedUpdate('a', 2);
  expect(manager.getRetryStatus().items).toEqual([expect.objectContaining({ path: 'a', attempts: 1 })]);
});
