import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: (e: unknown) => e,
}));
vi.mock('../../../utils/clientDebugState', () => ({
  debugState: { isEnabled: () => false, isDataDebugEnabled: () => false },
}));
vi.mock('../../settingsStore', () => ({
  useSettingsStore: { getState: () => ({ settings: {} }), subscribe: vi.fn(() => vi.fn()) },
  settingsStoreUtils: { getSectionPaths: () => [] },
}));
vi.mock('../../../features/graph/managers/graphDataManager', () => ({
  graphDataManager: { nodeIdMap: new Map(), isRestLoadInFlight: () => false, getGraphType: () => 'knowledge', updateNodePositions: vi.fn().mockResolvedValue(0) },
}));
const { signing } = vi.hoisted(() => ({
  signing: { devMode: true, prompts: false, sign: vi.fn<() => Promise<string[]>>().mockResolvedValue([]) },
}));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: { isDevMode: () => signing.devMode, mayPromptToSign: () => signing.prompts, getCurrentUser: () => null, followOtherTabs: () => false },
}));
vi.mock('../../../services/signedWebSocketProtocols', () => ({
  signedWebSocketProtocols: () => signing.sign(),
}));

import { useWebSocketStore } from '../index';

/** A socket driven by the test. Like a browser, a failure fires `error` and then `close`. */
class StubSocket extends EventTarget {
  static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
  static made: StubSocket[] = [];
  readyState = StubSocket.CONNECTING;
  binaryType = 'blob';
  onopen: ((e: Event) => void) | null = null;
  onclose: ((e: CloseEvent) => void) | null = null;
  onerror: ((e: Event) => void) | null = null;
  onmessage: ((e: MessageEvent) => void) | null = null;
  send = vi.fn();
  constructor(public url: string) { super(); StubSocket.made.push(this); }

  private fire(name: 'open' | 'error' | 'close', event: Event) {
    (this[`on${name}`] as ((e: Event) => void) | null)?.(event);
    this.dispatchEvent(event);
  }
  open() { this.readyState = StubSocket.OPEN; this.fire('open', new Event('open')); }
  end(code: number, wasClean: boolean) {
    this.readyState = StubSocket.CLOSED;
    this.fire('close', new CloseEvent('close', { code, wasClean }));
  }
  fail() { this.readyState = StubSocket.CLOSED; this.fire('error', new Event('error')); this.end(1006, false); }
  /** The browser delivers `close` later, never inside the call. */
  close(code = 1005) {
    if (this.readyState >= StubSocket.CLOSING) return;
    this.readyState = StubSocket.CLOSING;
    setTimeout(() => this.end(code, true), 0);
  }
}

const store = () => useWebSocketStore.getState();
const latest = () => StubSocket.made[StubSocket.made.length - 1];
const connect = () => { store().connect().catch(() => undefined); };
/** Let promise callbacks run without moving the clock. */
const settle = () => vi.advanceTimersByTimeAsync(0);

/** A V5 position chunk with one node. */
function positionChunk(): ArrayBuffer {
  const view = new DataView(new ArrayBuffer(9 + 52));
  view.setUint8(0, 5);
  view.setUint32(1, 1, true);
  view.setUint32(9, 7, true);
  return view.buffer as ArrayBuffer;
}

