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
vi.mock('../../components/OnboardingWizard', () => ({ OnboardingWizard: () => <p>sign in</p> }));
/** Every text the page has shown, also between two renders. */
const seen = vi.hoisted(() => ({ names: [] as string[], mounts: 0 }));
vi.mock('../MainLayout', () => ({ default: () => <Shown /> }));

import App from '../App';
import { nostrAuth } from '../../services/nostrAuthService';
import { sessionEpoch } from '../../services/session';
import { unifiedApiClient } from '../../services/api/UnifiedApiClient';
import { useAgentActivityStore } from '../../features/bots/agentActivityStore';
import { useSelectedAgent } from '../../features/bots/selectedAgentStore';
import { GraphLoadOverlay } from '../../features/graph/components/GraphLoadOverlay';
import { exploreStore } from '../../features/graph/explore/exploreStore';
import { SOURCE, writeEmphasis } from '../../features/graph/explore/filterRegistry';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';
import { usePathStore } from '../../features/graph/paths/pathStore';
import { pinNode, usePinStore } from '../../features/graph/pins/pinStore';
import { setSharedNodeIdToIndexMap, setSharedNodePositions } from '../../features/graph/contexts/NodePositionContext';
import { HIGHLIGHT_SEARCH_HIT, highlightMask } from '../../features/graph/state/highlightMask';
import { useInferredEdgesStore } from '../../features/ontology/store/useInferredEdgesStore';
import { usePopulationStore } from '../../features/ontology/store/usePopulationStore';
import { useMemoryCloudStore } from '../../features/visualisation/memoryCloud/memoryCloudInstance';
import { useSettingsStore } from '../../store/settingsStore';
import { useAgentTargetStore } from '../../store/agentTargetStore';
import { useWebSocketStore } from '../../store/websocketStore';

const Shown: React.FC = () => {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => graphDataManager.onGraphDataChange((g) => setNames(g.nodes.map((n) => n.label))), []);
  seen.names.push(...names);
  useEffect(() => { seen.mounts++; }, []);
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
  send = vi.fn((f: unknown) => { if (f === 'ping') setTimeout(() => this.onmessage?.({ data: 'pong' } as MessageEvent), 1); });
  constructor() {
    super();
    StubSocket.made.push(this);
    setTimeout(() => { this.readyState = StubSocket.OPEN; this.onopen?.(new Event('open')); this.dispatchEvent(new Event('open')); }, 1);
  }
  close() { this.readyState = StubSocket.CLOSED; }
}

const ANNE = 'aa'.repeat(32), BEN = 'bb'.repeat(32);
const signIn = (pubkey: string) => act(async () => { await nostrAuth.loginWithPasskey(pubkey, new Uint8Array(32).fill(7)); });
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
    exploreStore.setClause('search', { kind: 'search', query: 'anne' } as never);
    writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, ['1']);
    useAgentActivityStore.getState().push([action]);
    useAgentTargetStore.getState().pushActions([action]);
    useSelectedAgent.setState({ wireId: 5 });
    usePopulationStore.setState({ population: 'knowledge' });
    graphDataManager.setGraphTypeFilter('knowledge');
    useInferredEdgesStore.setState({ inferredEdges: [{ sourceId: '1', targetId: '2', predicate: 'p' }] });
    useMemoryCloudStore.setState({ snapshot: { id: 'anne' } as never });
  });
}

function traces(): Record<string, unknown> {
  const pins = usePinStore.getState(), path = usePathStore.getState();
  return {
    nodes: graphDataManager.getLastGraphData()?.nodes.length, ids: graphDataManager.nodeIdMap.size,
    pins: pins.pinned.size + pins.unconfirmed.size + pins.pending.size + pins.problems.size,
    path: path.pathFrom ?? path.distanceFrom, explore: exploreStore.activeCount(), table: exploreStore.table,
    marks: highlightMask.activeSources(), said: useAgentActivityStore.getState().entries.length,
    agents: useAgentTargetStore.getState().seenAt.size, agent: useSelectedAgent.getState().wireId,
    population: usePopulationStore.getState().population, filter: graphDataManager.getGraphTypeFilter(),
    inferred: useInferredEdgesStore.getState().inferredEdges.length, cloud: useMemoryCloudStore.getState().snapshot,
  };
}
const NOTHING = {
  nodes: 0, ids: 0, pins: 0, path: null, explore: 0, table: null, marks: [], said: 0, agents: 0, agent: undefined,
  population: 'all', filter: null, inferred: 0, cloud: null,
};

