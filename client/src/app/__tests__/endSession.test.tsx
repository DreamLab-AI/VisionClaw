/**
 * What one person's server gave must not be there for the next. The real sign-in service, stores, manager,
 * socket store and App; the worker, the REST call, the signature of the upgrade and the scene are stubbed.
 */
import React, { useEffect, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

const rest = vi.hoisted(() => ({ fetch: vi.fn() }));
const worker = vi.hoisted(() => ({ setGraphTopology: vi.fn(async (_: unknown) => undefined) }));
vi.mock('../../features/graph/managers/graphWorkerProxy', () => ({
  graphWorkerProxy: {
    initialize: async () => undefined, isReady: () => true, isInitRequested: () => true,
    setGraphTopology: worker.setGraphTopology, placeNodes: async () => undefined, getPositionsSync: () => null,
  },
}));
vi.mock('../../features/graph/managers/dataManager/restClient', async (original) => ({
  ...await original<object>(), fetchGraphData: rest.fetch, scheduleEmptyDataRetry: vi.fn(),
}));
vi.mock('../../services/signedWebSocketProtocols', () => ({ signedWebSocketProtocols: async () => ['signed'] }));
vi.mock('../../services/powerUserStatus', () => ({ fetchPowerUserStatus: async () => null }));
vi.mock('../../services/SolidPodService', () => ({ default: { connectWebSocket: vi.fn(), disconnect: vi.fn() } }));
vi.mock('../../features/bots/hooks/useBotsWebSocketIntegration', () => ({ useBotsWebSocketIntegration: () => ({}) }));
vi.mock('../../features/bots/contexts/BotsDataContext', () => ({ BotsDataProvider: ({ children }: { children: React.ReactNode }) => children }));
vi.mock('../../components/SignInCard', () => ({ SignInCard: ({ notice }: { notice?: string }) => <p>sign in{notice && <i role="note">{notice}</i>}</p> }));
/** Every text the page has shown, also between two renders. */
const seen = vi.hoisted(() => ({ names: [] as string[] }));
vi.mock('../MainLayout', () => ({ default: () => <Shown /> }));

import App from '../App';
import { nostrAuth } from '../../services/nostrAuthService';
import { sessionEpoch } from '../../services/session';
import { unifiedApiClient } from '../../services/api/UnifiedApiClient';
import { useAgentActivityStore } from '../../features/bots/agentActivityStore';
import { useSelectedAgent } from '../../features/bots/selectedAgentStore';
import { GraphLoadOverlay } from '../../features/graph/components/GraphLoadOverlay';
import { useControlCenterUI } from '../../features/control-center/state/useControlCenterUI';
import { exploreStore } from '../../features/graph/explore/exploreStore';
import { SOURCE, writeEmphasis } from '../../features/graph/explore/filterRegistry';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';
import { answerFooting, askFooting, useFootingStore } from '../../features/graph/footing/footingStore';
import { usePathStore } from '../../features/graph/paths/pathStore';
import { pinNode, usePinStore } from '../../features/graph/pins/pinStore';
import { setSharedNodeIdToIndexMap, setSharedNodePositions } from '../../features/graph/contexts/NodePositionContext';
import { HIGHLIGHT_SEARCH_HIT, highlightMask } from '../../features/graph/state/highlightMask';
import { useInferredEdgesStore } from '../../features/ontology/store/useInferredEdgesStore';
import { useOntologyContributionStore } from '../../features/ontology/hooks/useOntologyStore';
import { usePopulationStore } from '../../features/ontology/store/usePopulationStore';
import { useMemoryCloudStore } from '../../features/visualisation/memoryCloud/memoryCloudInstance';
import { useSettingsStore } from '../../store/settingsStore';
import { useAgentTargetStore } from '../../store/agentTargetStore';
import { useWebSocketStore } from '../../store/websocketStore';

const Shown: React.FC = () => {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => graphDataManager.onGraphDataChange((g) => setNames(g.nodes.map((n) => n.label))), []);
  seen.names.push(...names);
  const [typed, setTyped] = useState('');
  return <><p data-testid="names">{names.join(' ')}</p><input aria-label="ask" value={typed} onChange={(e) => setTyped(e.target.value)} /><GraphLoadOverlay /></>;
};

