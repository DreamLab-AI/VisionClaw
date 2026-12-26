/**
 * ADR-2205 — one NIP-07 signature per session.
 *
 * Real nostr-tools throughout (no crypto mocks): the bind request and the
 * session-signed tokens are decoded and their signatures verified. jsdom hands
 * noble a Node-realm `TextEncoder` result that fails its `instanceof Uint8Array`
 * guard, so `TextEncoder` is wrapped to return in-realm arrays.
 */
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { finalizeEvent, generateSecretKey, getPublicKey, verifyEvent } from 'nostr-tools/pure';
import { bytesToHex } from '@noble/hashes/utils';

// nostr-tools captures `new TextEncoder()` at import, so wrap it before the imports run.
vi.hoisted(() => {
  const NodeEncoder = globalThis.TextEncoder;
  (globalThis as any).TextEncoder = class {
    encoding = 'utf-8';
    encode(input?: string) { return new Uint8Array(new NodeEncoder().encode(input)); }
  };
});

vi.mock('../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: vi.fn((e: unknown) => e),
}));

import { nostrAuth } from '../nostrAuthService';
import { refusalOf } from '../session';
import { UnifiedApiClient } from '../api/UnifiedApiClient';
import { fetchWithAuth } from '../solidPod/ldpClient';
import { computeAuthHeaders, initializeAuthInterceptor } from '../api/authInterceptor';

const ORIGIN = 'http://localhost:3001';
const BIND_URL = `${ORIGIN}/api/auth/nostr/session-key`;

const realSecret = generateSecretKey();
const realPub = getPublicKey(realSecret);

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

function decode(authorization: string) {
  expect(authorization.startsWith('Nostr ')).toBe(true);
  return JSON.parse(atob(authorization.slice('Nostr '.length)));
}

