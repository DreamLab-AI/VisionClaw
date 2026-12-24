import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { inOrder } from '../settingsWriteOrder';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

it('a failed write, or one that throws at once, does not stop the next', async () => {
  const failed = expect(inOrder(() => Promise.reject(new Error('503')))).rejects.toThrow('503');
  const threw = expect(inOrder(() => { throw new Error('at once'); })).rejects.toThrow('at once');
  const next = inOrder(async () => 'sent');
  await Promise.all([failed, threw]);
  expect(await next).toBe('sent');
});

it('a write that never ends holds up the next for two minutes', async () => {
  void inOrder(() => new Promise(() => undefined));
  const next = vi.fn(async () => undefined);
  void inOrder(next);
  await vi.advanceTimersByTimeAsync(119_000);
  expect(next).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(2_000);
  expect(next).toHaveBeenCalledTimes(1);
});
