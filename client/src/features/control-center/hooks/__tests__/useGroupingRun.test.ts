import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

const post = vi.hoisted(() => vi.fn());
const get = vi.hoisted(() => vi.fn());
vi.mock('../../../../services/api/UnifiedApiClient', async (original) => ({
  ...(await original<typeof import('../../../../services/api/UnifiedApiClient')>()),
  unifiedApiClient: { post, get },
}));

import { endSession } from '../../../../services/session';
import { runGrouping, useGroupingRun } from '../useGroupingRun';

const envelope = (data: unknown) => ({ data: { success: true, data } });
const httpError = (status: number, error?: string) => Object.assign(new Error('http'), { status, data: { error } });

async function runToEnd(method = 'communities') {
  const done = runGrouping(method, { resolution: 1 });
  await vi.runAllTimersAsync();
  return done;
}

beforeEach(() => {
  vi.useFakeTimers();
  post.mockReset().mockResolvedValue(envelope({ success: true, taskId: 'task-1' }));
  get.mockReset();
  useGroupingRun.setState({ phase: 'idle', method: null, taskId: null, message: null });
});
afterEach(() => vi.useRealTimers());

describe('runGrouping', () => {
  it('keeps the task id, polls it, and reports completion only when the server does', async () => {
    get.mockResolvedValueOnce(envelope({ status: 'running' })).mockResolvedValueOnce(envelope({ status: 'completed' }));
    const done = runGrouping('kmeans', { numClusters: 6 });
    await vi.advanceTimersByTimeAsync(1000);
    expect(useGroupingRun.getState()).toMatchObject({ phase: 'running', taskId: 'task-1', method: 'kmeans' });
    await vi.runAllTimersAsync();
    expect(await done).toEqual({ ok: true, message: 'Grouping finished (kmeans)' });
    expect(get).toHaveBeenCalledWith('/analytics/clustering/status?task_id=task-1', { retries: 0 });
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("shows the server's reason when the task fails", async () => {
    get.mockResolvedValue(envelope({ status: 'failed', error: 'GPU compute not available' }));
    expect(await runToEnd()).toEqual({ ok: false, message: 'Grouping failed: GPU compute not available' });
    expect(useGroupingRun.getState().phase).toBe('failed');
  });

  it('says when the caller must sign in, or the reply cannot be followed', async () => {
    post.mockRejectedValueOnce(httpError(401));
    expect((await runToEnd()).message).toMatch(/Sign in/);
    post.mockResolvedValueOnce({ data: {} });
    expect((await runToEnd()).message).toMatch(/no task id/);
    expect(get).not.toHaveBeenCalled();
  });

  it('fails at once on a forgotten task, and after three lost polls', async () => {
    get.mockRejectedValueOnce(httpError(404));
    expect((await runToEnd()).message).toMatch(/no longer knows this run/);
    get.mockReset().mockRejectedValue(new Error('network'));
    expect((await runToEnd()).message).toMatch(/Lost contact/);
    expect(get).toHaveBeenCalledTimes(3);
  });

  it('stops asking, and writes nothing, once the person has changed', async () => {
    get.mockResolvedValue(envelope({ status: 'completed' }));
    const done = runGrouping('communities', { resolution: 1 });
    await vi.advanceTimersByTimeAsync(500);
    endSession();
    useGroupingRun.setState(useGroupingRun.getInitialState(), true); // as app/endSession.ts does
    await vi.runAllTimersAsync();
    expect((await done).ok).toBe(false);
    expect(get).not.toHaveBeenCalled();
    expect(useGroupingRun.getState().phase).toBe('idle');
  });

  it('refuses a second run while one is in progress', async () => {
    get.mockResolvedValue(envelope({ status: 'completed' }));
    const first = runGrouping('communities', { resolution: 1 });
    expect((await runGrouping('kmeans', { numClusters: 6 })).ok).toBe(false);
    await vi.runAllTimersAsync();
    expect((await first).ok).toBe(true);
    expect(post).toHaveBeenCalledTimes(1);
  });
});
