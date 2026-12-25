/**
 * The graph held must be the server's after every reconnect and every change, and no number may stand
 * under another page's label in between. Real store, handler, manager and agent stores; the socket is
 * driven by the test, and only the worker, the REST call and the reasoned layer are stubbed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, renderHook, screen } from '@testing-library/react';

const rest = vi.hoisted(() => ({ fetch: vi.fn() }));
const signing = vi.hoisted(() => ({ prompts: false }));
const inferred = vi.hoisted(() => ({ refresh: vi.fn(async () => undefined) }));
vi.mock('../../../features/graph/managers/graphWorkerProxy', () => ({
  graphWorkerProxy: { isReady: () => true, setGraphTopology: vi.fn(async () => undefined), placeNodes: vi.fn(async () => undefined) },
}));
vi.mock('../../../features/graph/managers/dataManager/restClient', () => ({ fetchGraphData: rest.fetch, scheduleEmptyDataRetry: vi.fn() }));
vi.mock('../../../features/ontology/store/useInferredEdgesStore', () => ({ useInferredEdgesStore: { getState: () => ({ refresh: inferred.refresh }) } }));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: {
    isDevMode: () => true, isAuthenticated: () => true, mayPromptToSign: () => signing.prompts,
    getCurrentUser: () => null, getSessionToken: () => null, onAuthStateChanged: () => () => undefined,
    followOtherTabs: () => false,
  },
}));

import { GraphStaleNotice } from '../../../components/GraphStaleNotice';
import { useAgentActivityStore } from '../../../features/bots/agentActivityStore';
import { useAgentRows } from '../../../features/bots/hooks/useAgentRows';
import { useForgetPages } from '../../../features/bots/useForgetPages';
import { setSharedNodeIdToIndexMap, setSharedNodePositions } from '../../../features/graph/contexts/NodePositionContext';
import { pinNode, unpinAll, usePinStore } from '../../../features/graph/pins/pinStore';
import { graphDataManager } from '../../../features/graph/managers/graphDataManager';
import { usePopulationStore } from '../../../features/ontology/store/usePopulationStore';
import { useAgentTargetStore } from '../../agentTargetStore';
import { useSettingsStore } from '../../settingsStore';
import { useTransientBeamStore } from '../../transientBeamStore';
import { dispatchAgentActions } from '../agentActionDispatch';
import { graphInDoubt, useGraphDoubt } from '../graphDoubt';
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
      // c is number 1 now; a is missing, so only its name tells the server which pin is meant.
      expect(sent.map((f) => f.data).sort((x, y) => x.nodeId - y.nodeId))
        .toEqual([{ nodeId: 1, metadataId: 'c' }, { nodeId: 0xffff_ffff, metadataId: 'a' }]);
    });

    it('names the page of a pin made before the graph is in again, when its number may be old', async () => {
      setSharedNodeIdToIndexMap(new Map([['3', 0]]));
      setSharedNodePositions(new Float32Array([1, 2, 3]));
      await drop();
      await open();
      useWebSocketStore.setState({ isServerReady: true });
      expect(graphInDoubt()).toBe(true);
      act(() => pinNode('3'));
      const sent = StubSocket.last.send.mock.calls.filter(([f]) => f !== 'ping').map(([f]) => JSON.parse(f)).filter((f) => f.type === 'nodePin');
      expect(sent.map((f) => f.data)).toEqual([{ nodeId: 3, metadataId: 'c', position: { x: 1, y: 2, z: 3 } }]);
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

  describe('review: order of events', () => {
    it('asks for removal on the server again after its own load', async () => {
      useSettingsStore.setState({ settings: { nodeFilter: { enabled: true, serverRemove: true, filterByQuality: true, qualityThreshold: 0.5 } } as never });
      await signal();
      StubSocket.last.send.mockClear();
      useWebSocketStore.setState({ isServerReady: true });
      await tick(750);
      await tick();
      const sent = StubSocket.last.send.mock.calls.map(([f]) => f).filter((f) => f !== 'ping').map((f) => JSON.parse(f));
      expect(sent.filter((f) => f.type === 'filter_update')).toHaveLength(1);
    });

    it('leaves a lost connection to the connection warning', async () => {
      rest.fetch.mockImplementation(async () => { throw new Error('502'); });
      render(<GraphStaleNotice />);
      await signal();
      await tick(750);
      expect(screen.getByRole('status')).toHaveTextContent('may be out of date');
      await drop();
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
    });

    /** A REST answer the test gives when it likes. */
    const pending = () => {
      let finish: (g: unknown) => void = () => undefined;
      rest.fetch.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
      return (pages: Pages) => { finish(graphOf(pages)); return tick(); };
    };

    it('loads again for a second change signalled during a load', async () => {
      const finish = pending();
      await signal();
      await tick(750);
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await signal();
      await tick(750);
      await finish(A);
      await tick();
      expect(rest.fetch).toHaveBeenCalledTimes(2);
      expect(held()).toEqual(RENUMBERED);
      expect(graphInDoubt()).toBe(false);
    });

    it('stays in doubt when the connection went during a load and has not come back', async () => {
      const finish = pending();
      await signal();
      await tick(750);
      await drop();
      await finish(A);
      expect(graphInDoubt()).toBe(true);
    });

    it('refreshes the reasoned layer for a change missed offline, also after an earlier signal', async () => {
      const events: unknown[] = [];
      useWebSocketStore.getState().on('graphUpdated', (e) => events.push(e));
      await signal();
      await tick(750);
      inferred.refresh.mockClear(); events.length = 0;
      await drop();
      await open();
      await say(wire({ 1: 'c', 2: 'b', 3: 'd' }));
      await counts('r9');
      await tick(60_000);
      expect(inferred.refresh).toHaveBeenCalled();
      expect(events).toHaveLength(1);
    });

    it('does not let the late answer of an older load replace a newer graph', async () => {
      const finish = pending();
      const older = graphDataManager.fetchInitialData();
      await tick();
      rest.fetch.mockImplementation(async () => graphOf(RENUMBERED));
      await signal();
      await tick(750);
      expect(held()).toEqual(RENUMBERED);
      await finish(A);
      await act(async () => { await older; });
      expect(held()).toEqual(RENUMBERED);
    });

    it('does not poll a loading server when each request would open the signer', async () => {
      rest.fetch.mockImplementation(async () => { signing.prompts = true; throw Object.assign(new Error('503'), { status: 503, data: { error: 'graph_loading' } }); });
      await signal();
      await tick(120_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
    });
  });

  describe('loads that pass each other', () => {
    /** REST answers the test gives when it likes, in the order they were asked for. */
    const queue = () => {
      const asked: Array<(pages: Pages) => Promise<void>> = [];
      rest.fetch.mockImplementation(() => new Promise((resolve) => { asked.push((pages) => { resolve(graphOf(pages)); return tick(); }); }));
      return asked;
    };

    it('keeps the population chosen last when the answer for the whole graph comes after it', async () => {
      const asked = queue();
      const whole = graphDataManager.fetchInitialData();
      const chosen = usePopulationStore.getState().setPopulation('knowledge');
      await tick();
      await asked[1]({ 1: 'a' });
      await asked[0](A);
      await act(async () => { await Promise.all([whole, chosen]); });
      expect(held()).toEqual({ 1: 'a' });
      usePopulationStore.setState({ population: 'all' });
    });

    it('leaves out a filtered graph from the socket that is older than the REST answer applied', async () => {
      const asked = queue();
      const first = graphDataManager.fetchInitialData();
      await tick();
      await graphDataManager.offerServerGraphLoad(graphOf({ 2: 'b' }) as never, { isFilterResponse: true });
      const second = graphDataManager.fetchInitialData();
      await tick();
      await asked[1](RENUMBERED);
      await asked[0](A);
      await act(async () => { await Promise.all([first, second]); });
      expect(held()).toEqual(RENUMBERED);
    });

    it('takes the older answer when the newer load has failed', async () => {
      let finish: (g: unknown) => void = () => undefined;
      rest.fetch.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; })).mockImplementationOnce(async () => { throw new Error('502'); });
      const first = graphDataManager.fetchInitialData();
      await expect(graphDataManager.fetchInitialData()).rejects.toThrow('502');
      finish(graphOf(RENUMBERED));
      await first;
      expect(held()).toEqual(RENUMBERED);
    });
  });

  describe('a server that is slow to name its graph', () => {
    const silent = () => StubSocket.last.send.mockImplementation(() => undefined);

    it('is waited for while a large graph is still arriving, which holds back the pong', async () => {
      await drop();
      await open();
      silent();
      await tick(NAME_WAIT_MS + 25_000);
      expect(rest.fetch).not.toHaveBeenCalled();
      const more = { ...A, 4: 'd' };
      await say(wire(more));
      await counts('r2');
      await tick(60_000);
      expect(held()).toEqual(more);
      expect(rest.fetch).not.toHaveBeenCalled();
    });

    it('is not waited for when the pong comes and nothing else', async () => {
      await drop();
      await open();
      await tick(NAME_WAIT_MS + 1500);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
    });
  });

  describe('a session key that lapses while a retry waits', () => {
    const loading503 = () => Object.assign(new Error('503'), { status: 503, data: { error: 'graph_loading' } });

    it.each([['a failed load', () => new Error('502')], ['a loading server', loading503]])('sends no more requests after %s, and says that it stopped', async (_, error) => {
      rest.fetch.mockImplementation(async () => { throw error(); });
      render(<GraphStaleNotice />);
      await signal();
      await tick(750);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('status')).toHaveTextContent('keeps trying');
      signing.prompts = true;
      await tick(120_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('status')).toHaveTextContent('may be out of date');
      expect(screen.getByRole('status')).not.toHaveTextContent('keeps trying');
    });
  });

  it('counts no failure of a load that another has made needless', async () => {
    let fail: (e: Error) => void = () => undefined;
    rest.fetch.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    await signal();
    await tick(750);
    await act(async () => { await graphDataManager.fetchInitialData(); });
    expect(graphInDoubt()).toBe(false);
    fail(new Error('502'));
    await tick(60_000);
    expect(useGraphDoubt.getState().failures).toBe(0);
    expect(rest.fetch).toHaveBeenCalledTimes(2);
  });

  describe('a load that fails', () => {
    const fail = () => rest.fetch.mockImplementation(async () => { throw new Error('502'); });

    it('is tried again with growing pauses, says so, and ends when one succeeds', async () => {
      vi.spyOn(Math, 'random').mockReturnValue(1);
      fail();
      render(<GraphStaleNotice />);
      await signal();
      acts(action(1, { intent: 'held' }));
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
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
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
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
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
    });

    it('is left to the user when each attempt would open the signer', async () => {
      signing.prompts = true;
      render(<GraphStaleNotice />);
      await signal();
      await tick(120_000);
      expect(rest.fetch).not.toHaveBeenCalled();
      expect(screen.getByRole('status')).toHaveTextContent('needs your signature');
      act(() => screen.getByRole('button', { name: 'Load now' }).click());
      await tick();
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
      // The next doubt starts without the last one's sentence.
      await drop();
      await open();
      expect(screen.getByRole('status')).toBeEmptyDOMElement();
    });

    it('keeps the graph when the user declines to sign for it', async () => {
      signing.prompts = true;
      render(<GraphStaleNotice />);
      rest.fetch.mockImplementation(async () => { throw Object.assign(new Error('401'), { status: 401, unsigned: true }); });
      await signal();
      await tick(750);
      act(() => screen.getByRole('button', { name: 'Load now' }).click());
      await tick(60_000);
      expect(rest.fetch).toHaveBeenCalledTimes(1);
      expect(held()).toEqual(A);
      expect(screen.getByRole('button', { name: 'Load now' })).toBeInTheDocument();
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

  it('keeps the first words of agents when the graph was in before the socket opened', async () => {
    useAgentActivityStore.getState().clear();
    renderHook(() => useForgetPages());
    rest.fetch.mockImplementation(async () => graphOf(A));
    await graphDataManager.fetchInitialData();
    await open();
    acts(action(1, { intent: 'reading a' }));
    await say(wire(A));
    // Another load settles the doubt, so the words are shown before the server names its graph.
    await act(async () => { await graphDataManager.fetchInitialData(); });
    expect(lines()).toEqual([[1, 'reading a']]);
    await counts('r1');
    await tick(60_000);
    expect(lines()).toEqual([[1, 'reading a']]);
    expect(graphInDoubt()).toBe(false);
  });
});