describe('reconnect', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', StubSocket);
    StubSocket.made = [];
    signing.devMode = true;
    signing.prompts = false;
    signing.sign.mockReset().mockResolvedValue([]);
  });
  afterEach(() => {
    store()._reset();
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('keeps exactly one retry pending through 50 failures, one increment each', async () => {
    connect();
    await settle();
    for (let failure = 1; failure <= 50; failure++) {
      expect(StubSocket.made).toHaveLength(failure);
      latest().fail();
      await settle();
      expect(vi.getTimerCount()).toBe(1);
      expect(store().reconnectAttempts).toBe(failure);
      expect(store().connectionState.status).toBe('reconnecting');
      await vi.advanceTimersByTimeAsync(30_000);
    }
  });

  it('retries after the server closes cleanly with 1001', async () => {
    connect();
    await settle();
    latest().open();
    latest().end(1001, true);
    expect(store().connectionState.status).toBe('reconnecting');
    await vi.advanceTimersByTimeAsync(30_000);
    expect(StubSocket.made).toHaveLength(2);
  });

  it('does not retry after close()', async () => {
    connect();
    await settle();
    latest().open();
    store().close();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(StubSocket.made).toHaveLength(1);
    expect(store().connectionState.status).toBe('disconnected');
  });

  it('close() cancels a retry that is already waiting', async () => {
    connect();
    await settle();
    latest().fail();
    await settle();
    store().close();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('schedules one retry when signing fails before a socket exists, and close() cancels it', async () => {
    signing.devMode = false;
    signing.sign.mockRejectedValue(new Error('signer locked'));
    connect();
    await settle();
    expect(StubSocket.made).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(1);
    expect(store().reconnectAttempts).toBe(1);
    store().close();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('opens no socket when close() lands while the upgrade is being signed', async () => {
    signing.devMode = false;
    let finish!: (p: string[]) => void;
    signing.sign.mockReturnValue(new Promise(r => { finish = r; }));
    connect();
    store().close();
    finish(['visionclaw']);
    await settle();
    expect(StubSocket.made).toHaveLength(0);
  });

  it('asks an extension to sign only once the server answers', async () => {
    signing.devMode = false;
    signing.prompts = true;
    const probe = vi.fn().mockResolvedValue({ status: 502 });
    vi.stubGlobal('fetch', probe);
    connect();
    await vi.advanceTimersByTimeAsync(3_600_000);
    expect(probe.mock.calls.length).toBeGreaterThan(100);
    expect(probe.mock.calls[0][0]).toBe(`${window.location.origin}/api/healthz`);
    expect(signing.sign).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(1);
    probe.mockRejectedValue(new TypeError('offline'));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(signing.sign).not.toHaveBeenCalled();
    // A server without the route still counts as up.
    probe.mockResolvedValue({ status: 404 });
    await vi.advanceTimersByTimeAsync(30_000);
    expect(signing.sign).toHaveBeenCalledTimes(1);
    expect(StubSocket.made).toHaveLength(1);
  });

  it('does not probe when nothing would prompt', async () => {
    signing.devMode = false;
    const probe = vi.fn();
    vi.stubGlobal('fetch', probe);
    connect();
    await settle();
    expect(probe).not.toHaveBeenCalled();
    expect(StubSocket.made).toHaveLength(1);
  });

  it('opens one socket for two callers that connect while signing', async () => {
    signing.devMode = false;
    connect();
    connect();
    await settle();
    expect(StubSocket.made).toHaveLength(1);
  });

  it('ignores the late close of a socket it replaced', async () => {
    connect();
    await settle();
    latest().open();
    store().setCustomBackendUrl('http://other.test');
    await settle();
    expect(StubSocket.made).toHaveLength(2);
    latest().open();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(StubSocket.made).toHaveLength(2);
    expect(store().isConnected).toBe(true);
  });

  it.each([
    ['the network returns', () => window.dispatchEvent(new Event('online'))],
    ['the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
  ])('retries at once when %s', async (_name, wake) => {
    connect();
    await settle();
    for (let i = 0; i < 6; i++) {
      latest().fail();
      await vi.advanceTimersByTimeAsync(30_000);
    }
    latest().fail();
    await settle();
    const before = StubSocket.made.length;
    wake();
    await settle();
    expect(StubSocket.made).toHaveLength(before + 1);
    expect(vi.getTimerCount()).toBe(0);
    expect(store().reconnectAttempts).toBe(0);
  });

  it('a wake event does not reopen a connection the user closed', async () => {
    connect();
    await settle();
    latest().open();
    store().close();
    window.dispatchEvent(new Event('online'));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(StubSocket.made).toHaveLength(1);
  });

  it('resets the counter on the first applied position frame, not on open', async () => {
    connect();
    await settle();
    latest().fail();
    await vi.advanceTimersByTimeAsync(30_000);
    latest().open();
    expect(store().reconnectAttempts).toBe(1);
    latest().onmessage?.(new MessageEvent('message', { data: positionChunk() }));
    await settle();
    expect(store().reconnectAttempts).toBe(0);
    expect(store().connectionState.reconnectAttempts).toBe(0);
  });

  it('knows when the server was last heard, which what we send does not change', async () => {
    connect();
    await settle();
    latest().open();
    const before = store().statistics.lastReceived;
    await vi.advanceTimersByTimeAsync(5000);
    store().sendMessage('hello');
    expect(store().statistics.lastReceived).toBe(before);
    latest().onmessage?.(new MessageEvent('message', { data: 'pong' }));
    expect(store().statistics.lastReceived).toBe(Date.now());
  });
});