describe('bound session key (ADR-2205)', () => {
  let signEvent: ReturnType<typeof vi.fn>;
  let fetchMock: ReturnType<typeof vi.fn>;
  let binds: Array<{ headers: Record<string, string>; body: string }>;
  let revokes: Array<{ headers: Record<string, string> }>;
  let revokeBehaviour: () => Response;
  let apiBehaviour: (n: number) => Response;
  let apiCalls: number;

  beforeEach(() => {
    vi.stubGlobal('location', {
      hostname: 'localhost', origin: ORIGIN, href: `${ORIGIN}/`, protocol: 'http:', host: 'localhost:3001',
    });
    const store = (): Storage => {
      const m = new Map<string, string>();
      return {
        get length() { return m.size; },
        clear: () => m.clear(),
        getItem: (k: string) => m.get(k) ?? null,
        key: (i: number) => [...m.keys()][i] ?? null,
        removeItem: (k: string) => void m.delete(k),
        setItem: (k: string, v: string) => void m.set(k, v),
      };
    };
    vi.stubGlobal('localStorage', store());
    vi.stubGlobal('sessionStorage', store());
    vi.stubEnv('DEV', false);
    vi.stubEnv('VITE_DEV_MODE_AUTH', 'false');
    signEvent = vi.fn(async (e: any) => finalizeEvent(e, realSecret));
    (window as any).nostr = { getPublicKey: vi.fn(async () => realPub), signEvent };
    binds = [];
    revokes = [];
    revokeBehaviour = () => json({ revoked: 1 });
    apiCalls = 0;
    apiBehaviour = () => json({ ok: true });
    fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
      if (url === BIND_URL && init?.method === 'DELETE') {
        revokes.push({ headers: init.headers as Record<string, string> });
        return revokeBehaviour();
      }
      if (url === BIND_URL) {
        binds.push({ headers: init!.headers as Record<string, string>, body: init!.body as string });
        return json({ sessionPubkey: JSON.parse(init!.body as string).sessionPubkey, expiresAt: Math.floor(Date.now() / 1000) + 600 });
      }
      apiCalls += 1;
      return apiBehaviour(apiCalls);
    });
    vi.stubGlobal('fetch', fetchMock);
    (nostrAuth as any).initialized = false;
    (nostrAuth as any).currentUser = null;
    (nostrAuth as any).localPrivateKey = null;
  });

  afterEach(async () => {
    await nostrAuth.logout();
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
    delete (window as any).nostr;
  });

  it('signs a governance decision with the human key, never the session key', async () => {
    await nostrAuth.login();
    expect(nostrAuth.hasSessionKey()).toBe(true);
    signEvent.mockClear();
    const template = {
      kind: 31403,
      created_at: Math.floor(Date.now() / 1000),
      tags: [['d', 'case-1'], ['e', 'ab'.repeat(32)]],
      content: '{"action":"approve","case_id":"case-1","reasoning":""}',
    };
    const signed = await nostrAuth.signHumanEvent(template);
    expect(signEvent).toHaveBeenCalledTimes(1); // the human's own extension
    expect(signed.pubkey).toBe(realPub);
    expect(verifyEvent(signed)).toBe(true);
    expect(signed.content).toBe(template.content);
  });

  it('refuses a decision signer whose key is not the signed-in user', async () => {
    await nostrAuth.login();
    const other = generateSecretKey();
    signEvent.mockImplementation(async (e: any) => finalizeEvent(e, other));
    await expect(
      nostrAuth.signHumanEvent({ kind: 31403, created_at: 1, tags: [], content: '{}' }),
    ).rejects.toThrow(/not the signed-in user/);
  });

  it('binds once at sign-in; N later requests cause ZERO window.nostr.signEvent calls', async () => {
    await nostrAuth.login();
    expect(signEvent).toHaveBeenCalledTimes(1); // the bind itself
    expect(binds).toHaveLength(1);
    signEvent.mockClear();

    const tokens: string[] = [];
    for (let i = 0; i < 8; i++) {
      const headers = await computeAuthHeaders(`${ORIGIN}/api/settings/all?i=${i}`, 'GET');
      tokens.push(headers.Authorization);
    }
    expect(signEvent).toHaveBeenCalledTimes(0);

    const bound = JSON.parse(binds[0].body);
    const bindEvent = decode(binds[0].headers.Authorization);
    expect(bindEvent.pubkey).toBe(realPub);
    expect(bindEvent.tags.find((t: string[]) => t[0] === 'payload')).toBeTruthy();
    expect(bindEvent.tags.find((t: string[]) => t[0] === 'session')).toBeUndefined();
    expect(verifyEvent(bindEvent)).toBe(true);

    for (const t of tokens) {
      const ev = decode(t);
      expect(ev.pubkey).toBe(bound.sessionPubkey);
      expect(ev.pubkey).not.toBe(realPub);
      expect(ev.tags).toContainEqual(['session', realPub]);
      expect(verifyEvent(ev)).toBe(true);
    }
    expect(new Set(tokens).size).toBe(tokens.length);
  });

  it('never persists the session secret', async () => {
    await nostrAuth.login();
    const sk = (nostrAuth as any).sessionKey?.secret as Uint8Array | undefined;
    expect(sk).toBeInstanceOf(Uint8Array);
    const hex = bytesToHex(sk!);
    expect(JSON.stringify([...Array(localStorage.length).keys()].map((i) => localStorage.getItem(localStorage.key(i)!)))).not.toContain(hex);
    expect(JSON.stringify([...Array(sessionStorage.length).keys()].map((i) => sessionStorage.getItem(sessionStorage.key(i)!)))).not.toContain(hex);
  });

  it('uses the real signer for requests the server refuses a session key', async () => {
    await nostrAuth.login();
    signEvent.mockClear();
    await computeAuthHeaders(`${ORIGIN}/api/auth/nostr/api-keys`, 'POST', '{}');
    await computeAuthHeaders(`${ORIGIN}/api/admin/rbac/users/abc/role`, 'PUT', '{}');
    await computeAuthHeaders(`${ORIGIN}/api/auth/nostr/session-key`, 'POST', '{}');
    expect(signEvent).toHaveBeenCalledTimes(3);
    // The Solid proxy forwards the token upstream, so it needs the real signer too.
    await computeAuthHeaders(`${ORIGIN}/solid/pods/init`, 'POST', '{}');
    await computeAuthHeaders(`${ORIGIN}/api/solid/x/`, 'GET');
    await computeAuthHeaders(`${ORIGIN}/api/pay/charge`, 'POST', '{}');
    expect(signEvent).toHaveBeenCalledTimes(6);
    signEvent.mockClear();
    // Reading RBAC state stays on the session key.
    await computeAuthHeaders(`${ORIGIN}/api/admin/rbac/whoami`, 'GET');
    expect(signEvent).toHaveBeenCalledTimes(0);
  });

  it('does not send a role change signed by an account other than the signed-in one', async () => {
    await nostrAuth.login();
    // The person switches the extension to another of their accounts; the page still shows the first.
    const other = generateSecretKey();
    signEvent.mockImplementation(async (e: any) => finalizeEvent(e, other));
    await expect(
      computeAuthHeaders(`${ORIGIN}/api/admin/rbac/users/abc/role`, 'PUT', '{}'),
    ).rejects.toThrow(/not the signed-in user/);
  });

  it('sends nothing for the person shown once the extension uses another account, and ends their sign-in', async () => {
    localStorage.setItem('nostr_user', JSON.stringify({ pubkey: 'ef'.repeat(32), isPowerUser: false })); // stored by an older version
    await nostrAuth.initialize();
    const told: unknown[] = [];
    nostrAuth.onAuthStateChanged((s) => told.push(s.ended));
    await expect(nostrAuth.signRequest(`${ORIGIN}/api/graph`, 'GET')).rejects.toThrow(/changed/);
    expect(binds).toHaveLength(0);
    expect(signEvent).toHaveBeenCalledOnce();
    expect(nostrAuth.getCurrentUser()).toBeNull();
    expect(told.at(-1)).toMatch(/another account/);
    expect(localStorage.getItem('nostr_user')).toContain('efef'); // another tab may hold their key
  });

  it('sends none of several writes begun together, signed as the other account or unsigned', async () => {
    localStorage.setItem('nostr_user', JSON.stringify({ pubkey: 'ef'.repeat(32), isPowerUser: false }));
    await nostrAuth.initialize();
    const write = (n: number) => fetchWithAuth(`/solid/pods/me/${n}`, { method: 'PUT', body: `text ${n}` });
    const done = await Promise.allSettled([1, 2, 3, 4, 5, 6, 7, 8].map(write));
    expect(done.map((d) => d.status)).toEqual(Array(8).fill('rejected'));
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('sends no write whose person signs out while it is being signed', async () => {
    await nostrAuth.login();
    const before = apiCalls;
    const write = fetchWithAuth('/solid/pods/me/1', { method: 'PUT', body: 'text' });
    void nostrAuth.logout();
    await expect(write).rejects.toThrow(/changed/);
    expect(apiCalls).toBe(before);
  });

  it('gives no signature to a request whose person left while its text was being hashed', async () => {
    await nostrAuth.login();
    const waiting = nostrAuth.signRequest(`${ORIGIN}/solid/x`, 'PUT', 'text');
    void nostrAuth.logout();
    await expect(waiting).rejects.toThrow(/changed/);
  });

  it('takes an extension that writes its public key in capitals for the same person', async () => {
    await nostrAuth.login();
    signEvent.mockImplementation(async (e: any) => { const s = finalizeEvent(e, realSecret); return { ...s, pubkey: s.pubkey.toUpperCase() }; });
    await expect(nostrAuth.signRequest(`${ORIGIN}/solid/x`, 'GET')).resolves.toBeTruthy();
    expect(nostrAuth.getCurrentUser()?.pubkey).toBe(realPub);
  });

  it('leaves somebody in who entered their own key while the extension was asked', async () => {
    await nostrAuth.login();
    let sign: () => void = () => undefined;
    const other = generateSecretKey();
    signEvent.mockImplementation((e: any) => new Promise((ok) => { sign = () => ok(finalizeEvent(e, other)); }));
    const waiting = nostrAuth.signRequest(`${ORIGIN}/solid/x`, 'GET');
    await vi.waitFor(() => expect(signEvent).toHaveBeenCalledTimes(2));
    await nostrAuth.loginWithKey(realPub, realSecret.slice());
    sign();
    await expect(waiting).rejects.toThrow(/not the signed-in/);
    expect(nostrAuth.isAuthenticated()).toBe(true);
  });

  it('an extension that names one account and signs with another signs nobody in', async () => {
    (window as any).nostr.getPublicKey = vi.fn(async () => 'ef'.repeat(32));
    const told: unknown[] = [];
    nostrAuth.onAuthStateChanged((s) => told.push(s.ended));
    expect((await nostrAuth.login()).authenticated).toBe(false);
    expect(told.at(-1)).toMatch(/another account/);
  });

  it('shares one bind between concurrent first requests', async () => {
    await nostrAuth.login();
    await nostrAuth.logout();
    (nostrAuth as any).currentUser = { pubkey: realPub, npub: 'n', isPowerUser: false };
    binds.length = 0;
    await Promise.all(Array.from({ length: 6 }, (_, i) => computeAuthHeaders(`${ORIGIN}/api/x?${i}`, 'GET')));
    expect(binds).toHaveLength(1);
  });

  it('re-binds exactly once and retries exactly once on session_key_expired', async () => {
    const client = new UnifiedApiClient('/api');
    initializeAuthInterceptor(client);
    await nostrAuth.login();
    expect(binds).toHaveLength(1);
    apiBehaviour = (n) => (n === 1 ? json({ code: 'session_key_expired', error: 'session_key_expired' }, 401) : json({ ok: true }));
    const res = await client.get('/graph/data');
    expect(res.status).toBe(200);
    expect(apiCalls).toBe(2);
    expect(binds).toHaveLength(2);
    expect(binds[1].body).not.toBe(binds[0].body); // a fresh ephemeral key
  });

  it('does not loop when the retry is refused too', async () => {
    const client = new UnifiedApiClient('/api');
    initializeAuthInterceptor(client);
    await nostrAuth.login();
    apiBehaviour = () => json({ code: 'session_key_expired' }, 401);
    await expect(client.get('/graph/data')).rejects.toMatchObject({ status: 401 });
    expect(apiCalls).toBe(2);
    expect(binds).toHaveLength(2);
  });

  it('does not re-bind on an ordinary 401', async () => {
    const client = new UnifiedApiClient('/api');
    initializeAuthInterceptor(client);
    await nostrAuth.login();
    apiBehaviour = () => json({ error: 'nope' }, 401);
    await expect(client.get('/graph/data')).rejects.toMatchObject({ status: 401 });
    expect(apiCalls).toBe(1);
    expect(binds).toHaveLength(1);
  });

  it('re-binds ahead of expiry, so a socket upgrade never carries a stale key', async () => {
    await nostrAuth.login();
    (nostrAuth as any).sessionKey.expiresAt = Date.now() + 30_000; // inside the margin
    await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    expect(binds).toHaveLength(2);
  });

  it('says a request may prompt only while the extension would have to sign it', async () => {
    expect(nostrAuth.mayPromptToSign()).toBe(true);
    await nostrAuth.login();
    expect(nostrAuth.mayPromptToSign()).toBe(false);
    (nostrAuth as any).sessionKey.expiresAt = Date.now();
    expect(nostrAuth.mayPromptToSign()).toBe(true);
    (nostrAuth as any).localPrivateKey = realSecret;
    expect(nostrAuth.mayPromptToSign()).toBe(false);
    (nostrAuth as any).localPrivateKey = null;
  });

  it('logout clears the key, and the next sign-in binds a new one', async () => {
    await nostrAuth.login();
    const first = (nostrAuth as any).sessionKey.secret as Uint8Array;
    const firstCopy = new Uint8Array(first);
    expect(firstCopy.some((b) => b !== 0)).toBe(true);
    await nostrAuth.logout();
    expect((nostrAuth as any).sessionKey).toBeNull();
    expect(first.every((b) => b === 0)).toBe(true); // zeroed in place
    await nostrAuth.login();
    expect(binds).toHaveLength(2);
    expect(JSON.parse(binds[1].body).sessionPubkey).not.toBe(JSON.parse(binds[0].body).sessionPubkey);
  });

  /** The answer to a bind, given when the test likes. */
  const slowBind = () => {
    const usual = fetchMock.getMockImplementation()!;
    let give: () => void = () => undefined;
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      const answer = usual(url, init);
      return url === BIND_URL && init?.method === 'POST' ? new Promise((resolve) => { give = () => resolve(answer); }) : answer;
    });
    return () => give();
  };

  it('takes no key from a bind that ends after its person has signed out', async () => {
    const give = slowBind();
    const login = nostrAuth.login().catch(() => undefined);
    await vi.waitFor(() => expect(binds).toHaveLength(1));
    await nostrAuth.logout();
    give();
    await login;
    expect(nostrAuth.hasSessionKey()).toBe(false);
  });

  it('keeps no key of the person somebody signs in over', async () => {
    await nostrAuth.login();
    expect(nostrAuth.hasSessionKey()).toBe(true);
    const other = generateSecretKey();
    (window as any).nostr = { getPublicKey: async () => getPublicKey(other), signEvent: async (e: any) => finalizeEvent(e, other) };
    const give = slowBind();
    const login = nostrAuth.login();
    await vi.waitFor(() => expect(binds).toHaveLength(2));
    expect(nostrAuth.hasSessionKey()).toBe(false);
    give();
    await login;
  });

  it('sends no write that was waiting for a signature once the person has changed, and starts none after one', async () => {
    const api = new UnifiedApiClient('/api');
    initializeAuthInterceptor(api);
    await nostrAuth.login();
    let sign: () => void = () => undefined;
    const waiting = vi.spyOn(nostrAuth, 'signRequest').mockImplementationOnce(() => new Promise((resolve) => { sign = () => resolve('x'); }));
    const write = api.put('/settings/physics', { repelK: 999 }).then(() => 'sent', (e) => e.message);
    await vi.waitFor(() => expect(waiting).toHaveBeenCalled());
    const before = apiCalls;
    api.endStay();
    sign();
    expect(await write).toMatch(/person has changed/);
    expect(apiCalls).toBe(before);
    const first = api.post('/a', {}).then(() => api.post('/b', {}));
    api.endStay();
    await expect(first).rejects.toThrow(/person has changed/);
    waiting.mockRestore();
  });

  it('does not take the answer to an unsigned request for a refusal of the person who declined to sign', async () => {
    const api = new UnifiedApiClient('/api');
    initializeAuthInterceptor(api);
    await nostrAuth.login();
    const declined = vi.spyOn(nostrAuth, 'signRequest').mockRejectedValue(new Error('declined'));
    apiBehaviour = () => json({ error: 'sign in' }, 401);
    const error = await api.get('/graph/data', { retries: 0 }).catch((e) => e);
    expect(error.status).toBe(401);
    expect(refusalOf(error)).toBeNull();
    declined.mockRestore();
    expect(refusalOf(await api.get('/graph/data', { retries: 0 }).catch((e) => e))).toBe(401);
  });

  it('signs no decision for somebody who has left while the prompt was open', async () => {
    await nostrAuth.login();
    let sign: () => void = () => undefined;
    signEvent.mockImplementationOnce((e: any) => new Promise((resolve) => { sign = () => resolve(finalizeEvent(e, realSecret)); }));
    const decision = nostrAuth.signHumanEvent({ kind: 31403, created_at: 1, tags: [], content: '' });
    await nostrAuth.logout();
    sign();
    await expect(decision).rejects.toThrow(/changed/);
  });

  describe('another tab', () => {
    const elsewhere = (user: object | null, key: string | null = 'nostr_user') => {
      if (user) localStorage.setItem('nostr_user', JSON.stringify(user)); else localStorage.removeItem('nostr_user');
      window.dispatchEvent(Object.assign(new Event('storage'), { key, newValue: null }));
    };

    it.each([['signs out', null], ['signs in as somebody else', { pubkey: 'ef'.repeat(32) }]])('ends the sign-in here when it %s, and leaves what it stored', async (_, user) => {
      await nostrAuth.login();
      elsewhere(user);
      await vi.waitFor(() => expect(nostrAuth.isAuthenticated()).toBe(false));
      expect(localStorage.getItem('nostr_user')).toBe(user && JSON.stringify(user));
      expect(nostrAuth.hasSessionKey()).toBe(false);
    });

    it('ends a passkey sign-in too, also in a development build', async () => {
      vi.stubEnv('DEV', true);
      vi.stubEnv('VITE_DEV_MODE_AUTH', 'true');
      await nostrAuth.loginWithKey(realPub, realSecret.slice()); // wiped at sign-out
      expect(nostrAuth.isAuthenticated()).toBe(true);
      elsewhere(null);
      await vi.waitFor(() => expect(nostrAuth.getCurrentUser()).toBeNull());
    });

    it.each(['extension', 'passkey'])('is noticed before the next signature, though the event has not come yet (%s)', async (how) => {
      if (how === 'passkey') await nostrAuth.loginWithKey(realPub, realSecret.slice()); else await nostrAuth.login();
      localStorage.setItem('nostr_user', JSON.stringify({ pubkey: 'ef'.repeat(32) }));
      signEvent.mockClear();
      await expect(nostrAuth.signRequest(`${ORIGIN}/api/settings/physics`, 'PUT', '{}')).rejects.toThrow(/changed/);
      expect(signEvent).not.toHaveBeenCalled();
      expect(nostrAuth.isAuthenticated()).toBe(false);
    });

    it('is noticed when this tab gets the focus, though the event has not come yet', async () => {
      await nostrAuth.login();
      window.dispatchEvent(new Event('focus'));
      expect(nostrAuth.isAuthenticated()).toBe(true);
      localStorage.removeItem('nostr_user');
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(nostrAuth.isAuthenticated()).toBe(false));
    });

    it('is left once, however many sends ask meanwhile', async () => {
      await nostrAuth.login();
      localStorage.removeItem('nostr_user');
      for (let i = 0; i < 5; i++) expect(nostrAuth.followOtherTabs()).toBe(true);
      await vi.waitFor(() => expect(nostrAuth.isAuthenticated()).toBe(false));
      await new Promise((r) => setTimeout(r, 20));
      expect(revokes).toHaveLength(1);
    });

    it('does not sign out somebody who signs in here while the former person is still leaving', async () => {
      await nostrAuth.login();
      localStorage.removeItem('nostr_user');
      expect(nostrAuth.followOtherTabs()).toBe(true);
      await nostrAuth.loginWithKey('ef'.repeat(32), realSecret.slice());
      await new Promise((r) => setTimeout(r, 20));
      expect(nostrAuth.getCurrentUser()?.pubkey).toBe('ef'.repeat(32));
    });

    it('that cannot sign does not take the sign-in from the others', async () => {
      localStorage.setItem('nostr_user', JSON.stringify({ pubkey: realPub }));
      delete (window as any).nostr;
      vi.useFakeTimers();
      try {
        const other = new (nostrAuth.constructor as any)(); // a second tab: no extension, and the passkey is in the first
        await other.initialize();
        await vi.advanceTimersByTimeAsync(6000);
        expect(other.getCurrentUser()).toBeNull();
        expect(JSON.parse(localStorage.getItem('nostr_user')!).pubkey).toBe(realPub);
      } finally { vi.useRealTimers(); }
    });

    it('changes nothing here when the same person signs in there, or something else is stored', async () => {
      await nostrAuth.login();
      elsewhere({ pubkey: realPub });
      elsewhere({ pubkey: realPub }, 'something.else');
      await new Promise((r) => setTimeout(r, 20));
      expect(nostrAuth.isAuthenticated()).toBe(true);
    });
  });

  it('says that nobody is signed in without waiting for the server to revoke the key', async () => {
    await nostrAuth.login();
    const told: boolean[] = [];
    const off = nostrAuth.onAuthStateChanged((state) => told.push(state.authenticated));
    const usual = fetchMock.getMockImplementation()!;
    let answer: () => void = () => undefined;
    fetchMock.mockImplementation((url: string, init?: RequestInit) => (init?.method === 'DELETE'
      ? new Promise((resolve) => { answer = () => resolve(json({ ok: true })); }) : usual(url, init)));
    const out = nostrAuth.logout();
    await vi.waitFor(() => expect(told.at(-1)).toBe(false));
    expect(nostrAuth.isAuthenticated()).toBe(false);
    answer();
    await out;
    off();
  });

  it('falls back to ONE real signature per request when the bind is refused, without re-binding', async () => {
    fetchMock.mockImplementation(async (url: string) =>
      url === BIND_URL ? json({ error: 'no' }, 503) : json({ ok: true }));
    await nostrAuth.login(); // the one refused bind attempt (1 real signature)
    const attempts = () => fetchMock.mock.calls.filter((c) => c[0] === BIND_URL).length;
    expect(attempts()).toBe(1);
    signEvent.mockClear();
    const h1 = await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    const h2 = await computeAuthHeaders(`${ORIGIN}/api/y`, 'GET');
    expect(decode(h1.Authorization).pubkey).toBe(realPub);
    expect(decode(h2.Authorization).pubkey).toBe(realPub);
    expect(signEvent).toHaveBeenCalledTimes(2); // not 4: no bind retried per request
    expect(attempts()).toBe(1);
    // A later sign-in is a new session and tries again.
    await nostrAuth.logout();
    await nostrAuth.login();
    expect(attempts()).toBe(2);
  });

  it('never re-binds when the server has no bind endpoint (404/405)', async () => {
    fetchMock.mockImplementation(async (url: string) =>
      url === BIND_URL ? json({ error: 'nf' }, 404) : json({ ok: true }));
    await nostrAuth.login();
    signEvent.mockClear();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(Date.now() + 3600_000);
    await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    vi.useRealTimers();
    expect(fetchMock.mock.calls.filter((c) => c[0] === BIND_URL).length).toBe(1);
    expect(signEvent).toHaveBeenCalledTimes(1);
  });

  it('does not bind on every request when the granted lifetime is shorter than the margin', async () => {
    fetchMock.mockImplementation(async (url: string, init?: RequestInit) =>
      url === BIND_URL
        ? json({ sessionPubkey: JSON.parse(init!.body as string).sessionPubkey, expiresAt: Math.floor(Date.now() / 1000) + 60 })
        : json({ ok: true }));
    await nostrAuth.login();
    signEvent.mockClear();
    await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    await computeAuthHeaders(`${ORIGIN}/api/y`, 'GET');
    await computeAuthHeaders(`${ORIGIN}/api/z`, 'GET');
    expect(fetchMock.mock.calls.filter((c) => c[0] === BIND_URL).length).toBe(1);
    expect(signEvent).toHaveBeenCalledTimes(0);
  });

  it('counts only real-signer signatures in the sign tally', async () => {
    const { getSignStats } = await import('../signStats');
    await nostrAuth.login();
    getSignStats(true);
    for (let i = 0; i < 5; i++) await computeAuthHeaders(`${ORIGIN}/api/x?${i}`, 'GET');
    expect(getSignStats().total).toBe(0);
    await computeAuthHeaders(`${ORIGIN}/api/auth/nostr/api-keys`, 'POST', '{}');
    expect(getSignStats().total).toBe(1);
  });

  it('proves possession: the bind body carries a proof signed by the session key', async () => {
    await nostrAuth.login();
    const body = JSON.parse(binds[0].body);
    const proof = JSON.parse(body.proof);
    expect(verifyEvent(proof)).toBe(true);
    expect(proof.kind).toBe(27236);
    expect(proof.pubkey).toBe(body.sessionPubkey); // made BY the session key
    expect(proof.tags).toContainEqual(['principal', realPub]);
    expect(proof.tags).toContainEqual(['u', BIND_URL]);
    expect(proof.tags).toContainEqual(['expires', String(body.expiresIn)]);
    expect(proof.tags.find((t: string[]) => t[0] === 'nonce')?.[1]).toBeTruthy();
    expect(Math.abs(proof.created_at - Date.now() / 1000)).toBeLessThan(30);
  });

  it('logout revokes the binding server-side, signed by the session key, with no extension prompt', async () => {
    await nostrAuth.login();
    const sessionPub = JSON.parse(binds[0].body).sessionPubkey;
    signEvent.mockClear();
    await nostrAuth.logout();
    expect(revokes).toHaveLength(1);
    expect(signEvent).toHaveBeenCalledTimes(0);
    const ev = decode(revokes[0].headers.Authorization);
    expect(ev.pubkey).toBe(sessionPub);
    expect(ev.tags).toContainEqual(['session', realPub]);
    expect(verifyEvent(ev)).toBe(true);
    expect((nostrAuth as any).sessionKey).toBeNull();
  });

  it('logout still clears the key when the revoke fails', async () => {
    await nostrAuth.login();
    const first = (nostrAuth as any).sessionKey.secret as Uint8Array;
    revokeBehaviour = () => json({ error: 'down' }, 503);
    await nostrAuth.logout();
    expect(revokes).toHaveLength(1);
    expect((nostrAuth as any).sessionKey).toBeNull();
    expect(first.every((b) => b === 0)).toBe(true);
  });

  it('treats "not admitted" as final for the session: per-request signing, never a second bind', async () => {
    fetchMock.mockImplementation(async (url: string) =>
      url === BIND_URL
        ? json({ error: 'x', code: 'session_key_not_admitted' }, 403)
        : json({ ok: true }));
    await nostrAuth.login();
    signEvent.mockClear();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(Date.now() + 3600_000); // far beyond the ordinary retry cooldown
    const h = await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    vi.useRealTimers();
    expect(decode(h.Authorization).pubkey).toBe(realPub);
    expect(signEvent).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls.filter((c) => c[0] === BIND_URL).length).toBe(1);
  });

  it('leaves the loopback dev-token path alone', async () => {
    vi.stubEnv('DEV', true);
    vi.stubEnv('VITE_DEV_MODE_AUTH', 'true');
    (nostrAuth as any).currentUser = { pubkey: realPub, npub: 'n', isPowerUser: true };
    const h = await computeAuthHeaders(`${ORIGIN}/api/x`, 'GET');
    expect(h.Authorization).toBe(`Bearer ${nostrAuth.getDevSessionToken()}`);
    expect(signEvent).not.toHaveBeenCalled();
    expect(binds).toHaveLength(0);
  });
});
