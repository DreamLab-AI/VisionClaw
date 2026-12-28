/** The words a failed set-up is reported in: the server's, else one of our own. */
import { beforeEach, expect, it, vi } from 'vitest';

const fetching = vi.hoisted(() => ({ fetchWithAuth: vi.fn() }));
vi.mock('../../../../services/solidPod/ldpClient', async (original) => ({
  ...await original<typeof import('../../../../services/solidPod/ldpClient')>(),
  fetchWithAuth: fetching.fetchWithAuth,
}));
vi.mock('../../../../services/nostrAuthService', () => ({ nostrAuth: { isAuthenticated: () => true, getCurrentUser: () => null } }));

import solidPodService from '../../../../services/SolidPodService';

beforeEach(() => { fetching.fetchWithAuth.mockReset(); });

it.each([
  ['the server\'s own words', () => new Response(JSON.stringify({ error: 'Pod storage is full' }), { status: 507 }), 'Pod storage is full'],
  ['a JSON body without any', () => new Response('{}', { status: 500 }), 'Pod initialization failed'],
  ['a body that is not JSON', () => new Response('<html>', { status: 502 }), 'Initialization failed'],
])('reports %s', async (_what, answer, words) => {
  fetching.fetchWithAuth.mockResolvedValue(answer());
  expect(await solidPodService.initPod()).toEqual({ success: false, created: false, error: words });
});

it('reports why no answer came', async () => {
  fetching.fetchWithAuth.mockRejectedValue(new Error('network down'));
  expect((await solidPodService.initPod()).error).toBe('network down');
});
