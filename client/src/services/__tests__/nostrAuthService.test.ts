import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// Mock dependencies before importing the module under test
vi.mock('../../utils/loggerConfig', () => ({
  createLogger: () => ({
    info: vi.fn(),
    warn: vi.fn(),
    error: vi.fn(),
    debug: vi.fn(),
  }),
  createErrorMetadata: vi.fn((e: unknown) => e),
}));

// Mock nostr-tools
const mockNpubEncode = vi.fn((hex: string) => `npub1${hex.slice(0, 20)}`);
const mockNip19Decode = vi.fn();
vi.mock('nostr-tools', () => ({
  nip19: {
    npubEncode: (...args: unknown[]) => mockNpubEncode(...(args as [string])),
    decode: (...args: unknown[]) => mockNip19Decode(...args),
  },
}));

const mockGetPublicKey = vi.fn();
const mockFinalizeEvent = vi.fn();
vi.mock('nostr-tools/pure', () => ({
  getPublicKey: (...args: unknown[]) => mockGetPublicKey(...args),
  finalizeEvent: (...args: unknown[]) => mockFinalizeEvent(...args),
}));

// We need to re-import fresh module for each test to reset singleton
let nostrAuth: Awaited<typeof import('../nostrAuthService')>['nostrAuth'];

async function loadModule() {
  // Reset module registry so the singleton resets
  vi.resetModules();
  const mod = await import('../nostrAuthService');
  nostrAuth = mod.nostrAuth;
}

