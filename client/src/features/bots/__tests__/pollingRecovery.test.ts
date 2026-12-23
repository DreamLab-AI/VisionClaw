// agents-3: polling survives an outage with one timer, and recovers by itself.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const api = vi.hoisted(() => ({ getData: vi.fn() }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));

import { AgentPollingService } from '../services/AgentPollingService';

const ok = { nodes: [], edges: [] };
const fresh = () => new (AgentPollingService as unknown as new () => AgentPollingService)();

describe('agent polling recovery', () => {
  beforeEach(() => { vi.useFakeTimers(); api.getData.mockReset(); });
  afterEach(() => { vi.useRealTimers(); });

  it('keeps one pending timer through errors and a recovery', async () => {
    api.getData.mockRejectedValueOnce(new Error('down')).mockRejectedValueOnce(new Error('down')).mockResolvedValue(ok);
    const service = fresh();
    service.start();
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(1);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(vi.getTimerCount()).toBe(1);
    await vi.advanceTimersByTimeAsync(4_000);
    expect(api.getData).toHaveBeenCalledTimes(3);
    expect(vi.getTimerCount()).toBe(1);
    expect(service.getStatus().retryCount).toBe(0);
    service.stop();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('never gives up: backoff is capped at a minute and data flows again', async () => {
    api.getData.mockRejectedValue(new Error('down'));
    const service = fresh();
    const seen = vi.fn();
    service.subscribe(seen, vi.fn());
    service.start();
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(service.getStatus().isPolling).toBe(true);
    const calls = api.getData.mock.calls.length;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(api.getData.mock.calls.length).toBe(calls + 1);
    api.getData.mockResolvedValue(ok);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(seen).toHaveBeenCalled();
    service.stop();
  });

  it('does not fork a second loop when pollNow overlaps a poll in flight', async () => {
    api.getData.mockResolvedValue(ok);
    const service = fresh();
    service.start();
    void service.pollNow();
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(1);
    service.stop();
  });
});
