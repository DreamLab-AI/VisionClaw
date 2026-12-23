// The routes as they leave the browser through the real shared client: the
// right path, one attempt for a write, and signed by the account's own signer
// (ADR-2205 refuses a session key for role writes).

import { describe, it, expect, vi, afterEach } from 'vitest';
import { assignRole, describeFailure, fetchAssignments, removeRole } from '../rolesApi';
import { requiresRealSigner } from '../../../services/nostrAuthService';

const KEY = 'ab'.repeat(32);

function stubFetch(status: number, body: unknown) {
  const fetchMock = vi.fn(async () =>
    new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } }),
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

afterEach(() => vi.unstubAllGlobals());

describe('role routes', () => {
  it('writes to the existing routes, which need the real signer', async () => {
    const fetchMock = stubFetch(200, { users: [], reverted_to: 'viewer' });
    await assignRole(KEY, 'editor');
    await removeRole(KEY);
    await fetchAssignments();
    const calls = fetchMock.mock.calls as unknown as [string, RequestInit][];
    expect(calls.map(([url, init]) => `${init.method} ${new URL(url, 'http://x').pathname}`)).toEqual([
      `PUT /api/admin/rbac/users/${KEY}/role`,
      `DELETE /api/admin/rbac/users/${KEY}/role`,
      'GET /api/admin/rbac/users',
    ]);
    expect(calls[0][1].body).toBe('{"role":"editor"}');
    expect(requiresRealSigner(calls[0][0], 'PUT')).toBe(true);
    expect(requiresRealSigner(calls[1][0], 'DELETE')).toBe(true);
  });

  it('does not repeat a write the server failed', async () => {
    const fetchMock = stubFetch(503, { error: 'RBAC role store not initialised' });
    const failure = await assignRole(KEY, 'viewer').catch(describeFailure);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(failure).toEqual({
      kind: 'failed',
      message: 'The server could not do that: RBAC role store not initialised.',
    });
  });

  it('turns a lost connection into words', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new TypeError('failed to fetch'))));
    const failure = await removeRole(KEY).catch(describeFailure);
    expect(failure).toEqual({ kind: 'unreachable', message: 'The server could not be reached.' });
  });

  it.each([
    [409, 'refused: this would remove the last Owner', 'Make somebody else an owner first'],
    [409, 'caller authority changed during the request', 'authority changed'],
    [400, 'invalid pubkey: xyz', 'invalid pubkey'],
    [403, 'this operation requires the account\'s own signer', 'own signer'],
  ])('keeps the server\'s reason for a %i', async (status, error, expected) => {
    stubFetch(status, { error });
    const failure = await assignRole(KEY, 'viewer').catch(describeFailure);
    expect(failure).toMatchObject({ message: expect.stringContaining(expected) });
  });
});