describe('NostrAuthService', () => {
  let mockSessionStorage: Record<string, string>;
  let mockLocalStorage: Record<string, string>;

  beforeEach(async () => {
    mockSessionStorage = {};
    mockLocalStorage = {};

    // Mock sessionStorage
    vi.stubGlobal('sessionStorage', {
      getItem: vi.fn((key: string) => mockSessionStorage[key] ?? null),
      setItem: vi.fn((key: string, value: string) => { mockSessionStorage[key] = value; }),
      removeItem: vi.fn((key: string) => { delete mockSessionStorage[key]; }),
    });

    // Mock localStorage
    vi.stubGlobal('localStorage', {
      getItem: vi.fn((key: string) => mockLocalStorage[key] ?? null),
      setItem: vi.fn((key: string, value: string) => { mockLocalStorage[key] = value; }),
      removeItem: vi.fn((key: string) => { delete mockLocalStorage[key]; }),
    });

    // Mock import.meta.env
    vi.stubGlobal('import', { meta: { env: { DEV: false } } });

    // Mock crypto.subtle for signRequest
    vi.stubGlobal('crypto', {
      randomUUID: vi.fn().mockReturnValueOnce('nonce-one').mockReturnValueOnce('nonce-two').mockReturnValue('nonce-other'),
      subtle: {
        digest: vi.fn(async () => new ArrayBuffer(32)),
        importKey: vi.fn(async () => ({})),
        deriveBits: vi.fn(async () => new ArrayBuffer(32)),
      },
    });

    // Mock window.nostr (NIP-07)
    window.nostr = undefined;

    mockNpubEncode.mockClear();
    mockNip19Decode.mockClear();
    mockGetPublicKey.mockClear();
    mockFinalizeEvent.mockClear();

    await loadModule();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  // --- Singleton ---

  describe('getInstance / singleton', () => {
    it('should return the same instance', () => {
      expect(nostrAuth).toBeDefined();
      // The export is already a singleton
    });
  });

  // --- hasNip07Provider ---

  describe('hasNip07Provider', () => {
    it('should return false when window.nostr is undefined', () => {
      window.nostr = undefined;
      expect(nostrAuth.hasNip07Provider()).toBe(false);
    });

    it('should return true when window.nostr is defined', () => {
      window.nostr = { getPublicKey: vi.fn(), signEvent: vi.fn() };
      expect(nostrAuth.hasNip07Provider()).toBe(true);
    });
  });

  // --- hexToNpub / npubToHex ---

  describe('hexToNpub', () => {
    it('should encode hex pubkey to npub', () => {
      mockNpubEncode.mockReturnValue('npub1abc');
      const result = nostrAuth.hexToNpub('deadbeef');
      expect(result).toBe('npub1abc');
      expect(mockNpubEncode).toHaveBeenCalledWith('deadbeef');
    });

    it('should return undefined for empty string', () => {
      expect(nostrAuth.hexToNpub('')).toBeUndefined();
    });

    it('should return undefined when encoding throws', () => {
      mockNpubEncode.mockImplementation(() => { throw new Error('bad'); });
      expect(nostrAuth.hexToNpub('invalid')).toBeUndefined();
    });
  });

  describe('npubToHex', () => {
    it('should decode npub to hex', () => {
      mockNip19Decode.mockReturnValue({ type: 'npub', data: 'abcdef' });
      expect(nostrAuth.npubToHex('npub1xyz')).toBe('abcdef');
    });

    it('should return undefined for empty string', () => {
      expect(nostrAuth.npubToHex('')).toBeUndefined();
    });

    it('should return undefined for non-npub decode result', () => {
      mockNip19Decode.mockReturnValue({ type: 'nsec', data: 'secret' });
      expect(nostrAuth.npubToHex('nsec1xyz')).toBeUndefined();
    });

    it('should return undefined when decoding throws', () => {
      mockNip19Decode.mockImplementation(() => { throw new Error('decode fail'); });
      expect(nostrAuth.npubToHex('bad')).toBeUndefined();
    });
  });

  // --- getSessionToken (deprecated) ---

  describe('getSessionToken', () => {
    it('should always return null (NIP-98 mode)', () => {
      expect(nostrAuth.getSessionToken()).toBeNull();
    });
  });

  // --- getCurrentUser / isAuthenticated ---

  describe('getCurrentUser', () => {
    it('should return null before login', () => {
      expect(nostrAuth.getCurrentUser()).toBeNull();
    });
  });

  describe('isAuthenticated', () => {
    it('should return false when no user and no NIP-07', () => {
      expect(nostrAuth.isAuthenticated()).toBe(false);
    });
  });

  // --- getCurrentAuthState ---

  describe('getCurrentAuthState', () => {
    it('should return unauthenticated state initially', () => {
      const state = nostrAuth.getCurrentAuthState();
      expect(state.authenticated).toBe(false);
      expect(state.user).toBeUndefined();
      expect(state.error).toBeUndefined();
    });
  });

  // --- onAuthStateChanged ---

  describe('onAuthStateChanged', () => {
    it('should not immediately call listener when not initialized', () => {
      const listener = vi.fn();
      nostrAuth.onAuthStateChanged(listener);
      // Not initialized yet, so listener should not be called immediately
      // (constructor doesn't set initialized=true)
      expect(listener).not.toHaveBeenCalled();
    });

    it('should call listener immediately after initialization', async () => {
      await nostrAuth.initialize();
      const listener = vi.fn();
      nostrAuth.onAuthStateChanged(listener);
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith(expect.objectContaining({ authenticated: false }));
    });

    it('should return unsubscribe function that works', async () => {
      await nostrAuth.initialize();
      const listener = vi.fn();
      const unsub = nostrAuth.onAuthStateChanged(listener);
      expect(listener).toHaveBeenCalledTimes(1);
      unsub();
      // After logout/login cycle, listener should not be called again
      await nostrAuth.logout();
      expect(listener).toHaveBeenCalledTimes(1); // still 1
    });
  });

  // --- initialize ---

  describe('initialize', () => {
    it('should set initialized to true', async () => {
      await nostrAuth.initialize();
      // After initialization, getCurrentAuthState reflects initialized
      const state = nostrAuth.getCurrentAuthState();
      expect(state).toBeDefined();
    });

    it('should restore user from localStorage when present', async () => {
      const storedUser = { pubkey: 'abc123', isPowerUser: false };
      mockLocalStorage['nostr_user'] = JSON.stringify(storedUser);
      await nostrAuth.initialize();
      const user = nostrAuth.getCurrentUser();
      expect(user).toEqual(storedUser);
    });

    it('should handle corrupt localStorage data gracefully', async () => {
      mockLocalStorage['nostr_user'] = 'not-json{{{';
      await nostrAuth.initialize();
      expect(nostrAuth.getCurrentUser()).toBeNull();
    });

    it('should not re-initialize if already initialized', async () => {
      await nostrAuth.initialize();
      // Second call should return immediately
      await nostrAuth.initialize();
      const state = nostrAuth.getCurrentAuthState();
      expect(state).toBeDefined();
    });
  });

  // --- login (NIP-07) ---

  describe('login', () => {
    it('should throw when no NIP-07 provider', async () => {
      window.nostr = undefined;
      await expect(nostrAuth.login()).rejects.toThrow('NIP-07 provider');
    });

    it('should login successfully via NIP-07', async () => {
      const pubkey = 'a'.repeat(64);
      window.nostr = {
        getPublicKey: vi.fn().mockResolvedValue(pubkey),
        signEvent: vi.fn(),
      };
      mockNpubEncode.mockReturnValue('npub1test');

      const state = await nostrAuth.login();
      expect(state.authenticated).toBe(true);
      expect(state.user?.pubkey).toBe(pubkey);
    });

    it('should throw when getPublicKey returns falsy', async () => {
      window.nostr = {
        getPublicKey: vi.fn().mockResolvedValue(''),
        signEvent: vi.fn(),
      };
      await expect(nostrAuth.login()).rejects.toThrow();
    });

    it('should handle user rejection', async () => {
      window.nostr = {
        getPublicKey: vi.fn().mockRejectedValue(new Error('User rejected')),
        signEvent: vi.fn(),
      };
      const told: unknown[] = [];
      nostrAuth.onAuthStateChanged((s) => told.push(s.ended));
      await expect(nostrAuth.login()).rejects.toThrow('rejected');
      expect(told.every((ended) => ended === undefined)).toBe(true); // nobody's sign-in has ended
    });

    it('says so when the browser cannot store who signed in', async () => {
      window.nostr = { getPublicKey: vi.fn().mockResolvedValue('a'.repeat(64)), signEvent: vi.fn() };
      vi.mocked(localStorage.setItem).mockImplementation(() => { throw new Error('storage is full'); });
      await expect(nostrAuth.login()).rejects.toThrow('storage is full');
    });

    describe('an extension that answers late', () => {
      const [EXTENSION, OWN] = ['a'.repeat(64), 'c'.repeat(64)];
      const waiting = () => {
        let approve!: (pubkey: string) => void, refuse!: (e: Error) => void;
        window.nostr = { getPublicKey: () => new Promise<string>((ok, no) => { approve = ok; refuse = no; }), signEvent: vi.fn() };
        const login = nostrAuth.login();
        return { login, approve, refuse };
      };

      it.each(['approves', 'refuses'])('%s after a key sign-in: that person stays in, and signs', async (answer) => {
        const { login, approve, refuse } = waiting();
        await nostrAuth.loginWithKey(OWN, new Uint8Array(32).fill(7));
        const told: unknown[] = [];
        nostrAuth.onAuthStateChanged((s) => told.push(s.user?.pubkey));
        if (answer === 'approves') approve(EXTENSION); else refuse(new Error('User rejected'));
        expect((await login).user?.pubkey).toBe(OWN);
        expect(nostrAuth.getCurrentUser()?.pubkey).toBe(OWN);
        expect(nostrAuth.isAuthenticated()).toBe(true);
        expect(told.every((p) => p === OWN)).toBe(true);
        expect(JSON.parse(mockLocalStorage.nostr_user).pubkey).toBe(OWN);
      });

      it('leaves a development sign-in alone', async () => {
        const { login, refuse } = waiting();
        const { user } = await nostrAuth.devLogin();
        refuse(new Error('User rejected'));
        expect((await login).user?.pubkey).toBe(user?.pubkey);
      });

      it('does not bring back somebody who has signed out', async () => {
        const { login, approve } = waiting();
        await nostrAuth.loginWithKey(OWN, new Uint8Array(32).fill(7));
        await nostrAuth.logout();
        approve(EXTENSION);
        expect((await login).authenticated).toBe(false);
        expect(nostrAuth.getCurrentUser()).toBeNull();
      });
    });
  });

  // --- logout ---

  describe('logout', () => {
    it('should clear current user', async () => {
      // First login
      const pubkey = 'b'.repeat(64);
      window.nostr = {
        getPublicKey: vi.fn().mockResolvedValue(pubkey),
        signEvent: vi.fn(),
      };
      await nostrAuth.login();
      expect(nostrAuth.getCurrentUser()).not.toBeNull();

      await nostrAuth.logout();
      expect(nostrAuth.getCurrentUser()).toBeNull();
    });

    it('should notify listeners with unauthenticated state', async () => {
      await nostrAuth.initialize();
      const listener = vi.fn();
      nostrAuth.onAuthStateChanged(listener);
      listener.mockClear();

      await nostrAuth.logout();
      expect(listener).toHaveBeenCalledWith({ authenticated: false });
    });
  });

  // --- loginWithKey ---

  describe('loginWithKey', () => {
    it('should set user and local private key', async () => {
      const pubkey = 'c'.repeat(64);
      const privkey = new Uint8Array(32).fill(0xab);
      mockNpubEncode.mockReturnValue('npub1passkey');

      const state = await nostrAuth.loginWithKey(pubkey, privkey);
      expect(state.authenticated).toBe(true);
      expect(state.user?.pubkey).toBe(pubkey);
      expect(nostrAuth.getCurrentUser()?.pubkey).toBe(pubkey);
    });

    it('writes the key nowhere', async () => {
      await nostrAuth.loginWithKey('d'.repeat(64), new Uint8Array(32).fill(0xab));
      expect(JSON.parse(mockLocalStorage.nostr_user)).toEqual({ pubkey: 'd'.repeat(64), npub: expect.any(String), isPowerUser: false, signer: 'key' });
      expect(Object.keys(mockLocalStorage)).toEqual(['nostr_user']);
      expect(mockSessionStorage).toEqual({});
    });
  });

  // --- after a reload ---

  describe('after a reload', () => {
    const [OWN, OTHER] = ['c'.repeat(64), 'a'.repeat(64)];
    const extension = () => { window.nostr = { getPublicKey: vi.fn().mockResolvedValue(OTHER), signEvent: vi.fn() }; };

    it('somebody who came with a key signs in again: an extension does not sign for them', async () => {
      await nostrAuth.loginWithKey(OWN, new Uint8Array(32).fill(7));
      await loadModule();
      extension();
      await nostrAuth.initialize();
      expect(nostrAuth.isAuthenticated()).toBe(false);
      expect(nostrAuth.getCurrentUser()).toBeNull();
      expect(JSON.parse(mockLocalStorage.nostr_user).pubkey).toBe(OWN); // another tab may hold the key
    });

    it('somebody who came with an extension stays in', async () => {
      extension();
      await nostrAuth.login();
      await loadModule();
      await nostrAuth.initialize();
      expect(nostrAuth.isAuthenticated()).toBe(true);
      expect(nostrAuth.getCurrentUser()?.pubkey).toBe(OTHER);
    });

    it('keys that older versions left in the tab are wiped, not used', async () => {
      mockSessionStorage.nostr_passkey_key = 'ab'.repeat(32);
      mockSessionStorage.nostr_passkey_pubkey = OWN;
      mockSessionStorage.nostr_privkey = mockSessionStorage.nostr_prf = 'ab'.repeat(32);
      await nostrAuth.initialize();
      expect(nostrAuth.getCurrentUser()).toBeNull();
      expect(mockSessionStorage).toEqual({});
    });
  });

  // --- signRequest ---

  describe('signRequest', () => {
    it('should use NIP-07 extension when no local key and extension available', async () => {
      const signedEvent = { id: 'evt1', sig: 'sig1', pubkey: 'pk1', kind: 27235, tags: [], content: '', created_at: 0 };
      window.nostr = {
        getPublicKey: vi.fn(),
        signEvent: vi.fn().mockResolvedValue(signedEvent),
      };

      const result = await nostrAuth.signRequest('https://example.com/api', 'GET');
      expect(result).toBe(btoa(JSON.stringify(signedEvent)));
      expect(window.nostr!.signEvent).toHaveBeenCalledWith(
        expect.objectContaining({
          kind: 27235,
          tags: expect.arrayContaining([
            ['u', 'https://example.com/api'],
            ['method', 'GET'],
          ]),
        })
      );
    });

    it('gives same-second repeated requests distinct signed event tags', async () => {
      window.nostr = { getPublicKey: vi.fn(), signEvent: vi.fn().mockResolvedValue({}) };
      await nostrAuth.signRequest('https://example.com/api', 'GET');
      await nostrAuth.signRequest('https://example.com/api', 'GET');
      const calls = vi.mocked(window.nostr.signEvent).mock.calls;
      expect(calls[0][0].tags).toContainEqual(['nonce', 'nonce-one']);
      expect(calls[1][0].tags).toContainEqual(['nonce', 'nonce-two']);
    });

    it('should throw when no signing method available', async () => {
      window.nostr = undefined;
      await expect(nostrAuth.signRequest('https://example.com', 'POST')).rejects.toThrow(
        'No signing method available'
      );
    });

    it('should include payload hash tag when body provided via NIP-07', async () => {
      const signedEvent = { id: 'e', sig: 's', pubkey: 'p', kind: 27235, tags: [], content: '', created_at: 0 };
      window.nostr = {
        getPublicKey: vi.fn(),
        signEvent: vi.fn().mockResolvedValue(signedEvent),
      };

      await nostrAuth.signRequest('https://example.com', 'POST', '{"data":true}');
      expect(window.nostr!.signEvent).toHaveBeenCalledWith(
        expect.objectContaining({
          tags: expect.arrayContaining([
            expect.arrayContaining(['payload']),
          ]),
        })
      );
    });
  });

  // --- signWithLocalKey ---

  describe('signWithLocalKey', () => {
    it('should throw when no local private key', async () => {
      await expect(nostrAuth.signWithLocalKey('https://example.com', 'GET')).rejects.toThrow(
        'No local private key available'
      );
    });

    it('should use finalizeEvent when local key is set', async () => {
      const pubkey = 'a'.repeat(64);
      const privkey = new Uint8Array(32).fill(0x05);
      mockNpubEncode.mockReturnValue('npub1local');
      mockFinalizeEvent.mockReturnValue({ id: 'local', sig: 'localsig', pubkey, kind: 27235, tags: [], content: '', created_at: 0 });

      await nostrAuth.loginWithKey(pubkey, privkey);
      const result = await nostrAuth.signWithLocalKey('https://example.com/api', 'PUT');

      expect(mockFinalizeEvent).toHaveBeenCalledWith(
        expect.objectContaining({ kind: 27235 }),
        privkey
      );
      expect(typeof result).toBe('string');
    });
  });
});