class StubSocket extends EventTarget {
  static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
  static made: StubSocket[] = [];
  readyState = StubSocket.CONNECTING;
  onopen: ((e: Event) => void) | null = null;
  onclose: ((e: CloseEvent) => void) | null = null;
  onmessage: ((e: MessageEvent) => void) | null = null;
  send = vi.fn();
  constructor() {
    super();
    StubSocket.made.push(this);
    setTimeout(() => { this.readyState = StubSocket.OPEN; this.onopen?.(new Event('open')); this.dispatchEvent(new Event('open')); }, 1);
  }
  close() { this.readyState = StubSocket.CLOSED; }
}

const ANNE = 'aa'.repeat(32), BEN = 'bb'.repeat(32);
const signIn = (pubkey: string) => act(async () => { await nostrAuth.loginWithKey(pubkey, new Uint8Array(32).fill(7)); });
const tick = (ms = 50) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const graphOf = (...names: string[]) => ({
  nodes: names.map((name, i) => ({ id: String(i + 1), metadataId: name, label: name, position: { x: 1, y: 1, z: 1 } })), edges: [],
});
const names = () => screen.queryByTestId('names')?.textContent;
const open = () => StubSocket.made.filter((s) => s.readyState !== StubSocket.CLOSED);
const refusal = (status: number, data: object = {}) => Object.assign(new Error('refused'), { status, data });

/** Leave a trace of Anne wherever one can be left. */
function useEverything(): void {
  const action = { sourceAgentId: 0x82000005, targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 };
  act(() => {
    usePinStore.setState({ pinned: new Set(['anne-1']), unconfirmed: new Set(['anne-1']), pending: new Map([['anne-2', 'nodePin']]), problems: new Map([['anne-1', 'refused']]) });
    usePathStore.setState({ pathFrom: '1', distanceFrom: '1' });
    askFooting('1');
    answerFooting({ page: 'anne-1', label: 'anne-1' }, { page: 'anne-2', label: 'anne-2' }, 'matters');
    exploreStore.setClause('search', { kind: 'search', query: 'anne' } as never);
    writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, ['1']);
    useAgentActivityStore.getState().push([action]);
    useAgentTargetStore.getState().pushActions([action]);
    useSelectedAgent.setState({ wireId: 5 });
    useControlCenterUI.setState({ cornerPanel: { left: 'governance', right: 'room' } });
    usePopulationStore.setState({ population: 'knowledge' });
    graphDataManager.setGraphTypeFilter('knowledge');
    useOntologyContributionStore.setState({ lastUpdate: 1, error: 'refused', loading: true });
    useInferredEdgesStore.setState({ inferredEdges: [{ sourceId: '1', targetId: '2', predicate: 'p' }] });
    useMemoryCloudStore.setState({ snapshot: { id: 'anne' } as never });
  });
}

function traces(): Record<string, unknown> {
  const pins = usePinStore.getState(), path = usePathStore.getState(), ontology = useOntologyContributionStore.getState();
  return {
    nodes: graphDataManager.getLastGraphData()?.nodes.length, ids: graphDataManager.nodeIdMap.size,
    pins: pins.pinned.size + pins.unconfirmed.size + pins.pending.size + pins.problems.size,
    path: path.pathFrom ?? path.distanceFrom, footing: [useFootingStore.getState().askedFor, Object.keys(useFootingStore.getState().asked).length], explore: exploreStore.activeCount(), table: exploreStore.table,
    marks: highlightMask.activeSources(), said: useAgentActivityStore.getState().entries.length,
    agents: useAgentTargetStore.getState().seenAt.size, agent: useSelectedAgent.getState().wireId,
    population: usePopulationStore.getState().population, filter: graphDataManager.getGraphTypeFilter(),
    inferred: useInferredEdgesStore.getState().inferredEdges.length, cloud: useMemoryCloudStore.getState().snapshot,
    ontologyRead: ontology.lastUpdate, ontologyError: ontology.error, ontologyLoading: ontology.loading, corners: useControlCenterUI.getState().cornerPanel,
  };
}
const NOTHING = {
  nodes: 0, ids: 0, pins: 0, path: null, footing: [null, 0], explore: 0, table: null, marks: [], said: 0, agents: 0, agent: undefined,
  population: 'all', filter: null, inferred: 0, cloud: null,
  ontologyRead: null, ontologyError: null, ontologyLoading: false, corners: { left: null, right: null },
};

