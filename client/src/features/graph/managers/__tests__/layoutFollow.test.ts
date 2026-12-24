import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/**
 * A visitor without the position stream (signed out on a public-read server) gets positions only
 * from `GET /graph/data`. One that arrives seconds after a server start shows a layout that has
 * barely begun, so it must not be the last one (ADR-2251).
 */
const stored = vi.hoisted(() => ({ settings: {} as Record<string, unknown> }));
vi.mock('../../../../store/settingsStore', () => ({
  useSettingsStore: { getState: () => stored, subscribe: vi.fn() },
}));
const placeNodes = vi.hoisted(() => vi.fn());
vi.mock('../graphWorkerProxy', () => ({
  graphWorkerProxy: {
    isReady: () => true, isInitRequested: () => true,
    setGraphTopology: vi.fn().mockResolvedValue(undefined), placeNodes,
  },
}));
const rest = vi.hoisted(() => vi.fn());
vi.mock('../dataManager/restClient', () => ({ fetchGraphData: rest, scheduleEmptyDataRetry: vi.fn() }));

const signer = vi.hoisted(() => ({ signedIn: false, prompts: false }));
vi.mock('../../../../services/nostrAuthService', () => ({
  nostrAuth: { isAuthenticated: () => signer.signedIn, mayPromptToSign: () => signer.prompts },
}));

import { useSession } from '../../../../services/session';
import { graphDataManager } from '../graphDataManager';
import { FOLLOW_DELAYS_MS, LAYOUT_PLACED_EVENT } from '../dataManager/layoutFollow';

const moving = { isSettled: false, stableFrameCount: 0, kineticEnergy: 118 };
const atRest = { isSettled: true, stableFrameCount: 60, kineticEnergy: 0 };
/** What the server may say when it has no physics telemetry. */
const notMeasured = { isSettled: true, stableFrameCount: 0, kineticEnergy: 0 };
const answer = (spread: number, settlement: object | undefined, label = 'n') => ({
  nodes: [1, 2, 3].map((id) => ({ id: String(id), label: `${label}${id}`, position: { x: id * spread, y: 0, z: 0 } })),
  edges: [], settlement,
});
const all = FOLLOW_DELAYS_MS.reduce((a, b) => a + b, 0) + 1000;

