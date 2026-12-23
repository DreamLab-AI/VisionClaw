import { beforeEach, describe, expect, it, vi } from 'vitest';

/** Real store action, text handler and manager; only the worker and the network are stubbed. */
vi.mock('../../../features/graph/managers/graphWorkerProxy', () => ({
  graphWorkerProxy: { isReady: () => true, setGraphTopology: vi.fn(async () => undefined) },
}));
let finishRest: ((graph: unknown) => void) | null = null;
vi.mock('../../../features/graph/managers/dataManager/restClient', () => ({
  fetchGraphData: vi.fn(() => new Promise((resolve) => { finishRest = resolve; })),
  scheduleEmptyDataRetry: vi.fn(),
}));

import { graphDataManager } from '../../../features/graph/managers/graphDataManager';
import { useNodeFilterCountStore } from '../../../features/graph/explore/nodeFilterCountStore';
import { useSettingsStore } from '../../settingsStore';
import { useWebSocketStore } from '../index';
import { handleTextMessage } from '../textMessageHandler';

const graph = (n: number) => ({
  nodes: Array.from({ length: n }, (_, i) => ({ id: String(i), label: `n${i}`, position: { x: i + 1, y: 0, z: 0 } })),
  edges: [],
});
const receive = (m: Record<string, unknown>) =>
  handleTextMessage(m as never, (() => ({ forceReconnect: vi.fn() })) as never, vi.fn() as never, vi.fn() as never);
const load = (n: number) => receive({ type: 'initialGraphLoad', ...graph(n) });
const counts = (topologyRevision?: string) =>
  receive({ type: 'filter_update_success', data: { visible_nodes: 5, total_nodes: 9, topologyRevision } });

/** Send a filter_update and return its data. */
function filterUpdate(): Record<string, unknown> {
  const send = vi.fn();
  useWebSocketStore.setState({ isConnected: true, socket: { send } as unknown as WebSocket });
  useWebSocketStore.getState().sendFilterUpdate({ enabled: false });
  const frame = JSON.parse(send.mock.calls[0][0]);
  expect(frame.type).toBe('filter_update');
  return frame.data;
}

describe('topology revision', () => {
  beforeEach(async () => {
    useWebSocketStore.getState()._reset();
    // A refresh does nothing without filter settings.
    useSettingsStore.setState({ settings: { nodeFilter: { enabled: false } } as never });
    await graphDataManager.setGraphData(graph(0));
  });

  it('claims the graph just applied, beside the filter fields, and keeps it on counts alone', () => {
    load(5);
    counts('a');
    expect(filterUpdate()).toMatchObject({ enabled: false, topologyRevision: 'a' });
    counts('a');
    expect(graphDataManager.nodeIdMap.size).toBe(5);
    expect(useNodeFilterCountStore.getState().visible).toBe(5);
    expect(filterUpdate().topologyRevision).toBe('a');
  });

  it('claims nothing with an older server', () => {
    load(5);
    counts();
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
  });

  it('keeps its claim through counts nobody asked for', () => {
    load(5);
    counts('a');
    counts();
    expect(filterUpdate().topologyRevision).toBe('a');
  });

  it('claims nothing when the load the revision names was skipped as smaller', async () => {
    await graphDataManager.setGraphData(graph(10));
    load(5);
    counts('a');
    expect(graphDataManager.nodeIdMap.size).toBe(10);
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
  });

  it('a new graph it skipped ends the claim to the old one', () => {
    load(5);
    counts('a');
    load(4);
    counts('b');
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
  });

  it('a skipped connect-time load does not end the claim', () => {
    load(5);
    counts('a');
    load(3);
    counts('a');
    expect(filterUpdate().topologyRevision).toBe('a');
  });

  it.each([
    ['cleared', () => graphDataManager.setGraphData(graph(0))],
    ['refreshed', () => useWebSocketStore.getState().forceRefreshFilter()],
    ['added to', () => graphDataManager.mergeGraphData([{ id: '77', label: 'x', position: { x: 1, y: 1, z: 1 } }], [])],
    ['cut', () => graphDataManager.removeNode('1')],
  ])('claims nothing once the graph is %s', async (_, change) => {
    load(5);
    counts('a');
    useWebSocketStore.setState({ isConnected: true, socket: { send: vi.fn() } as unknown as WebSocket });
    await change();
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
  });

  it('claims nothing when a REST load replaced the graph, or is about to', async () => {
    load(5);
    counts('a');
    const rest = graphDataManager.fetchInitialData();
    await Promise.resolve();
    load(6);
    counts('b');
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
    finishRest!(graph(7));
    await rest;
    expect(filterUpdate()).not.toHaveProperty('topologyRevision');
  });
});
