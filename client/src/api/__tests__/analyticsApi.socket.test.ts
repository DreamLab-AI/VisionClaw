import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const auth = vi.hoisted(() => ({
  isAuthenticated: vi.fn(() => true),
  isDevMode: vi.fn(() => false),
  signRequest: vi.fn(async (_url: string, _method: string) => 'a+b/cA=='),
}));
vi.mock('../../services/nostrAuthService', () => ({ nostrAuth: auth }));

import { analyticsAPI } from '../analyticsApi';

class FakeSocket {
  static all: FakeSocket[] = [];
  sent: Array<{ messageType: string; data: Record<string, unknown> | null }> = [];
  onopen?: () => void;
  onclose?: () => void;
  onmessage?: (e: { data: string }) => void;
  constructor(public url: string, public protocols: string[]) {
    FakeSocket.all.push(this);
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close() {}
  /** A message as `AnalyticsWebSocketMessage` serialises it. */
  hears(messageType: string, data: unknown) {
    this.onmessage?.({ data: JSON.stringify({ messageType, data, timestamp: 1, clientId: 'c' }) });
  }
}

const progress = (taskId: string, status: string) => ({
  taskId,
  method: 'louvain',
  progress: 0.5,
  status,
  clustersFound: null,
  estimatedCompletion: null,
  error: null,
});

describe('the analytics socket', () => {
  beforeEach(() => {
    FakeSocket.all = [];
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeSocket);
    auth.signRequest.mockClear();
  });
  afterEach(() => {
    analyticsAPI.cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('opens the route the server has, signed', async () => {
    analyticsAPI.subscribeToTask('t1', () => {});
    analyticsAPI.subscribeToTask('t2', () => {});
    await vi.advanceTimersByTimeAsync(0);
    expect(FakeSocket.all).toHaveLength(1);
    const { host } = window.location;
    expect(FakeSocket.all[0].url).toBe(`ws://${host}/api/analytics/ws`);
    expect(FakeSocket.all[0].protocols).toEqual(['visionclaw', 'nostr.a-b_cA']);
    expect(auth.signRequest).toHaveBeenCalledWith(`http://${host}/api/analytics/ws`, 'GET');
  });

  it('asks for task progress in the words the server reads', async () => {
    analyticsAPI.subscribeToTask('t1', () => {});
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].onopen?.();
    const [preferences, now] = FakeSocket.all[0].sent;
    expect(preferences.messageType).toBe('updateSubscriptions');
    // Every field of `SubscriptionPreferences`: the server ignores a partial one.
    expect(Object.keys(preferences.data!).sort()).toEqual([
      'anomalyAlerts',
      'clusteringProgress',
      'gpuMetrics',
      'insightsUpdates',
      'performanceMonitoring',
      'updateIntervalMs',
    ]);
    expect(preferences.data!.clusteringProgress).toBe(true);
    expect(now.messageType).toBe('requestImmediateUpdate');
  });

  it('tells each subscriber about its own task', async () => {
    const heard = vi.fn();
    const stop = analyticsAPI.subscribeToTask('t1', heard);
    await vi.advanceTimersByTimeAsync(0);
    const [socket] = FakeSocket.all;
    socket.hears('connected', {});
    socket.hears('clusteringProgress', progress('t2', 'running'));
    socket.hears('clusteringProgress', progress('t1', 'failed'));
    expect(heard.mock.calls).toEqual([
      [{ task_id: 't1', status: 'failed', progress: 0.5, method: 'louvain', error: undefined }],
    ]);
    stop();
    socket.hears('clusteringProgress', progress('t1', 'completed'));
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it('opens nothing for a subscriber who has gone, and signs again to reconnect', async () => {
    analyticsAPI.subscribeToTask('t1', () => {})();
    await vi.advanceTimersByTimeAsync(0);
    expect(FakeSocket.all).toHaveLength(0);

    analyticsAPI.subscribeToTask('t1', () => {});
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].onclose?.();
    await vi.advanceTimersByTimeAsync(1000);
    expect(FakeSocket.all).toHaveLength(2);
    expect(auth.signRequest).toHaveBeenCalledTimes(3);
  });
});
