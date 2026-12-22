import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const auth = vi.hoisted(() => ({
  isAuthenticated: vi.fn(() => true),
  isDevMode: vi.fn(() => false),
  signRequest: vi.fn(async () => 'a+b/cA=='),
  getDevSessionToken: vi.fn(() => 'dev-token'),
  getCurrentUser: vi.fn(() => ({ pubkey: 'ab'.repeat(32) })),
}));
vi.mock('../nostrAuthService', () => ({ nostrAuth: auth }));
vi.mock('../AudioOutputService', () => ({
  AudioOutputService: { getInstance: () => ({ stop: vi.fn(), queuePcm: vi.fn(), on: vi.fn() }) },
}));
vi.mock('../AudioInputService', () => ({
  AudioInputService: { getInstance: () => ({ on: vi.fn(), stopRecording: vi.fn() }) },
}));
vi.mock('../../store/settingsStore', () => ({ useSettingsStore: { getState: () => ({}) } }));

class FakeSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSED = 3;
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: string[] = [];
  onopen?: () => void;
  onmessage?: (e: { data: string }) => void;
  onclose?: (e: { code: number; reason: string }) => void;
  onerror?: (e: unknown) => void;
  constructor(public url: string, public protocols?: string[]) {
    FakeSocket.all.push(this);
  }
  addEventListener() {}
  removeEventListener() {}
  send(data: string) {
    this.sent.push(data);
  }
  close(code = 1000, reason = '') {
    if (this.readyState === 3) return;
    this.readyState = 3;
    this.onclose?.({ code, reason });
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  say(message: object) {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
}

const URL_ = 'wss://kg.example/ws/speech';
const tick = () => new Promise((r) => setTimeout(r, 0));

async function service() {
  vi.resetModules();
  const { VoiceWebSocketService } = await import('../VoiceWebSocketService');
  return VoiceWebSocketService.getInstance();
}

describe('voice socket sign-in', () => {
  beforeEach(() => {
    FakeSocket.all = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    auth.isAuthenticated.mockReturnValue(true);
    auth.isDevMode.mockReturnValue(false);
    auth.signRequest.mockClear();
  });
  afterEach(() => vi.unstubAllGlobals());

  it('signs the upgrade and is connected once the server confirms', async () => {
    const voice = await service();
    const connected = vi.fn();
    voice.on('connected', connected);
    let resolved = false;
    const done = voice.connect(URL_).then(() => { resolved = true; });
    await tick();

    const [socket] = FakeSocket.all;
    expect(socket.protocols).toEqual(['visionclaw', 'nostr.a-b_cA']);
    expect(auth.signRequest).toHaveBeenCalledWith('https://kg.example/ws/speech', 'GET');

    socket.open();
    await tick();
    expect(resolved).toBe(false);
    expect(connected).not.toHaveBeenCalled();
    expect(() => voice.sendVoiceCommand('status')).toThrow('Not connected');

    socket.say({ type: 'authenticate_success', pubkey: 'ab'.repeat(32) });
    await done;
    expect(connected).toHaveBeenCalledTimes(1);
    voice.sendVoiceCommand('status');
    expect(JSON.parse(socket.sent[0]).type).toBe('voice_command');
  });

  it('does not dial when nobody is signed in', async () => {
    auth.isAuthenticated.mockReturnValue(false);
    const voice = await service();
    await expect(voice.connect(URL_)).rejects.toThrow('Sign in');
    expect(FakeSocket.all).toHaveLength(0);
  });

  it('reports the reason when the server closes before sign-in', async () => {
    const voice = await service();
    const attempt = voice.connect(URL_);
    await tick();
    FakeSocket.all[0].open();
    FakeSocket.all[0].close(1000, 'sign in within 10 seconds');
    await expect(attempt).rejects.toThrow('sign in within 10 seconds');
  });

  it('opens one socket for overlapping calls, and none after disconnect', async () => {
    const voice = await service();
    void voice.connect(URL_).catch(() => {});
    void voice.connect(URL_).catch(() => {});
    await tick();
    expect(FakeSocket.all).toHaveLength(1);

    const other = await service();
    const attempt = other.connect(URL_);
    const cancelled = expect(attempt).rejects.toThrow('cancelled');
    await other.disconnect();
    await cancelled;
    expect(FakeSocket.all).toHaveLength(1);
  });

  it('sends the development token in a frame, with no signature', async () => {
    auth.isDevMode.mockReturnValue(true);
    const voice = await service();
    const done = voice.connect('ws://localhost:3001/ws/speech');
    await tick();
    FakeSocket.all[0].open();
    expect(JSON.parse(FakeSocket.all[0].sent[0])).toMatchObject({ type: 'authenticate', token: 'dev-token' });
    expect(auth.signRequest).not.toHaveBeenCalled();
    FakeSocket.all[0].say({ type: 'authenticate_success', pubkey: 'x' });
    await done;
  });
});
