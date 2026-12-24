/**
 * The graph held must be the server's after every reconnect and every change, and no number may stand
 * under another page's label in between. Real store, handler, manager and agent stores; the socket is
 * driven by the test, and only the worker, the REST call and the reasoned layer are stubbed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, renderHook, screen } from '@testing-library/react';

const rest = vi.hoisted(() => ({ fetch: vi.fn() }));
const signing = vi.hoisted(() => ({ prompts: false }));
vi.mock('../../../features/graph/managers/graphWorkerProxy', () => ({
  graphWorkerProxy: { isReady: () => true, setGraphTopology: vi.fn(async () => undefined), placeNodes: vi.fn(async () => undefined) },
}));
vi.mock('../../../features/graph/managers/dataManager/restClient', () => ({ fetchGraphData: rest.fetch, scheduleEmptyDataRetry: vi.fn() }));
vi.mock('../../../features/ontology/store/useInferredEdgesStore', () => ({ useInferredEdgesStore: { getState: () => ({ refresh: async () => undefined }) } }));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: {
    isDevMode: () => true, isAuthenticated: () => true, mayPromptToSign: () => signing.prompts,
    getCurrentUser: () => null, getSessionToken: () => null, onAuthStateChanged: () => () => undefined,
  },
}));

import { GraphStaleNotice } from '../../../components/GraphStaleNotice';
import { useAgentActivityStore } from '../../../features/bots/agentActivityStore';
import { useAgentRows } from '../../../features/bots/hooks/useAgentRows';
import { useForgetPages } from '../../../features/bots/useForgetPages';
import { unpinAll, usePinStore } from '../../../features/graph/pins/pinStore';
import { graphDataManager } from '../../../features/graph/managers/graphDataManager';
import { useAgentTargetStore } from '../../agentTargetStore';
import { useSettingsStore } from '../../settingsStore';
import { useTransientBeamStore } from '../../transientBeamStore';
import { dispatchAgentActions } from '../agentActionDispatch';
import { graphInDoubt } from '../graphDoubt';
import { NAME_WAIT_MS } from '../graphReload';
import { useWebSocketStore } from '../index';

class StubSocket extends EventTarget {
  static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
  static last: StubSocket;
  readyState = StubSocket.CONNECTING;
  onopen: ((e: Event) => void) | null = null;
  onclose: ((e: CloseEvent) => void) | null = null;
  onmessage: ((e: MessageEvent) => void) | null = null;
  send = vi.fn((frame: string) => { if (frame === 'ping') setTimeout(() => this.onmessage?.({ data: 'pong' } as MessageEvent), 1); });
  constructor() { super(); StubSocket.last = this; }
  open() { this.readyState = StubSocket.OPEN; this.onopen?.(new Event('open')); this.dispatchEvent(new Event('open')); }
  close() { this.end(); }
  end() {
    if (this.readyState === StubSocket.CLOSED) return;
    this.readyState = StubSocket.CLOSED;
    const event = new CloseEvent('close', { code: 1006 });
    this.onclose?.(event); this.dispatchEvent(event);
  }
}

type Pages = Record<number, string>;
const graphOf = (pages: Pages) => ({
  nodes: Object.entries(pages).map(([id, page]) => ({ id, metadataId: page, label: page, position: { x: 1, y: 1, z: 1 } })), edges: [],
});
const wire = (pages: Pages) => ({
  type: 'initialGraphLoad', edges: [], nodes: Object.entries(pages).map(([id, page]) => ({ id: Number(id), metadata_id: page, label: page, x: 1, y: 1, z: 1 })),
});
const tick = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const say = async (message: object) => { StubSocket.last.onmessage?.({ data: JSON.stringify(message) } as MessageEvent); await tick(); };
const counts = (topologyRevision?: string) => say({ type: 'filter_update_success', data: { visible_nodes: 1, total_nodes: 1, topologyRevision } });
const signal = () => say({ type: 'graphUpdated', revision: 1, reason: 'nodes_added' });
const drop = async () => { StubSocket.last.end(); await tick(); };
/** Open the socket (again), without any word from the server yet. */
const open = async () => { useWebSocketStore.getState().connect().catch(() => undefined); await tick(); StubSocket.last.open(); await tick(); };
const claimed = () => {
  const frames = StubSocket.last.send.mock.calls.filter(([f]) => f !== 'ping').map(([f]) => JSON.parse(f)).filter((f) => f.type === 'filter_update');
  return frames.at(-1)?.data.topologyRevision;
};
const held = () => Object.fromEntries((graphDataManager.getLastGraphData()?.nodes ?? []).map((n) => [n.id, n.label]));