describe('the person changes', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', StubSocket);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { headers: { 'content-type': 'application/json' } })));
    StubSocket.made = [];
    useSettingsStore.setState({ initialize: async () => undefined, settings: { nodeFilter: { enabled: false } } as never });
    rest.fetch.mockReset().mockImplementation(async () => graphOf(...(nostrAuth.getCurrentUser()?.pubkey === ANNE ? ['anne-1', 'anne-2'] : ['ben-1'])));
    render(<App />);
    await tick();
    await signIn(ANNE);
    await tick(500);
    expect(names()).toBe('anne-1 anne-2');
    expect(open()).toHaveLength(1);
    useEverything();
    seen.names = [];
  });
  afterEach(async () => {
    await act(async () => { await nostrAuth.logout(); });
    cleanup();
    useWebSocketStore.getState()._reset();
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('leaves nothing of a person who signs out, already when the sign-in service says so', async () => {
    let atOnce: unknown, sockets = -1;
    const off = nostrAuth.onAuthStateChanged((s) => { if (!s.authenticated) { atOnce = traces(); sockets = open().length; } });
    await act(async () => { await nostrAuth.logout(); });
    off();
    expect(atOnce).toEqual(NOTHING);
    expect(sockets).toBe(0);
    expect(worker.setGraphTopology.mock.lastCall![0]).toEqual({ nodes: [], edges: [] });
    expect(document.body.textContent).toBe('sign in');
    const { length } = rest.fetch.mock.calls;
    await tick(120_000);
    expect(rest.fetch).toHaveBeenCalledTimes(length);
    expect(open()).toHaveLength(0);
    expect(traces()).toEqual(NOTHING);
  });

  it('tells the card why the sign-in ended when the extension uses another account', async () => {
    await act(async () => { await nostrAuth.logout(); });
    expect(screen.queryByRole('note')).toBeNull();
    window.nostr = { getPublicKey: async () => ANNE, signEvent: async (e: object) => ({ ...e, pubkey: BEN }) } as never;
    await act(async () => { await nostrAuth.login(); });
    await act(async () => { await nostrAuth.signRequest('/solid/x', 'GET').catch(() => undefined); });
    delete window.nostr;
    expect(screen.getByRole('note').textContent).toMatch(/another account/);
  });

  it('connects and loads anew for the next person, and never shows them the former graph', async () => {
    await act(async () => { await nostrAuth.logout(); });
    rest.fetch.mockClear();
    await signIn(BEN);
    expect(document.body.textContent).not.toContain('anne');
    await tick(500);
    expect(names()).toBe('ben-1');
    expect(seen.names.filter((n) => n.startsWith('anne'))).toEqual([]);
    expect(StubSocket.made).toHaveLength(2);
    expect(open()).toEqual([StubSocket.made[1]]);
    expect(rest.fetch).toHaveBeenCalledTimes(1);
    expect(rest.fetch.mock.calls[0][1]).toBeNull(); // Anne's population was hers
    await tick(20_000); // the wait for the answer to Anne's pin is over
    expect(traces()).toMatchObject({ nodes: 1, pins: 0 });
  });

  it('does the same when somebody signs in over the other, and drops the answers still on their way', async () => {
    let answer: (g: unknown) => void = () => undefined;
    rest.fetch.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    const late = graphDataManager.fetchInitialData().catch(() => undefined);
    let body: (r: Response) => void = () => undefined;
    vi.mocked(fetch).mockImplementationOnce(() => new Promise((resolve) => { body = resolve; }));
    const read = unifiedApiClient.get('/ontology/inferred', { retries: 3 }).then(() => 'answered', () => 'ended');
    await tick();
    await signIn(BEN);
    await tick(500);
    answer(graphOf('anne-1', 'anne-late'));
    body(new Response('{"for":"anne"}', { headers: { 'content-type': 'application/json' } }));
    const calls = vi.mocked(fetch).mock.calls.filter(([url]) => String(url).includes('inferred')).length;
    await act(async () => { await late; });
    await tick(20_000);
    expect(await read).toBe('ended');
    expect(vi.mocked(fetch).mock.calls.filter(([url]) => String(url).includes('ontology/inferred'))).toHaveLength(calls);
    expect(names()).toBe('ben-1');
    expect(seen.names.filter((n) => n.startsWith('anne'))).toEqual([]);
    expect(open()).toHaveLength(1);
  });

  it('takes no graph that arrives while nobody is signed in', async () => {
    let answer: (g: unknown) => void = () => undefined;
    rest.fetch.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    const late = graphDataManager.fetchInitialData().catch(() => undefined);
    await tick();
    await act(async () => { await nostrAuth.logout(); });
    answer(graphOf('anne-late'));
    await act(async () => { await late; });
    expect(traces()).toEqual(NOTHING);
  });

  it('never names the page of a pin that was still unanswered', async () => {
    setSharedNodeIdToIndexMap(new Map([['1', 0]]));
    setSharedNodePositions(new Float32Array([1, 2, 3]));
    await act(async () => { open()[0].onmessage?.(new MessageEvent('message', { data: JSON.stringify({ type: 'connection_established' }) })); });
    act(() => { usePinStore.setState({ pending: new Map(), problems: new Map() }); pinNode('1'); });
    expect(usePinStore.getState().pending.size).toBe(1);
    await signIn(BEN);
    await tick(8000);
    expect(usePinStore.getState().problems.size).toBe(0);
    await tick(20_000);
    expect(usePinStore.getState().problems.size).toBe(0);
  });

  it('leaves the next person their inferred links when the former answer ends late', async () => {
    let answer: (r: Response) => void = () => undefined;
    vi.mocked(fetch).mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    const late = useInferredEdgesStore.getState().refresh();
    await tick();
    await signIn(BEN);
    await tick(500);
    const his = [{ sourceId: '1', targetId: '1', predicate: 'ben' }];
    useInferredEdgesStore.setState({ inferredEdges: his });
    answer(new Response('{}', { headers: { 'content-type': 'application/json' } }));
    await act(async () => { await late; });
    expect(useInferredEdgesStore.getState().inferredEdges).toEqual(his);
  });

  it('says nothing to the next person of the ontology the former one waited for', async () => {
    const answers: Array<(r: Response) => void> = [];
    const held = () => new Promise<Response>((resolve) => { answers.push(resolve); });
    vi.mocked(fetch).mockImplementationOnce(held).mockImplementationOnce(held);
    const late = useOntologyContributionStore.getState().fetchOntology().catch(() => undefined);
    await tick();
    expect(answers).toHaveLength(2);
    await signIn(BEN);
    await tick(500);
    answers.forEach((answer) => answer(new Response('{}', { headers: { 'content-type': 'application/json' } })));
    await act(async () => { await late; });
    expect(useOntologyContributionStore.getState()).toMatchObject({ lastUpdate: null, error: null, loading: false });
  });

  it.each(['answered', 'failed'])('hands no population on when its load is %s after the change', async (how) => {
    let end: () => void = () => undefined;
    rest.fetch.mockImplementationOnce(() => new Promise((resolve, reject) => { end = () => (how === 'failed' ? reject(new Error('502')) : resolve(graphOf('anne-1'))); }));
    const set = usePopulationStore.getState().setPopulation('ontology');
    await tick();
    await signIn(BEN);
    await tick(500);
    end();
    await act(async () => { await set; });
    expect(usePopulationStore.getState().population).toBe('all');
    expect(graphDataManager.getGraphTypeFilter()).toBeNull();
    expect(names()).toBe('ben-1');
  });

  it('keeps everything when the same person signs in once more', async () => {
    const epoch = sessionEpoch();
    await signIn(ANNE);
    await tick(500);
    expect(sessionEpoch()).toBe(epoch);
    expect(names()).toBe('anne-1 anne-2');
    expect(StubSocket.made).toHaveLength(1);
    expect(usePinStore.getState().pinned.size).toBe(1);
  });

  it.each([401, 403])('clears the graph when the server refuses it with %i, and asks no more until the next sign-in', async (status) => {
    rest.fetch.mockClear().mockRejectedValue(refusal(status));
    fireEvent.change(screen.getByLabelText('ask'), { target: { value: 'about anne-1' } });
    await act(async () => { await graphDataManager.fetchInitialData().catch(() => undefined); });
    expect(traces()).toEqual(NOTHING);
    expect(open()).toHaveLength(0);
    expect(document.body.textContent).not.toContain('anne');
    expect(screen.getByLabelText('ask')).toHaveValue(''); // what components hold goes too
    expect(screen.getByRole('alert')).toHaveTextContent('It is not asked for again until you sign in again');
    await tick(600_000);
    await act(async () => { await graphDataManager.fetchInitialData().catch(() => undefined); });
    expect(rest.fetch).toHaveBeenCalledTimes(1);
    expect(StubSocket.made).toHaveLength(1);
    rest.fetch.mockResolvedValue(graphOf('anne-1'));
    await signIn(ANNE);
    await tick(500);
    expect(names()).toBe('anne-1');
    expect(open()).toHaveLength(1);
  });

  it('does not take an expired session key for a refusal', async () => {
    rest.fetch.mockRejectedValueOnce(refusal(401, { code: 'session_key_expired' }));
    await act(async () => { await graphDataManager.fetchInitialData().catch(() => undefined); });
    expect(names()).toBe('anne-1 anne-2');
    expect(open()).toHaveLength(1);
  });
});
