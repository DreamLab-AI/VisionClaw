/**
 * SolidPodService Unit Tests
 *
 * Tests for the Solid Pod service including:
 * - Pod management operations
 * - LDP CRUD operations
 * - WebSocket subscription handling
 * - Authentication header management
 * - Whose pod a saved view goes to
 */

import { describe, it, expect, beforeEach, afterEach, vi, Mock } from 'vitest';

// Mock nostrAuth before importing SolidPodService
vi.mock('../nostrAuthService', () => ({
  nostrAuth: {
    isDevMode: vi.fn(() => false),
    signRequest: vi.fn(async (_url: string, method: string) => `signed-${method}`),
    getCurrentUser: vi.fn(() => ({
      pubkey: 'test-pubkey',
      npub: 'npub1test',
      isPowerUser: true
    })),
    isAuthenticated: vi.fn(() => true)
  }
}));

// Mock fetch globally
const mockFetch = vi.fn();
global.fetch = mockFetch;

// Mock WebSocket
class MockWebSocket {
  static OPEN = 1;
  static CLOSED = 3;

  readyState = MockWebSocket.OPEN;
  onopen: ((ev: Event) => void) | null = null;
  onmessage: ((ev: MessageEvent) => void) | null = null;
  onerror: ((ev: Event) => void) | null = null;
  onclose: ((ev: CloseEvent) => void) | null = null;

  send = vi.fn();
  close = vi.fn(() => {
    this.readyState = MockWebSocket.CLOSED;
  });
}

global.WebSocket = MockWebSocket as any;