const AGENT = 0x82000005;
const action = (targetNodeId: number, payload: object, id = AGENT) => ({
  sourceAgentId: id, targetNodeId, actionType: 0, timestamp: 1, durationMs: 1000, payload: new TextEncoder().encode(JSON.stringify(payload)),
});
const acts = (...events: ReturnType<typeof action>[]) => act(() => dispatchAgentActions(events));
const lines = () => useAgentActivityStore.getState().entries.map((e) => [e.targetNodeId, e.intent]);
const target = () => useAgentTargetStore.getState().targets.get(AGENT);

const A = { 1: 'a', 2: 'b', 3: 'c' };
/** Page a has gone and c has taken its number. */
const RENUMBERED = { 1: 'c', 2: 'b' };
const LONGEST_SPREAD = 3000;

describe('graph reload', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', StubSocket);
    signing.prompts = false;
    rest.fetch.mockReset().mockImplementation(async () => graphOf(A));
    useSettingsStore.setState({ settings: { nodeFilter: { enabled: false } } as never });
    useAgentActivityStore.getState().clear();
    useAgentTargetStore.getState().clear();
    useTransientBeamStore.getState().clear();
    graphDataManager.setGraphTypeFilter(null);
    await graphDataManager.setGraphData({ nodes: [], edges: [] });
    renderHook(() => useForgetPages());
    // A page that has started: the graph from REST, then the socket, then the server's answer.
    await graphDataManager.fetchInitialData();
    await open();
    await say(wire(A));
    await counts('r1');
    rest.fetch.mockClear();
  });
  afterEach(() => {
    cleanup();
    useWebSocketStore.getState()._reset();
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  describe('after a reconnect', () => {
    it('loads nothing when the server names the graph held', async () => {
      acts(action(1, { intent: 'reading a' }));
      await drop();
      await open();
      expect(claimed()).toBe('r1');
      expect(graphInDoubt()).toBe(true);
      await counts('r1');
      expect(graphInDoubt()).toBe(false);
      await tick(60_000);
      expect(rest.fetch).not.toHaveBeenCalled();
      expect(lines()).toEqual([[1, 'reading a']]);
    });

    it('loads a graph that has shrunk meanwhile, once and after a pause that differs', async () => {
      await drop();
      await open();
      await say(wire(RENUMBERED));
      await counts('r2');
      expect(rest.fetch).not.toHaveBeenCalled();
      expect(held()).toEqual(A);
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await tick(LONGEST_SPREAD);
      expect(held()).toEqual(RENUMBERED);
      await tick(60_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(graphInDoubt()).toBe(false);
    });

    it('takes a larger graph from the socket and loads nothing', async () => {
      const more = { ...A, 4: 'd' };
      await drop();
      await open();
      await say(wire(more));
      await counts('r2');
      await tick(60_000);
      expect(held()).toEqual(more);
      expect(rest.fetch).not.toHaveBeenCalled();
    });

    it('loads once when an older server never names its graph', async () => {
      await drop();
      await open();
      await counts();
      await tick(NAME_WAIT_MS + 60_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(graphInDoubt()).toBe(false);
    });

    it('loads when the server cannot read its graph', async () => {
      await drop();
      await open();
      await say({ type: 'filter_update_error', data: { error: 'busy' } });
      await tick(LONGEST_SPREAD);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
    });

    it('does not load for a socket that opens and closes at once, until one stays', async () => {
      await drop();
      for (let i = 0; i < 4; i++) { await open(); await drop(); }
      await tick(500);
      expect(rest.fetch).not.toHaveBeenCalled();
      await open();
      await counts('r2');
      await tick(LONGEST_SPREAD);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
    });

    it('loads again when the connection was lost during a load', async () => {
      let finish: (g: unknown) => void = () => undefined;
      rest.fetch.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
      await signal();
      await tick(750);
      await drop();
      await open();
      finish(graphOf(A)); // read before the connection was lost
      await tick();
      expect(graphInDoubt()).toBe(true);
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await counts('r3');
      await tick(LONGEST_SPREAD);
      expect(held()).toEqual(RENUMBERED);
      expect(graphInDoubt()).toBe(false);
    });

    it('keeps the population chosen, which the socket does not know', async () => {
      graphDataManager.setGraphTypeFilter('knowledge');
      rest.fetch.mockImplementation(async () => graphOf({ 1: 'a' }));
      await graphDataManager.fetchInitialData();
      await drop();
      await open();
      await say(wire(A));
      await counts('r1');
      expect(held()).toEqual({ 1: 'a' });
      await tick(LONGEST_SPREAD);
      expect(rest.fetch).toHaveBeenLastCalledWith('knowledge', 'knowledge', true, null, false);
      expect(held()).toEqual({ 1: 'a' });
    });

    it('keeps the pins, by page, also of a page missing from the new graph', async () => {
      usePinStore.setState({ pinned: new Set(['a', 'c']), pending: new Map() });
      await drop();
      await open();
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await counts('r2');
      await tick(LONGEST_SPREAD);
      expect(held()).toEqual(RENUMBERED);
      expect([...usePinStore.getState().pinned].sort()).toEqual(['a', 'c']);
      StubSocket.last.send.mockClear();
      useWebSocketStore.setState({ isServerReady: true });
      act(() => unpinAll());
      const sent = StubSocket.last.send.mock.calls.filter(([f]) => f !== 'ping').map(([f]) => JSON.parse(f)).filter((f) => f.type === 'nodeUnpin');
      // c is number 1 now. Whether a, which is missing, is named too is the pin store's matter.
      expect(sent.map((f) => f.data.nodeId)).toContain(1);
    });

    it('drops the words when the server names another graph than before, as if it had signalled', async () => {
      acts(action(1, { intent: 'reading a' }));
      await drop();
      await open();
      await say(wire(A)); // same pages, but it may have gone away and come back
      await counts('r2');
      expect(lines()).toEqual([]);
    });
  });

  describe('agents while the graph is in doubt', () => {
    it('holds back what is said after the signal until the load is in', async () => {
      acts(action(1, { intent: 'about a' }));
      await signal();
      expect(lines()).toEqual([]);
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      acts(action(1, { intent: 'about c' }));
      expect(lines()).toEqual([]);
      expect(useAgentTargetStore.getState().seenAt.has(AGENT)).toBe(true);
      await tick(750);
      expect(held()).toEqual(RENUMBERED);
      expect(lines()).toEqual([[1, 'about c']]);
      expect(target()).toBe(1);
      expect(useTransientBeamStore.getState().beams).toHaveLength(2);
    });

    it('holds back what comes between the reopening and the server naming its graph', async () => {
      await drop();
      await open();
      acts(action(1, { intent: 'about c' }));
      expect(lines()).toEqual([]);
      await counts('r1');
      expect(lines()).toEqual([[1, 'about c']]);
    });

    it('drops what it held when the graph changes once more: the numbers are from the one between', async () => {
      await signal();
      acts(action(1, { intent: 'from between' }));
      await signal();
      acts(action(2, { intent: 'after' }));
      await tick(750);
      expect(lines()).toEqual([[2, 'after']]);
    });

    it('forgets the work node of a silent blocked agent with a renumbering, and takes the next', async () => {
      const { result } = renderHook(() => useAgentRows());
      const row = () => result.current.find((r) => r.wireId === AGENT)!;
      acts(action(1, { state: 'working', blocked: true }));
      await tick(300);
      expect(row()).toMatchObject({ stateText: 'blocked', targetNodeId: 1 });
      await signal();
      expect(row()).toMatchObject({ stateText: 'blocked', targetNodeId: undefined });
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await tick(1000);
      expect(row()).toMatchObject({ stateText: 'blocked', targetNodeId: undefined });
      acts(action(2, { state: 'working', blocked: true }));
      await tick(300);
      expect(row().targetNodeId).toBe(2);
    });

    it('keeps the work node when the load brings the same pages', async () => {
      acts(action(1, { state: 'working', blocked: true }));
      await signal();
      await tick(750);
      expect(target()).toBe(1);
    });

    it('does not bring back an agent that retired meanwhile', async () => {
      await signal();
      acts(action(1, { intent: 'x' }));
      acts(action(1, { state: 'retired' }));
      await tick(750);
      expect(target()).toBeUndefined();
      expect(useAgentTargetStore.getState().seenAt.has(AGENT)).toBe(false);
    });
  });

  describe('a load that fails', () => {
    const fail = () => rest.fetch.mockImplementation(async () => { throw new Error('502'); });

    it('is tried again with growing pauses, says so, and ends when one succeeds', async () => {
      vi.spyOn(Math, 'random').mockReturnValue(1);
      fail();
      render(<GraphStaleNotice />);
      await signal();
      acts(action(1, { intent: 'held' }));
      expect(screen.queryByRole('status')).toBeNull();
      const at: number[] = [];
      for (let s = 0; s < 130; s++) {
        const before = rest.fetch.mock.calls.length;
        await tick(500);
        if (rest.fetch.mock.calls.length > before) at.push(s / 2);
      }
      const pauses = at.slice(1).map((t, i) => t - at[i]);
      expect(pauses.slice(0, 5)).toEqual([2, 4, 8, 16, 30]);
      expect(screen.getByRole('status')).toHaveTextContent('may be out of date');
      expect(screen.getByRole('status')).toHaveTextContent('keeps trying');
      expect(lines()).toEqual([]);

      rest.fetch.mockImplementation(async () => graphOf(A));
      await tick(30_000);
      expect(screen.queryByRole('status')).toBeNull();
      expect(lines()).toEqual([[1, 'held']]);
      // It was a moment ago: no beam pretends that it is happening now.
      expect(useTransientBeamStore.getState().beams).toHaveLength(0);
      const calls = rest.fetch.mock.calls.length;
      await tick(120_000);
      expect(rest.fetch).toHaveBeenCalledTimes(calls);
    });

    it('is tried at once when the user asks', async () => {
      fail();
      render(<GraphStaleNotice />);
      await signal();
      await tick(750);
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      act(() => screen.getByRole('button', { name: 'Load now' }).click());
      await tick();
      expect(held()).toEqual(RENUMBERED);
      expect(screen.queryByRole('status')).toBeNull();
    });

    it('is left to the user when each attempt would open the signer', async () => {
      signing.prompts = true;
      fail();
      render(<GraphStaleNotice />);
      await signal();
      await tick(120_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('status')).not.toHaveTextContent('keeps trying');
    });

    it('is settled by any other load that succeeds', async () => {
      fail();
      await signal();
      await tick(750);
      rest.fetch.mockReset().mockImplementation(async () => graphOf(A));
      await act(async () => { await graphDataManager.fetchInitialData(); });
      expect(graphInDoubt()).toBe(false);
      await tick(60_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
    });
  });
});

describe('the page starting', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', StubSocket);
    useSettingsStore.setState({ settings: { nodeFilter: { enabled: false } } as never });
    await graphDataManager.setGraphData({ nodes: [], edges: [] });
    rest.fetch.mockReset();
  });
  afterEach(() => {
    useWebSocketStore.getState()._reset();
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('loads once: the socket opens during the first load', async () => {
    let finish: (g: unknown) => void = () => undefined;
    rest.fetch.mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
    const first = graphDataManager.fetchInitialData();
    await open();
    await say(wire({ 1: 'a' })); // the capped load
    await say(wire(A));
    await counts('r1');
    finish(graphOf(A));
    await first;
    await tick(60_000);
    expect(rest.fetch).toHaveBeenCalledTimes(1);
    expect(graphInDoubt()).toBe(false);
  });
});
