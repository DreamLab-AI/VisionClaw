import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const auth = vi.hoisted(() => ({
  isAuthenticated: vi.fn(() => true),
  isDevMode: vi.fn(() => false),
  signRequest: vi.fn(async (_url: string, _method: string) => 'a+b/cA=='),
}));
vi.mock('../../nostrAuthService', () => ({ nostrAuth: auth }));

class FakeSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSED = 3;
  static all: FakeSocket[] = [];
  readyState = 0;
  onopen?: () => void;
  onclose?: (e: { code: number; reason: string }) => void;
  onmessage?: (e: { data: string }) => void;
  sent: string[] = [];
  send(text: string) {
    this.sent.push(text);
  }
  constructor(public url: string, public protocols?: string[]) {
    FakeSocket.all.push(this);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {
    this.readyState = 3;
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  drop() {
    this.readyState = 3;
    this.onclose?.({ code: 1006, reason: '' });
  }
}

const URL_ = 'wss://kg.example/solid/.notifications';

async function manager() {
  vi.resetModules();
  const { PodNotificationManager } = await import('../podNotifications');
  return new PodNotificationManager();
}

describe('pod notification sign-in', () => {
  beforeEach(() => {
    FakeSocket.all = [];
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.stubEnv('VITE_JSS_WS_URL', URL_);
    auth.isAuthenticated.mockReturnValue(true);
    auth.isDevMode.mockReturnValue(false);
    auth.signRequest.mockReset();
    auth.signRequest.mockResolvedValue('a+b/cA==');
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it('signs the upgrade', async () => {
    await (await manager()).connect();
    expect(auth.signRequest).toHaveBeenCalledWith('https://kg.example/solid/.notifications', 'GET');
    expect(FakeSocket.all).toHaveLength(1);
    expect(FakeSocket.all[0].url).toBe(URL_);
    expect(FakeSocket.all[0].protocols).toEqual(['visionclaw', 'nostr.a-b_cA']);
  });

  it('signs again for each reconnection', async () => {
    const pods = await manager();
    await pods.connect();
    FakeSocket.all[0].open();
    auth.signRequest.mockResolvedValue('bmV3');
    FakeSocket.all[0].drop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(FakeSocket.all).toHaveLength(2);
    expect(FakeSocket.all[1].protocols).toEqual(['visionclaw', 'nostr.bmV3']);
  });

  it('opens nothing for a visitor who has not signed in', async () => {
    auth.isAuthenticated.mockReturnValue(false);
    await (await manager()).connect();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(auth.signRequest).not.toHaveBeenCalled();
    expect(FakeSocket.all).toHaveLength(0);
  });

  it('does not ask again when the signature is refused', async () => {
    auth.signRequest.mockRejectedValue(new Error('refused'));
    await (await manager()).connect();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(auth.signRequest).toHaveBeenCalledTimes(1);
    expect(FakeSocket.all).toHaveLength(0);
  });

  it('opens one socket for overlapping calls', async () => {
    const pods = await manager();
    await Promise.all([pods.connect(), pods.connect()]);
    expect(auth.signRequest).toHaveBeenCalledTimes(1);
    expect(FakeSocket.all).toHaveLength(1);
  });

  it('opens nothing when disconnected while signing', async () => {
    const pods = await manager();
    let sign = (_token: string) => {};
    auth.signRequest.mockReturnValue(new Promise((resolve) => (sign = resolve)));
    const attempt = pods.connect();
    pods.disconnect();
    sign('a+b/cA==');
    await attempt;
    expect(FakeSocket.all).toHaveLength(0);
  });

  it('speaks solid-0.1 with the server', async () => {
    const pods = await manager();
    const heard: unknown[] = [];
    pods.onLifecycle((e) => heard.push(e));
    const changed = vi.fn();
    pods.subscribe('/api/solid/npub1a/notes/', changed);
    await pods.connect();
    const [socket] = FakeSocket.all;
    socket.open();
    for (const line of [
      'protocol solid-0.1',
      'ack /api/solid/npub1a/notes/',
      'pub /api/solid/npub1a/notes/',
      'err /api/solid/npub1b/ forbidden',
    ]) {
      socket.onmessage?.({ data: line });
    }
    expect(socket.sent).toEqual(['sub /api/solid/npub1a/notes/']);
    expect(changed.mock.calls.map(([n]) => n.type)).toEqual(['ack', 'pub']);
    expect(heard).toContainEqual({
      type: 'server-error',
      message: '/api/solid/npub1b/ forbidden',
    });
  });
});