describe('SolidPodService', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockFetch.mockReset();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  describe('Pod Management', () => {
    it('should check if pod exists', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          exists: true,
          podUrl: 'http://localhost:3030/pods/test/',
          webId: 'http://localhost:3030/pods/test/profile/card#me'
        })
      });

      // Import dynamically to ensure mocks are in place
      const { default: solidPodService } = await import('../SolidPodService');

      const result = await solidPodService.checkPodExists();

      expect(result.exists).toBe(true);
      expect(result.podUrl).toBeDefined();
      expect(mockFetch).toHaveBeenCalledWith(
        expect.stringContaining('/pods/check'),
        expect.objectContaining({
          headers: expect.any(Headers)
        })
      );
    });

    it('should return exists: false when pod does not exist', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          exists: false,
          suggestedUrl: 'http://localhost:3030/pods/npub1test/'
        })
      });

      const { default: solidPodService } = await import('../SolidPodService');
      const result = await solidPodService.checkPodExists();

      expect(result.exists).toBe(false);
      expect(result.suggestedUrl).toBeDefined();
    });
  });

  describe('LDP Operations', () => {
    it('should fetch JSON-LD resource', async () => {
      const mockJsonLd = {
        '@context': 'https://www.w3.org/ns/ldp',
        '@type': 'Container',
        'contains': []
      };

      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => mockJsonLd
      });

      const { default: solidPodService } = await import('../SolidPodService');
      const result = await solidPodService.fetchJsonLd('/pods/test/public/');

      expect(result['@type']).toBe('Container');
      expect(mockFetch).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          headers: expect.any(Headers)
        })
      );
    });
    it('should PUT resource', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true
      });

      const { default: solidPodService } = await import('../SolidPodService');
      const testData = {
        '@context': 'https://schema.org',
        '@type': 'Thing',
        'name': 'Test'
      };

      const result = await solidPodService.putResource('/pods/test/public/test.jsonld', testData);

      expect(result).toBe(true);
      expect(mockFetch).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          method: 'PUT',
          body: JSON.stringify(testData)
        })
      );
    });

    it('should POST to container', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        headers: {
          get: (name: string) => name === 'Location' ? 'http://localhost:3030/pods/test/public/new-resource' : null
        }
      });

      const { default: solidPodService } = await import('../SolidPodService');
      const testData = {
        '@context': 'https://schema.org',
        '@type': 'Thing'
      };

      const location = await solidPodService.postResource('/pods/test/public/', testData, 'new-resource');

      expect(location).toBe('http://localhost:3030/pods/test/public/new-resource');
    });

    it('should DELETE resource', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true
      });

      const { default: solidPodService } = await import('../SolidPodService');
      const result = await solidPodService.deleteResource('/pods/test/public/old.jsonld');

      expect(result).toBe(true);
      expect(mockFetch).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          method: 'DELETE'
        })
      );
    });
  });
  describe('Graph views', () => {
    const pod = { ok: true, json: async () => ({ pod_url: '/pods/p/', structure: { preferences: '/pods/p/settings/' } }) };

    it('saves a view in the pod of the person who asked', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      mockFetch.mockResolvedValueOnce(pod).mockResolvedValueOnce({ ok: true });
      expect(await solidPodService.saveGraphView('mine', { physics: { damping: 1 } })).toBe(true);
      expect(mockFetch.mock.calls[1][0]).toBe('/solid/pods/p/settings/graph-views/mine.jsonld');
      expect(JSON.parse(mockFetch.mock.calls[1][1].body)).toMatchObject({ name: 'mine', physics: { damping: 1 } });
    });

    // The server names a pod by its whole address: `pod_structure` in src/handlers/solid_proxy_handler.rs.
    it.each([
      ['http://localhost:3001', '/solid/npub1p/preferences/graph-views/'],
      ['https://vc.example.org', 'https://vc.example.org/solid/npub1p/preferences/graph-views/'],
    ])('finds the views of a pod the server at %s names', async (origin, folder) => {
      const { default: solidPodService } = await import('../SolidPodService');
      const named = { ok: true, json: async () => ({ structure: { preferences: `${origin}/solid/npub1p/preferences/` } }) };
      const asked = async (work: () => Promise<unknown>, answer: object) => {
        mockFetch.mockReset().mockResolvedValueOnce(named).mockResolvedValueOnce({ ok: true, status: 200, json: async () => answer });
        await work();
        return mockFetch.mock.calls[1][0];
      };
      expect(await asked(() => solidPodService.saveGraphView('mine', {}), {})).toBe(`${folder}mine.jsonld`);
      expect(await asked(() => solidPodService.loadGraphView('mine'), {})).toBe(`${folder}mine.jsonld`);
      expect(await asked(() => solidPodService.listGraphViews(), {})).toBe(folder);
    });

    it.each(['http://192.0.2.7', 'http://192.0.2.7:3001', 'https://192.0.2.7'])('asks the server the page came from, though it calls itself %s', async (named) => {
      const { resolvePath } = await import('../solidPod/ldpClient');
      vi.stubGlobal('location', { ...window.location, hostname: '192.0.2.7', origin: 'http://192.0.2.7:3001' });
      try {
        expect(resolvePath(`${named}/solid/npub1p/preferences/`)).toBe('/solid/npub1p/preferences/');
        expect(resolvePath(`${named}/solid/npub1p/solid/x`)).toBe('/solid/npub1p/solid/x');
        expect(resolvePath(`${named}/other/x`)).toBe(`${named}/other/x`);
        expect(resolvePath('http://192.0.2.8/solid/npub1q/')).toBe('http://192.0.2.8/solid/npub1q/');
      } finally {
        vi.unstubAllGlobals();
        vi.stubGlobal('fetch', mockFetch);
      }
    });

    it('reaches the pod server of a container by our own address', async () => {
      const { resolvePath } = await import('../solidPod/ldpClient');
      expect(resolvePath('http://visionclaw-jss:3030/solid/npub1p/solid/x')).toBe('/solid/npub1p/solid/x');
      expect(resolvePath('http://visionclaw-jss:3030/npub1p/solid/x')).toBe('/solid/npub1p/solid/x');
    });

    describe('a view name with a sign that means something in an address', () => {
      const answer = (status: number, body: unknown = {}) => ({ ok: status < 400, status, json: async () => body });
      const files = () => mockFetch.mock.calls.map(([url]) => String(url).split('/graph-views/')[1]).filter(Boolean);
      /** The pod is there; its files answer as told, in turn, the last answer for good. */
      const views = async (...answers: ReturnType<typeof answer>[]) => {
        const { default: service } = await import('../SolidPodService');
        mockFetch.mockReset().mockImplementation(async (url: string) =>
          String(url).includes('/graph-views/') ? (answers.length > 1 ? answers.shift() : answers[0]) : pod);
        return service;
      };

      it.each([['100%', '100%25'], ['what?', 'what%3F'], ['a#b', 'a%23b'], ['50%25', '50%2525'], ['5% or 6%?', '5%25 or 6%25%3F'], ['Q&A, v1.2', 'Q&A, v1.2']])('saves and loads "%s" in one file of its own', async (name, file) => {
        const service = await views(answer(200));
        expect(await service.saveGraphView(name, {})).toBe(true);
        expect(await service.loadGraphView(name)).toEqual({});
        expect(files()).toEqual([`${file}.jsonld`, `${file}.jsonld`]);
        const put = mockFetch.mock.calls.find(([, init]) => init?.method === 'PUT');
        expect(JSON.parse(put![1].body)).toMatchObject({ name, '@id': `#${file}` });
      });

      it.each([['a%20b', 'a%20b'], ['what?', 'what?'], ['a#b', 'a#b'], ['../50% of what?', '50% of what?']])('still finds "%s", saved before names were escaped', async (name, before) => {
        const service = await views(answer(404), answer(200, { name }));
        expect(await service.loadGraphView(name)).toEqual({ name });
        expect(files()[1]).toBe(`${before}.jsonld`);
      });

      it('takes no other view for it', async () => {
        const service = await views(answer(404), answer(200, { name: 'a#c' }));
        expect(await service.loadGraphView('a#b')).toBeNull();
        expect(files()).toHaveLength(2);
      });

      it.each([['100%', 500], ['mine', 404]])('looks nowhere else for "%s" after a %i', async (name, status) => {
        const service = await views(answer(status));
        expect(await service.loadGraphView(name)).toBeNull();
        expect(files()).toHaveLength(1);
      });

      it('does not look again for somebody else', async () => {
        const who = (await import('../nostrAuthService')).nostrAuth.getCurrentUser as Mock;
        const first = who();
        const service = await views(answer(200, { name: 'what?' }));
        mockFetch.mockResolvedValueOnce(pod).mockImplementationOnce(async () => { who.mockReturnValue({ pubkey: 'other' }); return answer(404); });
        try {
          await expect(service.loadGraphView('what?')).rejects.toThrow(/changed/);
          expect(files()).toEqual(['what%3F.jsonld']);
        } finally {
          who.mockReturnValue(first);
        }
      });

      it('lists what was saved under names it can load, each its own', async () => {
        // As the server does it: the query is no part of the name, an escaped sign is the sign, and names are listed raw.
        const kept = new Map<string, unknown>();
        const { default: service } = await import('../SolidPodService');
        mockFetch.mockReset().mockImplementation(async (url: string, init?: RequestInit) => {
          if (!String(url).includes('/graph-views/')) return pod;
          const file = decodeURIComponent(new URL(url, 'http://localhost').pathname.split('/graph-views/')[1]);
          if (init?.method === 'PUT') { kept.set(file, JSON.parse(String(init.body))); return answer(201); }
          if (!file) return answer(200, { 'ldp:contains': [...kept.keys()].map((f) => ({ '@id': `/p/graph-views/${f}` })) });
          return kept.has(file) ? answer(200, kept.get(file)) : answer(404);
        });
        const names = ['100%', '50%', '50%25', 'a b', 'a%20b', 'what?', 'what', 'a#b', 'a#c', '50%? of #1%', 'é & ü'];
        for (const name of names) expect(await service.saveGraphView(name, {})).toBe(true);
        expect((await service.listGraphViews())?.sort()).toEqual([...names].sort());
        for (const name of names) expect((await service.loadGraphView(name))?.name).toBe(name);
      });
    });

    it('cleans the name it loads too, and calls an impossible one not found', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      mockFetch.mockReset().mockResolvedValueOnce(pod).mockResolvedValueOnce({ ok: true, json: async () => ({}) }).mockResolvedValueOnce(pod);
      await solidPodService.loadGraphView('a/../b');
      expect(mockFetch.mock.calls[1][0]).toMatch(/graph-views\/[^/]+\.jsonld$/);
      expect(await solidPodService.loadGraphView('..')).toBeNull();
    });

    it('gives nobody what the person before them asked for', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      const { nostrAuth } = await import('../nostrAuthService');
      const first = nostrAuth.getCurrentUser();
      try {
        for (const work of [() => solidPodService.loadGraphView('mine'), () => solidPodService.listGraphViews()]) {
          (nostrAuth.getCurrentUser as Mock).mockReturnValue(first);
          mockFetch.mockReset().mockResolvedValueOnce(pod).mockResolvedValueOnce({ ok: true, status: 200, json: async () => {
            (nostrAuth.getCurrentUser as Mock).mockReturnValue({ pubkey: 'other' });
            return { physics: { damping: 1 } };
          } });
          await expect(work()).rejects.toThrow(/changed/);
        }
      } finally {
        (nostrAuth.getCurrentUser as Mock).mockReturnValue(first);
      }
    });

    it('starts the second request in the very step that checked the person', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      const who = (await import('../nostrAuthService')).nostrAuth.getCurrentUser as Mock;
      const first = who();
      let podKnown = false;
      // They leave right after the check: the request has to know its person by then, or it goes out as nobody's.
      who.mockImplementation(() => { if (podKnown) queueMicrotask(() => who.mockReturnValue(null)); return first; });
      mockFetch.mockReset().mockResolvedValue({ ok: true, json: async () => { podKnown = true; return pod.json(); } });
      try {
        await expect(solidPodService.saveGraphView('mine', {})).rejects.toThrow(/changed/);
        expect(mockFetch).toHaveBeenCalledOnce();
      } finally {
        who.mockReset().mockReturnValue(first);
      }
    });

    it('cleans the name, and does not call a refused save a saved one', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      mockFetch.mockReset().mockResolvedValueOnce(pod).mockResolvedValueOnce({ ok: false, status: 403, text: async () => '' });
      expect(await solidPodService.saveGraphView('a/../b', {})).toBe(false);
      expect(mockFetch.mock.calls[1][0]).toMatch(/graph-views\/[^/]+\.jsonld$/);
    });

    it('says so when there is no pod', async () => {
      const { default: solidPodService } = await import('../SolidPodService');
      mockFetch.mockResolvedValue({ ok: false, json: async () => ({ error: 'no' }) });
      expect(await solidPodService.saveGraphView('mine', {})).toBe(false);
      expect(await solidPodService.loadGraphView('mine')).toBeNull();
      expect(mockFetch).toHaveBeenCalledTimes(2);
    });

    it.each([
      ['somebody else has signed in', { pubkey: 'other', npub: 'npub1other', isPowerUser: false }],
      ['nobody is signed in', null],
    ])('neither saves nor reads once %s while the pod was asked for', async (_, next) => {
      const { default: solidPodService } = await import('../SolidPodService');
      const { nostrAuth } = await import('../nostrAuthService');
      const first = nostrAuth.getCurrentUser();
      try {
        for (const work of [() => solidPodService.saveGraphView('mine', {}), () => solidPodService.loadGraphView('mine'), () => solidPodService.listGraphViews()]) {
          (nostrAuth.getCurrentUser as Mock).mockReturnValue(first);
          mockFetch.mockReset().mockImplementationOnce(async () => ({
            ...pod, json: async () => { (nostrAuth.getCurrentUser as Mock).mockReturnValue(next); return pod.json(); },
          }));
          await expect(work()).rejects.toThrow(/changed/);
          expect(mockFetch).toHaveBeenCalledOnce();
        }
      } finally {
        (nostrAuth.getCurrentUser as Mock).mockReturnValue(first);
      }
    });
  });

  describe('Authentication', () => {
    it('signs each request with NIP-98', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({ exists: true })
      });

      const { default: solidPodService } = await import('../SolidPodService');
      await solidPodService.checkPodExists();

      const call = mockFetch.mock.calls[0];
      const options = call[1];
      const headers = options.headers;

      expect(headers.get('Authorization')).toBe('Nostr signed-GET');
    });

    it('should include credentials: include in fetch options', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({})
      });

      const { default: solidPodService } = await import('../SolidPodService');
      await solidPodService.fetchJsonLd('/pods/test/');

      expect(mockFetch).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          credentials: 'include'
        })
      );
    });
  });

  describe('Error Handling', () => {
    it('should handle network errors gracefully', async () => {
      mockFetch.mockRejectedValueOnce(new Error('Network error'));

      const { default: solidPodService } = await import('../SolidPodService');
      const result = await solidPodService.checkPodExists();

      expect(result.exists).toBe(false);
    });

    it('should throw on fetch failure for JSON-LD', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: false,
        status: 404
      });

      const { default: solidPodService } = await import('../SolidPodService');

      await expect(solidPodService.fetchJsonLd('/pods/nonexistent/'))
        .rejects.toThrow();
    });
  });

  describe('Path Resolution', () => {
    it('should resolve relative paths', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({})
      });

      const { default: solidPodService } = await import('../SolidPodService');
      await solidPodService.fetchJsonLd('pods/test/');

      expect(mockFetch).toHaveBeenCalledWith(
        expect.stringMatching(/\/solid\/pods\/test\//),
        expect.any(Object)
      );
    });

    it('should preserve absolute URLs', async () => {
      mockFetch.mockResolvedValueOnce({
        ok: true,
        json: async () => ({})
      });

      const { default: solidPodService } = await import('../SolidPodService');
      await solidPodService.fetchJsonLd('http://other.server/pod/');

      expect(mockFetch).toHaveBeenCalledWith(
        'http://other.server/pod/',
        expect.any(Object)
      );
    });
  });
});

