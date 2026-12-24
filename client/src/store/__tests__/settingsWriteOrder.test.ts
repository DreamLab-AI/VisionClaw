import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { inOrder, limited } from '../settingsWriteOrder';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

it('a failed write, or one that throws at once, does not stop the next', async () => {
  const failed = expect(inOrder(() => Promise.reject(new Error('503')))).rejects.toThrow('503');
  const threw = expect(inOrder(() => { throw new Error('at once'); })).rejects.toThrow('at once');
  const next = inOrder(async () => 'sent');
  await Promise.all([failed, threw]);
  expect(await next).toBe('sent');
});

it('a request that never ends fails after two minutes, and the next write goes out', async () => {
  const hung = expect(inOrder(() => limited(new Promise(() => undefined)))).rejects.toThrow('in time');
  const next = vi.fn(async () => undefined);
  void inOrder(next);
  await vi.advanceTimersByTimeAsync(119_000);
  expect(next).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(2_000);
  await hung;
  expect(next).toHaveBeenCalledTimes(1);
});
