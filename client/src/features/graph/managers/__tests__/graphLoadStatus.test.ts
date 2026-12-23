import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: (e: unknown) => e,
}));
vi.mock('../graphWorkerProxy', () => ({
  graphWorkerProxy: { isReady: () => true, isInitRequested: () => true, setGraphTopology: vi.fn().mockResolvedValue(undefined) },
}));
const { get } = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { get } }));

import { graphDataManager } from '../graphDataManager';
import { useGraphLoadStatus, setGraphLoadStatus } from '../graphLoadStatus';

const graph = (n: number) => ({
  nodes: Array.from({ length: n }, (_, i) => ({ id: String(i), label: `n${i}`, position: { x: i, y: 0, z: 0 } })),
  edges: [],
});
const refusal = (status: number, error?: string) => Object.assign(new Error('refused'), { status, data: { error } });
const phase = () => useGraphLoadStatus.getState().status.phase;

describe('graph load status', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    get.mockReset();
    await graphDataManager.setGraphData({ nodes: [], edges: [] });
    setGraphLoadStatus({ phase: 'idle' });
  });
  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  /** Start a load and let its own attempts finish, without reaching the 5 s poll. */
  async function load(): Promise<unknown> {
    const outcome = graphDataManager.fetchInitialData().catch((e: unknown) => e);
    await vi.advanceTimersByTimeAsync(3000);
    return outcome;
  }

  it('goes from loading to ready', async () => {
    get.mockResolvedValue({ data: graph(2) });
    const loading = graphDataManager.fetchInitialData();
    expect(phase()).toBe('loading');
    await loading;
    expect(phase()).toBe('ready');
  });

  it('reports a graph with no nodes as empty', async () => {
    get.mockResolvedValue({ data: graph(0) });
    await load();
    expect(phase()).toBe('empty');
  });

  it('asks three times, not twelve, then reports why it failed', async () => {
    get.mockRejectedValue(refusal(500));
    await load();
    expect(get).toHaveBeenCalledTimes(3);
    expect(get.mock.calls[0][1]).toMatchObject({ retries: 0 });
    expect(useGraphLoadStatus.getState().status).toEqual({
      phase: 'failed', reason: 'The server answered with an error (HTTP 500).',
    });
  });

  it('waits for a server that is still loading, then shows its graph', async () => {
    get.mockRejectedValueOnce(refusal(503, 'graph_loading')).mockResolvedValue({ data: graph(3) });
    await load();
    expect(get).toHaveBeenCalledTimes(1);
    expect(phase()).toBe('server-loading');
    await vi.advanceTimersByTimeAsync(5000);
    expect(phase()).toBe('ready');
    expect(graphDataManager.nodeIdMap.size).toBe(3);
  });

  it('does not wait for a server whose stored graph failed to load', async () => {
    get.mockRejectedValue(refusal(503, 'graph_load_failed'));
    await load();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(get).toHaveBeenCalledTimes(1);
    expect(phase()).toBe('failed');
  });

  it('keeps a held socket graph when the REST load is refused', async () => {
    get.mockRejectedValue(refusal(500));
    const outcome = graphDataManager.fetchInitialData().catch((e: unknown) => e);
    await graphDataManager.offerServerGraphLoad(graph(4), { isFilterResponse: false });
    await vi.advanceTimersByTimeAsync(3000);
    await outcome;
    expect(graphDataManager.nodeIdMap.size).toBe(4);
    expect(phase()).toBe('ready');
  });

  it('a refused refetch leaves the graph on screen and reports nothing', async () => {
    await graphDataManager.setGraphData(graph(4));
    get.mockRejectedValue(refusal(500));
    await load();
    expect(graphDataManager.nodeIdMap.size).toBe(4);
    expect(phase()).toBe('ready');
  });

  it('a graph pushed over the socket clears a failure', async () => {
    get.mockRejectedValue(refusal(500));
    await load();
    await graphDataManager.offerServerGraphLoad(graph(4), { isFilterResponse: false });
    expect(phase()).toBe('ready');
  });

  it('takes the server\'s word over the socket only while there is no graph', async () => {
    graphDataManager.noteServerLoadState('graph_load_failed');
    expect(phase()).toBe('failed');
    await graphDataManager.setGraphData(graph(1));
    graphDataManager.noteServerLoadState('graph_load_failed');
    expect(phase()).toBe('ready');
  });
});