import { autoSaveManager } from '../../store/autoSaveManager';
import { useSettingsSyncStatus } from '../../store/settingsSyncStatus';
import { rememberedJoin } from '../../features/room-presence/rememberedJoin';
import { agentTelemetry } from '../../telemetry/AgentTelemetry';
import { clearToasts, toast, Toaster } from '../../features/design-system/components/Toast';
import { useOntologyContributionStore } from '../../features/ontology/hooks/useOntologyStore';
import { useUnsavedWork } from '../../services/unsavedWork';
import { sendRelayFrame } from '../../features/visualisation/memoryCloud/memoryCloudInstance';
import { processMessageQueue } from '../../store/websocket/connectionManager';
import { settingsApi } from '../../api/settingsApi';
import { useGraphDoubt } from '../../store/websocket/graphDoubt';
import { useGraphLoadStatus } from '../../features/graph/managers/graphLoadStatus';

const say = async (message: object) => { await act(async () => { open()[0]?.onmessage?.(new MessageEvent('message', { data: JSON.stringify(message) })); }); };
const pending = () => {
  let ok: (g: unknown) => void = () => undefined, no: (e: unknown) => void = () => undefined;
  rest.fetch.mockImplementationOnce(() => new Promise((a, b) => { ok = a; no = b; }));
  return { ok: (g: unknown) => act(async () => { ok(g); }), no: (e: unknown) => act(async () => { no(e); }) };
};
const rememberJoinAs = (pubkey: string) => { localStorage.setItem('visionclaw.room.of', pubkey); localStorage.setItem('visionclaw.room.name', 'Anne'); localStorage.setItem('visionclaw.room.id', 'r'); };
const who = () => nostrAuth.getCurrentUser()?.pubkey;

