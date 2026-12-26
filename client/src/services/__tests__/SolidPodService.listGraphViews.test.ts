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

  it('one odd name does not hide the others', async () => {
    fetchWithAuth.mockResolvedValue(new Response(JSON.stringify({ 'ldp:contains': [{ '@id': '/x/100%.jsonld' }, { '@id': '/x/AI%20Research.jsonld' }] })));
    expect(await solidPod.listGraphViews()).toEqual(['100%', 'AI Research']);
  });

  it('names a view once that is kept under its old and its new file name', async () => {
    fetchWithAuth.mockResolvedValue(new Response(JSON.stringify({ 'ldp:contains': [{ '@id': '/x/100%.jsonld' }, { '@id': '/x/100%25.jsonld' }, { '@id': '/x/what?.jsonld' }, { '@id': '/x/a#b.jsonld' }] })));
    expect(await solidPod.listGraphViews()).toEqual(['100%', 'what?', 'a#b']);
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