describe('the layout is followed over REST while there is no stream', () => {
  let live = false;
  beforeEach(async () => {
    vi.useFakeTimers();
    live = false;
    useSession.setState({ refused: null });
    rest.mockReset();
    placeNodes.mockReset().mockResolvedValue(undefined);
    graphDataManager.setWebSocketService({ isReady: () => live, send: vi.fn() } as never);
    await graphDataManager.setGraphData({ nodes: [], edges: [] });
  });
  afterEach(() => { graphDataManager.dispose(); vi.useRealTimers(); });

  it('replaces an early snapshot, and stops once the server says the layout is at rest', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValueOnce(answer(50, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(3);
    expect(placeNodes).toHaveBeenCalledTimes(2);
    const [ids, positions] = placeNodes.mock.calls[1];
    expect(ids).toEqual(['1', '2', '3']);
    expect(Array.from(positions as Float32Array)).toEqual([90, 0, 0, 180, 0, 0, 270, 0, 0]);
  });

  it('asks once and no more when the first answer is already at rest', async () => {
    rest.mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1);
  });

  it('stops when a running layout has all but stopped moving, as a large one never reports rest', async () => {
    rest.mockResolvedValueOnce(answer(90, moving)).mockResolvedValue(answer(90.1, moving));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(2);
  });

  it('does not take a stalled layout for a finished one', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(3);
  });

  it('does not take a server without physics telemetry for one at rest, and gives up in the end', async () => {
    rest.mockResolvedValue(answer(90, notMeasured));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all * 3);
    expect(rest).toHaveBeenCalledTimes(1 + FOLLOW_DELAYS_MS.length);
  });

  it('goes on after an answer that failed', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValueOnce(new Error('503')).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(placeNodes).toHaveBeenCalledTimes(1);
  });

  it('leaves positions to the stream, also when it comes up while an answer is on its way', async () => {
    rest.mockResolvedValue(answer(1, moving));
    live = true;
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1);

    live = false;
    let reply!: (v: unknown) => void;
    await graphDataManager.fetchInitialData();
    placeNodes.mockClear(); // the load itself placed the held nodes
    rest.mockReturnValue(new Promise((r) => { reply = r; }));
    await vi.advanceTimersByTimeAsync(FOLLOW_DELAYS_MS[0]);
    live = true;
    reply(answer(50, moving));
    await vi.advanceTimersByTimeAsync(all);
    expect(placeNodes).not.toHaveBeenCalled();
  });

  it('places no node that the answer knows under another name', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(50, atRest, 'other'));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(placeNodes).not.toHaveBeenCalled();
  });

  it('a later load moves the nodes already held, and needs no look when it is at rest', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    // a population change, a retry: the worker keeps the positions of the nodes it holds
    await graphDataManager.fetchInitialData();
    expect(placeNodes).toHaveBeenCalledTimes(1);
    expect(Array.from(placeNodes.mock.calls[0][1] as Float32Array)).toEqual([90, 0, 0, 180, 0, 0, 270, 0, 0]);
  });

  it('asks for positions only, without the filters that would leave held nodes behind', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(50, atRest));
    graphDataManager.setGraphTypeFilter('knowledge');
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    graphDataManager.setGraphTypeFilter(null);
    const [, filter, excludeLinkedPages, nodeFilter, positionsOnly] = rest.mock.calls[1];
    expect([filter, excludeLinkedPages, nodeFilter, positionsOnly]).toEqual([null, true, null, true]);
  });

  it.each([401, 403])('stops asking when refused with %i', async (status) => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValue(Object.assign(new Error('refused'), { status }));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all * 3);
    expect(rest).toHaveBeenCalledTimes(2);
  });

  it('waits while the tab is hidden, and asks when it is looked at again', async () => {
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(50, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all * 3);
    expect(rest).toHaveBeenCalledTimes(1);
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(0);
    expect(rest).toHaveBeenCalledTimes(2);
    hidden.mockRestore();
  });

  it('does not spend its looks while offline', async () => {
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValueOnce(new Error('Failed to fetch')).mockResolvedValue(answer(50, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all * 3);
    expect(rest).toHaveBeenCalledTimes(2);
    online.mockReturnValue(true);
    window.dispatchEvent(new Event('online'));
    await vi.advanceTimersByTimeAsync(0);
    expect(placeNodes).toHaveBeenCalledTimes(1);
    online.mockRestore();
  });

  // Chrome can report offline while the server answers: a machine it sees no network on.
  it('still asks when the browser only calls itself offline', async () => {
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(50, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(placeNodes).toHaveBeenCalledTimes(1);
    online.mockRestore();
  });

  it('leaves no listener behind that could ask after disposal', async () => {
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    rest.mockResolvedValue(answer(1, moving));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    graphDataManager.dispose();
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1);
    hidden.mockRestore();
  });

  it('never opens the signer\'s prompt to ask in the background', async () => {
    Object.assign(signer, { signedIn: true, prompts: true });
    rest.mockResolvedValue(answer(1, moving));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1);
    Object.assign(signer, { signedIn: false, prompts: false });
  });

  it('goes on following when a later load fails and leaves the old graph', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValueOnce(new Error('503')).mockResolvedValue(answer(50, atRest));
    await graphDataManager.fetchInitialData();
    await expect(graphDataManager.fetchInitialData()).rejects.toThrow('503');
    await vi.advanceTimersByTimeAsync(all);
    expect(placeNodes).toHaveBeenCalledTimes(1);
  });

  it('says when it has moved the nodes, so that an untouched camera can follow', async () => {
    const placed = vi.fn();
    window.addEventListener(LAYOUT_PLACED_EVENT, placed);
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(50, atRest));
    await graphDataManager.fetchInitialData();
    expect(placed).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(all);
    expect(placed).toHaveBeenCalledTimes(1);
    window.removeEventListener(LAYOUT_PLACED_EVENT, placed);
  });

  /** Hold the next ask back, to let something else happen before its answer. */
  const held = () => {
    let reply!: (v: unknown) => void, fail!: (e: unknown) => void;
    rest.mockReturnValueOnce(new Promise((ok, no) => { reply = ok; fail = no; }));
    return { reply, fail };
  };

  it.each(['answer', 'failure'])('a late %s to a look of an earlier load changes nothing', async (end) => {
    rest.mockResolvedValueOnce(answer(1, moving));
    await graphDataManager.fetchInitialData();
    const look = held();
    await vi.advanceTimersByTimeAsync(FOLLOW_DELAYS_MS[0]);
    rest.mockResolvedValue(answer(2, moving));
    await graphDataManager.fetchInitialData();
    placeNodes.mockClear();
    if (end === 'answer') look.reply(answer(50, moving)); else look.fail(new Error('late'));
    await vi.advanceTimersByTimeAsync(0);
    expect(placeNodes).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(1);
  });

  it('keeps one follow when two loads overlap', async () => {
    rest.mockResolvedValue(answer(1, moving));
    await Promise.all([graphDataManager.fetchInitialData(), graphDataManager.fetchInitialData()]);
    expect(vi.getTimerCount()).toBe(1);
  });

  it('keeps one follow when the second of two overlapping loads fails', async () => {
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValueOnce(new Error('503'));
    await Promise.allSettled([graphDataManager.fetchInitialData(), graphDataManager.fetchInitialData()]);
    expect(vi.getTimerCount()).toBe(1);
  });

  it('leaves no timer after disposal', async () => {
    rest.mockResolvedValue(answer(1, moving));
    await graphDataManager.fetchInitialData();
    graphDataManager.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('does not place the nodes of a later load while the stream is up', async () => {
    rest.mockResolvedValue(answer(1, moving));
    live = true;
    await graphDataManager.fetchInitialData();
    await graphDataManager.fetchInitialData();
    expect(placeNodes).not.toHaveBeenCalled();
  });

  it('does not follow an empty graph', async () => {
    rest.mockResolvedValue({ nodes: [], edges: [], settlement: moving });
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1);
  });

  // nodes 100 either side of a centre far from the origin, moving 5% of that
  it('measures movement against the spread of the graph, not its distance from the origin', async () => {
    const around = (shift: number) => ({
      nodes: [-100, 100].map((d, i) => ({ id: String(i), label: 'n', position: { x: 10_000 + d + shift, y: 0, z: 0 } })),
      edges: [], settlement: moving,
    });
    rest.mockResolvedValueOnce(around(0)).mockResolvedValueOnce(around(5)).mockResolvedValue({ ...around(90), settlement: atRest });
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(3);
  });

  it('does not stop on stillness that nothing measured', async () => {
    rest.mockResolvedValueOnce(answer(90, notMeasured)).mockResolvedValue(answer(90.1, notMeasured));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(1 + FOLLOW_DELAYS_MS.length);
  });

  it('follows for a signed-in user whose signer will not prompt', async () => {
    Object.assign(signer, { signedIn: true, prompts: false });
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(2);
    signer.signedIn = false;
  });

  it('does not wait for the network after an answer from the server', async () => {
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    rest.mockResolvedValueOnce(answer(1, moving)).mockRejectedValueOnce(Object.assign(new Error('busy'), { status: 503 }))
      .mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(3);
    online.mockRestore();
  });

  it('asks once when the tab is shown twice over', async () => {
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange'));
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(0);
    expect(rest).toHaveBeenCalledTimes(2);
    hidden.mockRestore();
  });

  it('asks without the node filter even when one is on', async () => {
    stored.settings = { nodeFilter: { enabled: true, serverRemove: true, filterByQuality: true, qualityThreshold: 0.5 } };
    rest.mockResolvedValueOnce(answer(1, moving)).mockResolvedValue(answer(90, atRest));
    await graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    stored.settings = {};
    expect(rest.mock.calls[0][3]).not.toBeNull();
    expect(rest.mock.calls[1][3]).toBeNull();
  });

  it('does not look while another load is under way', async () => {
    rest.mockResolvedValueOnce(answer(1, moving));
    await graphDataManager.fetchInitialData();
    const load = held();
    const second = graphDataManager.fetchInitialData();
    await vi.advanceTimersByTimeAsync(all);
    expect(rest).toHaveBeenCalledTimes(2);
    load.reply(answer(90, atRest));
    await second;
  });
});