/** Sign-out in other orders than endSession.test.tsx has. */
describe('sign-out in every order', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', StubSocket);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { headers: { 'content-type': 'application/json' } })));
    StubSocket.made = [];
    seen.mounts = 0; seen.names = [];
    useSettingsStore.setState({ initialize: async () => undefined, settings: { nodeFilter: { enabled: false } } as never });
    rest.fetch.mockReset().mockImplementation(async () => graphOf(...(who() === ANNE ? ['anne-1', 'anne-2'] : ['ben-1'])));
    render(<App />);
    await tick();
  });
  afterEach(async () => {
    await act(async () => { await nostrAuth.logout(); });
    cleanup();
    useWebSocketStore.getState()._reset();
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
  const annesStay = async () => { await signIn(ANNE); await tick(500); expect(names()).toBe('anne-1 anne-2'); };
  const bensStay = async () => {
    setTimeout(() => open()[0]?.onmessage?.(new MessageEvent('message', { data: JSON.stringify({ type: 'filter_update_success', data: { visible_nodes: 1, total_nodes: 1, topologyRevision: 'b1' } }) })), 200);
    await signIn(BEN); await tick(5000);
    expect(names()).toBe('ben-1');
    expect(seen.names.slice(-1)).toEqual(['ben-1']);
    expect(open()).toHaveLength(1);
    expect(useGraphDoubt.getState()).toMatchObject({ inDoubt: false, failures: 0 });
    expect(useGraphLoadStatus.getState().status.phase).toBe('ready');
  };

  it('sign-out while offline', async () => {
    await annesStay();
    await act(async () => { const s = open()[0]; s.readyState = StubSocket.CLOSED; s.onclose?.(new CloseEvent('close', { code: 1006 })); });
    await act(async () => { await nostrAuth.logout(); });
    expect(traces()).toEqual(NOTHING);
    await tick(120_000);
    expect(open()).toHaveLength(0);
    seen.names = [];
    await bensStay();
    expect(seen.names.filter((n) => n.startsWith('anne'))).toEqual([]);
  });

  it.each(['succeeds', 'fails', 'is refused'])('sign-out during a signalled load that then %s', async (how) => {
    await annesStay();
    const load = pending();
    await say({ type: 'graphUpdated' });
    await tick(800);
    await act(async () => { await nostrAuth.logout(); });
    seen.names = [];
    await bensStay();
    rest.fetch.mockClear();
    if (how === 'succeeds') await load.ok(graphOf('anne-late'));
    else await load.no(how === 'fails' ? new Error('502') : refusal(403));
    await tick(120_000);
    expect(names()).toBe('ben-1');
    expect(seen.names.filter((n) => n.startsWith('anne'))).toEqual([]);
    expect(useGraphDoubt.getState()).toMatchObject({ inDoubt: false, failures: 0 });
    expect(open()).toHaveLength(1);
    expect(rest.fetch.mock.calls.filter((c) => !c[4])).toEqual([]);
  });

  it('sign-out with a retry waiting', async () => {
    await annesStay();
    rest.fetch.mockRejectedValue(new Error('502'));
    await say({ type: 'graphUpdated' });
    await tick(800);
    await act(async () => { await nostrAuth.logout(); });
    rest.fetch.mockClear();
    await tick(600_000);
    expect(rest.fetch).not.toHaveBeenCalled();
    expect(useGraphDoubt.getState()).toMatchObject({ inDoubt: false, failures: 0 });
  });

  it.each(['before', 'after'])('the former start-up load answers %s the next person is in: the next starts once', async (when) => {
    const hers = pending();
    await signIn(ANNE); await tick(100);
    await act(async () => { await nostrAuth.logout(); });
    rest.fetch.mockClear();
    if (when === 'before') {
      const his = pending();
      await signIn(BEN); await tick(100);
      await hers.ok(graphOf('anne-late')); await tick(100);
      await his.ok(graphOf('ben-1')); await tick(500);
    } else {
      await signIn(BEN); await tick(5000);
      expect(names()).toBe('ben-1');
      await hers.ok(graphOf('anne-late')); await tick(500);
    }
    expect(names()).toBe('ben-1');
    expect(seen.names.filter((n) => n.startsWith('anne'))).toEqual([]);
    expect({ loads: rest.fetch.mock.calls.filter((c) => !c[4]).length, sceneMounts: seen.mounts }).toEqual({ loads: 1, sceneMounts: 1 });
  });

  it('a settings change not yet saved is not sent under the next name', async () => {
    autoSaveManager.setInitialized(true);
    const sent: Array<[string | undefined, string]> = [];
    const down = { yes: true };
    vi.spyOn(settingsApi, 'updateSettingsByPaths').mockImplementation(async (u) => { if (down.yes) throw Object.assign(new Error('502'), { status: 502 }); sent.push([who(), JSON.stringify(u)]); });
    vi.spyOn(settingsApi, 'updateSettingByPath').mockImplementation(async (p, v) => { if (down.yes) throw Object.assign(new Error('502'), { status: 502 }); sent.push([who(), `${p}=${String(v)}`]); });
    await annesStay();
    act(() => autoSaveManager.queueChange('visualisation.graphs.knowledge.physics.repelK', 999));
    await tick(700);
    await act(async () => { await nostrAuth.logout(); });
    await tick(100);
    await signIn(BEN); await tick(100);
    down.yes = false;
    await tick(120_000);
    expect(sent).toEqual([]);
  });

  it('a change made just before sign-out (still debouncing) is not sent afterwards', async () => {
    autoSaveManager.setInitialized(true);
    const sent: Array<string | undefined> = [];
    vi.spyOn(settingsApi, 'updateSettingsByPaths').mockImplementation(async () => { sent.push(who()); });
    await annesStay();
    act(() => autoSaveManager.queueChange('visualisation.graphs.knowledge.physics.repelK', 999));
    await act(async () => { await nostrAuth.logout(); });
    await signIn(BEN); await tick(5000);
    expect(sent).toEqual([]);
  });

  it.each(['queued', 'under way'])('a settings write that waits for another, %s, is not sent after the change', async (how) => {
    autoSaveManager.setInitialized(true);
    const sent: Array<string | undefined> = [];
    let end: () => void = () => undefined;
    vi.spyOn(settingsApi, 'updateSettingByPath').mockImplementation(() => { sent.push(who()); return new Promise((resolve, reject) => { end = () => (how === 'queued' ? resolve() : reject(new Error('502'))); }); });
    vi.spyOn(settingsApi, 'updateSettingsByPaths').mockImplementation(async () => { sent.push(who()); });
    await annesStay();
    act(() => useSettingsStore.getState().setByPath('visualisation.graphs.knowledge.physics.repelK' as never, 1 as never));
    await tick();
    act(() => autoSaveManager.queueChange('visualisation.graphs.knowledge.physics.damping', 0.5));
    await tick(600);
    await act(async () => { await nostrAuth.logout(); });
    await signIn(BEN); await tick(100);
    end();
    await tick(120_000);
    expect(sent).toEqual([ANNE]);
    expect(useSettingsSyncStatus.getState().unsaved).toEqual({});
  });

  it('what a person could not save yet survives a new start of the page', async () => {
    useSettingsSyncStatus.getState().markUnsaved(['visualisation.graphs.knowledge.physics.repelK'], 'failed');
    rememberJoinAs(ANNE);
    const order = JSON.stringify({ id: 'x', text: 'sort', at: Date.now(), by: ANNE });
    sessionStorage.setItem('visionclaw.startOrder', order);
    await annesStay(); // nobody was here before
    expect(Object.keys(useSettingsSyncStatus.getState().unsaved)).toHaveLength(1);
    expect(rememberedJoin()).toEqual({ name: 'Anne', room: 'r' });
    expect(sessionStorage.getItem('visionclaw.startOrder')).toBe(order);
    await signIn(BEN);
    expect(sessionStorage.getItem('visionclaw.startOrder')).toBeNull();
    expect(useSettingsSyncStatus.getState().unsaved).toEqual({});
    expect(rememberedJoin()).toEqual({ name: '', room: '' });
  });

  it('a name remembered from a browser that was closed is not offered to somebody else', async () => {
    rememberJoinAs(ANNE);
    await bensStay();
    expect(rememberedJoin()).toEqual({ name: '', room: '' });
  });

  it.each<[string, () => unknown]>([
    ['a message', () => useWebSocketStore.getState().sendMessage('nodeDragStart', { nodeId: 1 })],
    ['a binary frame', () => useWebSocketStore.getState().sendRawBinaryData(new ArrayBuffer(4))],
    ['a memory query', () => sendRelayFrame({ type: 'memory_query' } as never)],
    ['a queued message', () => { useWebSocketStore.setState({ messageQueue: [{ type: 'text', data: '{}', timestamp: 1, retries: 0 }] }); return processMessageQueue(useWebSocketStore.getState, useWebSocketStore.setState as never); }],
  ])('%s is not sent on the open socket once another tab has changed the sign-in', async (_, send) => {
    await annesStay();
    const socket = open()[0];
    socket.send.mockClear();
    await act(async () => { await send(); });
    expect(socket.send).toHaveBeenCalledTimes(1); // while she is signed in it goes out
    socket.send.mockClear();
    localStorage.setItem('nostr_user', JSON.stringify({ pubkey: BEN })); // no event yet
    await act(async () => { await send(); });
    expect(socket.send).not.toHaveBeenCalled();
    expect(who()).toBeUndefined();
    expect(open()).toHaveLength(0);
    expect(useWebSocketStore.getState().messageQueue).toEqual([]);
    localStorage.removeItem('nostr_user');
  });

  it('what telemetry kept of the agents goes with the person', async () => {
    await annesStay();
    const key = `agent-telemetry-cache-${(agentTelemetry as unknown as { sessionId: string }).sessionId}`;
    localStorage.setItem(key, '{"data":{"agents":[{"name":"Anne\'s agent"}]}}');
    await signIn(BEN);
    expect(localStorage.getItem(key)).toBeNull();
  });

  const DRAFT = { id: 'p1', type: 'class', status: 'draft', createdAt: 1, updatedAt: 1, data: { iri: 'x:anne', label: 'words of Anne' } } as never;
  const drafts = () => useOntologyContributionStore.getState().proposals.map((p) => p.id);
  const stored = (name: string) => localStorage.getItem(`ontology-contribution-store${name}`);

  it.each(['signs out first', 'is signed in over'])('drafts go with their author, who finds them again (%s)', async (how) => {
    localStorage.setItem('ontology-contribution-store', JSON.stringify({ state: { proposals: [DRAFT] }, version: 0 })); // from before: nobody's
    await annesStay();
    expect(drafts()).toEqual([]);
    act(() => useOntologyContributionStore.setState({ proposals: [DRAFT] }));
    if (how === 'signs out first') { await act(async () => { await nostrAuth.logout(); }); expect(drafts()).toEqual([]); }
    await signIn(BEN); await tick(100);
    expect(drafts()).toEqual([]);
    act(() => useOntologyContributionStore.setState({ searchQuery: 'ben' })); // any change writes the store
    expect(stored(`:${BEN}`)).toBeNull();
    expect(stored(`:${ANNE}`)).toContain('words of Anne');
    await signIn(ANNE);
    expect(drafts()).toEqual(['p1']);
    act(() => useOntologyContributionStore.setState({ proposals: [] }));
    expect(stored(`:${ANNE}`)).toBeNull();
    localStorage.removeItem('ontology-contribution-store');
  });

  it('says what was dropped, without a word of it, and takes older messages away', async () => {
    autoSaveManager.setInitialized(true);
    vi.spyOn(settingsApi, 'updateSettingsByPaths').mockImplementation(async () => undefined);
    const Work = () => { useUnsavedWork('a pod file'); return null; };
    const work = render(<><Work /><Toaster /></>);
    await annesStay();
    act(() => { toast({ title: 'Pinned anne-1' }); });
    act(() => autoSaveManager.queueChange('visualisation.graphs.knowledge.physics.repelK', 999));
    act(() => useMemoryCloudStore.getState().setSpotifyLink('https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC'));
    expect(useMemoryCloudStore.getState().spotify.link).not.toBeNull();
    await act(async () => { await nostrAuth.logout(); });
    expect(document.body.textContent).toContain('Not saved: 1 settings change, a pod file.');
    expect(document.body.textContent).not.toContain('Pinned anne-1');
    expect(useMemoryCloudStore.getState().spotify.link).toBeNull();
    act(() => clearToasts());
    work.unmount();
    await signIn(BEN);
    await act(async () => { await nostrAuth.logout(); });
    render(<Toaster />);
    expect(document.body.textContent).not.toContain('Not saved');
  });

  it('fifty stays leave no more listeners, timers or sockets than two', async () => {
    const live = new Map<string, number>();
    const count = (t: EventTarget, label: string) => {
      const add = t.addEventListener.bind(t), remove = t.removeEventListener.bind(t);
      const held = new Set<string>(); const ids = new WeakMap<object, number>(); let next = 0;
      const key = (type: string, f: object, o: unknown) => { if (!ids.has(f)) ids.set(f, ++next); return `${type}:${ids.get(f)}:${typeof o === 'boolean' ? o : !!(o as { capture?: boolean })?.capture}`; };
      vi.spyOn(t, 'addEventListener').mockImplementation((type, f, o) => { if (f) held.add(key(type, f as object, o)); live.set(label, held.size); add(type, f, o); });
      vi.spyOn(t, 'removeEventListener').mockImplementation((type, f, o) => { if (f) held.delete(key(type, f as object, o)); live.set(label, held.size); remove(type, f, o); });
    };
    count(window, 'window'); count(document, 'document');
    const manager = graphDataManager as unknown as { listenerRegistry: { graphDataSet: Set<unknown> } };
    const round = async () => {
      await signIn(ANNE); await tick(500);
      await act(async () => { await nostrAuth.logout(); });
      await signIn(BEN); await tick(5000);
      await act(async () => { await nostrAuth.logout(); });
      await tick(30_000);
    };
    const snap = () => ({ ...Object.fromEntries(live), graph: manager.listenerRegistry.graphDataSet.size, timers: vi.getTimerCount(), sockets: open().length });
    await round(); await round();
    const early = snap();
    for (let i = 0; i < 25; i++) await round();
    expect(snap()).toEqual(early);
  }, 120_000);
});
