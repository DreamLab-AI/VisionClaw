import { describe, it, expect, beforeEach, vi } from 'vitest';

const fetchWithAuth = vi.hoisted(() => vi.fn());
vi.mock('../solidPod/ldpClient', async (orig) => ({
  ...(await orig<typeof import('../solidPod/ldpClient')>()),
  fetchWithAuth,
}));

import solidPod from '../SolidPodService';

const structure = { preferences: '/pods/a/preferences/' } as Awaited<ReturnType<typeof solidPod.getPodStructure>>;

describe('listGraphViews', () => {
  beforeEach(() => {
    fetchWithAuth.mockReset();
    vi.spyOn(solidPod, 'getPodStructure').mockResolvedValue(structure);
  });

  it('names the saved views', async () => {
    fetchWithAuth.mockResolvedValue(new Response(JSON.stringify({ 'ldp:contains': [{ '@id': '/x/alpha.jsonld' }] })));
    expect(await solidPod.listGraphViews()).toEqual(['alpha']);
  });

  it('a folder that was never created holds no views', async () => {
    fetchWithAuth.mockResolvedValue(new Response('', { status: 404 }));
    expect(await solidPod.listGraphViews()).toEqual([]);
  });

  it.each([401, 500])('a %i is not an empty list', async (status) => {
    fetchWithAuth.mockResolvedValue(new Response('', { status }));
    expect(await solidPod.listGraphViews()).toBeNull();
  });

  it('neither is a missing Pod or a lost connection', async () => {
    fetchWithAuth.mockRejectedValue(new Error('offline'));
    expect(await solidPod.listGraphViews()).toBeNull();
    vi.mocked(solidPod.getPodStructure).mockResolvedValue(null);
    expect(await solidPod.listGraphViews()).toBeNull();
  });
});
