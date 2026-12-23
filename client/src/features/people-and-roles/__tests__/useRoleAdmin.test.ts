// Overlaps a person cannot easily produce by hand: two requests at once, and an account that
// changes while a request is out.

import { act, renderHook } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';

const api = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn(), delete: vi.fn(), getData: vi.fn() }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));

import { useRoleAdmin } from '../useRoleAdmin';
import type { Me } from '../rolesApi';

const OWNER = '11'.repeat(32);
const SECOND = '22'.repeat(32);
const THEM = '33'.repeat(32);
const me = (pubkey: string): Me => ({ pubkey, role: 'owner' });
const list = (...keys: string[]) => ({
  data: { users: keys.map((pubkey) => ({ pubkey, role: 'owner', assigned_by: null, updated_at: 1 })) },
});
const grant = { pubkey: THEM, current: undefined, next: 'viewer' as const };

/** A promise settled by hand. */
function held<T>() {
  let settle!: (value: T) => void;
  return { promise: new Promise<T>((resolve) => (settle = resolve)), settle: (value: T) => settle(value) };
}

const hook = () => renderHook(({ who }: { who: Me | null }) => useRoleAdmin(who, () => {}), { initialProps: { who: me(OWNER) as Me | null } });

beforeEach(() => {
  vi.resetAllMocks();
  api.get.mockResolvedValue(list(OWNER));
  api.put.mockResolvedValue({ data: {} });
});

it('sends one change when asked twice in the same moment', async () => {
  const { result } = hook();
  await act(async () => void (await Promise.all([result.current.send(grant), result.current.send(grant)])));
  expect(api.put).toHaveBeenCalledTimes(1);
});

it('sends nothing for somebody who signed out while the list was being read first', async () => {
  const { result, rerender } = hook();
  const reading = held<unknown>();
  api.get.mockReturnValueOnce(reading.promise);
  let sent!: Promise<boolean>;
  act(() => void (sent = result.current.send(grant)));
  rerender({ who: null });
  await act(async () => {
    reading.settle(list(OWNER));
    await sent;
  });
  expect(api.put).not.toHaveBeenCalled();
});

it("does not show one account's list to the next", async () => {
  const { result, rerender } = hook();
  const reading = held<unknown>();
  api.get.mockReturnValueOnce(reading.promise);
  act(() => void result.current.read());
  rerender({ who: me(SECOND) });
  await act(async () => reading.settle(list(OWNER)));
  expect(result.current.rows).toBeNull();
});

it('asks for no list of its own while a change is out', async () => {
  const { result } = hook();
  const writing = held<unknown>();
  api.put.mockReturnValueOnce(writing.promise);
  let sent!: Promise<boolean>;
  await act(async () => void (sent = result.current.send(grant)));
  const asked = api.get.mock.calls.length;
  await act(async () => result.current.read());
  expect(api.get.mock.calls.length).toBe(asked);
  await act(async () => {
    writing.settle({ data: {} });
    await sent;
  });
  expect(result.current.busy).toBe(false);
});

it('says that the list is old when a change was made but the list could not be read after', async () => {
  const { result } = hook();
  api.get.mockResolvedValueOnce(list(OWNER)).mockRejectedValueOnce({ status: 0 });
  await act(async () => void (await result.current.send(grant)));
  expect(result.current.notice).toContain('now has the Viewer role');
  expect(result.current.notice).toContain('may be out of date');
  expect(result.current.outOfDate).toBe(true);
});