describe('WebSocket Subscription', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('should create subscription and return unsubscribe function', async () => {
    const { default: solidPodService } = await import('../SolidPodService');

    const callback = vi.fn();
    const unsubscribe = solidPodService.subscribe('http://localhost:3030/pods/test/resource', callback);

    expect(typeof unsubscribe).toBe('function');
  });

  it('should track subscriptions by URL', async () => {
    const { default: solidPodService } = await import('../SolidPodService');

    const callback1 = vi.fn();
    const callback2 = vi.fn();

    solidPodService.subscribe('http://localhost:3030/pods/test/resource1', callback1);
    solidPodService.subscribe('http://localhost:3030/pods/test/resource2', callback2);

    // Both should be tracked
    expect(callback1).not.toHaveBeenCalled();
    expect(callback2).not.toHaveBeenCalled();
  });

  it('should clean up on unsubscribe', async () => {
    const { default: solidPodService } = await import('../SolidPodService');

    const callback = vi.fn();
    const unsubscribe = solidPodService.subscribe('http://localhost:3030/pods/test/resource', callback);

    // Unsubscribe
    unsubscribe();

    // Should not throw
    expect(() => unsubscribe()).not.toThrow();
  });
});

describe('useSolidPod Hook Integration', () => {
  // Note: Hook tests would typically use @testing-library/react-hooks
  // These are placeholder tests for the hook behavior

  it('should export hook return type correctly', async () => {
    const { useSolidPod } = await import('../../features/solid/hooks/useSolidPod');

    // Verify the hook is exported correctly
    expect(typeof useSolidPod).toBe('function');
  });
});

describe('useSolidResource Hook Integration', () => {
  it('should export hook return type correctly', async () => {
    const { useSolidResource } = await import('../../features/solid/hooks/useSolidResource');

    // Verify the hook is exported correctly
    expect(typeof useSolidResource).toBe('function');
  });
});
