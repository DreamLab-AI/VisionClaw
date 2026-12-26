import { describe, it, expect, beforeEach, vi } from 'vitest';

const fetchWithAuth = vi.hoisted(() => vi.fn());
vi.mock('../solidPod/ldpClient', async (orig) => ({
  ...(await orig<typeof import('../solidPod/ldpClient')>()),
  fetchWithAuth,
}));

import solidPod from '../SolidPodService';

const pod = { success: true, created: false, structure: { preferences: '/pods/a/preferences/' } } as Awaited<ReturnType<typeof solidPod.initPod>>;

describe('listGraphViews', () => {
  beforeEach(() => {
    fetchWithAuth.mockReset();
    vi.spyOn(solidPod, 'initPod').mockResolvedValue(pod);
  });

  it('names the saved views', async () => {
    fetchWithAuth.mockResolvedValue(new Response(JSON.stringify({ 'ldp:contains': [{ '@id': '/x/alpha.jsonld' }] })));
    expect(await solidPod.listGraphViews()).toEqual(['alpha']);
  });

  it('names each as its file is named, whatever signs are in it', async () => {
    const names = ['100%', '50%', '50%25', 'a b', 'a%20b', 'what?', 'a#b'];
    fetchWithAuth.mockResolvedValue(new Response(JSON.stringify({ 'ldp:contains': names.map((n) => ({ '@id': `/x/${n}.jsonld` })) })));
    expect(await solidPod.listGraphViews()).toEqual(names);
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
    vi.mocked(solidPod.initPod).mockResolvedValue({ success: false, created: false });
    expect(await solidPod.listGraphViews()).toBeNull();
  });
});
