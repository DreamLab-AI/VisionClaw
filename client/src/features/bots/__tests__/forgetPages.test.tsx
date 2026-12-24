/** What agents said about a page must not outlive it, nor pass to the page that takes over its number. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook } from '@testing-library/react';

const graph = vi.hoisted(() => ({ change: undefined as undefined | ((g: unknown) => void) }));
const socket = vi.hoisted(() => ({ updated: undefined as undefined | (() => void) }));
vi.mock('../../graph/managers/graphDataManager', () => ({
  graphDataManager: { onGraphDataChange: (f: (g: unknown) => void) => { graph.change = f; return () => { graph.change = undefined; }; } },
}));
vi.mock('../../../store/websocketStore', () => ({
  webSocketService: { on: (name: string, f: () => void) => { if (name === 'graphUpdated') socket.updated = f; return () => { socket.updated = undefined; }; } },
}));

import { AgentActionType } from '../../../services/binaryProtocol/frameTypes';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { useAgentActivityStore } from '../agentActivityStore';
import { buildAgentRows } from '../agentRows';
import { useForgetPages } from '../useForgetPages';

const ASKS = 0x82000005, OTHER = 0x82000006;
const said = (id: number, targetNodeId: number, payload: object) => ({
  sourceAgentId: id, targetNodeId, actionType: AgentActionType.Query, timestamp: 1, durationMs: 0, payload: new TextEncoder().encode(JSON.stringify(payload)),
});
const load = (pages: Record<number, string>) => act(() => graph.change!({
  nodes: Object.entries(pages).map(([id, page]) => ({ id, label: page, metadataId: page })), edges: [],
}));
const lines = () => useAgentActivityStore.getState().entries.map(e => [e.targetNodeId, e.intent]);
const row = () => {
  const { targets, seenAt, agents } = useAgentTargetStore.getState();
  return buildAgentRows([], { targets, seenAt, agents }, useAgentActivityStore.getState().entries, Date.now()).find(r => r.wireId === ASKS)!;
};

describe('useForgetPages', () => {
  beforeEach(() => {
    useAgentActivityStore.getState().clear();
    useAgentTargetStore.getState().clear();
    renderHook(() => useForgetPages());
    load({ 7: 'a.md', 9: 'b.md' });
    const work = [said(ASKS, 7, { intent: 'Which gate?' }), said(OTHER, 9, { intent: 'tidying' }), said(OTHER, 0, { intent: 'about a.md', verification: 'a.md is fine' })];
    useAgentActivityStore.getState().push(work);
    useAgentTargetStore.getState().pushActions([...work, said(ASKS, 7, { state: 'working', blocked: true })]);
  });
  afterEach(cleanup);

  it('drops every word when the server says that the graph changed; the agent stays, blocked', () => {
    expect(row().intent).toBe('Which gate?');
    act(() => socket.updated!());
    // A line without a page stays, without its words: they can name one.
    expect(lines()).toEqual([[0, undefined]]);
    expect(useAgentActivityStore.getState().entries[0].verification).toBeUndefined();
    expect(row()).toMatchObject({ stateText: 'blocked', intent: undefined });
  });

  it('drops them too when a load shows a number with another page, the signal having been missed', () => {
    load({ 7: 'c.md', 9: 'b.md' });
    expect(lines()).toEqual([[0, undefined]]);
  });

  it('notices a number that changed hands while its page was out of sight', () => {
    load({ 9: 'b.md' });
    act(() => useAgentActivityStore.getState().push([said(OTHER, 9, { intent: 'later' })]));
    load({ 7: 'c.md', 9: 'b.md' });
    expect(lines()).toEqual([[0, undefined]]);
  });

  it('drops the lines of a page that has left the graph, and only those', () => {
    load({ 9: 'b.md' });
    expect(lines()).toEqual([[0, 'about a.md'], [9, 'tidying']]);
    expect(row().intent).toBeUndefined();
  });

  it('keeps everything over a load of the same pages, a rename, more pages, and an empty graph', () => {
    const before = useAgentActivityStore.getState().entries;
    load({ 7: 'a.md', 9: 'b.md' });
    act(() => graph.change!({ nodes: [{ id: '7', label: 'Renamed', metadataId: 'a.md' }, { id: '9', metadataId: 'b.md' }, { id: '11', metadataId: 'd.md' }], edges: [] }));
    act(() => graph.change!({ nodes: [], edges: [] }));
    load({ 7: 'a.md', 9: 'b.md' });
    expect(useAgentActivityStore.getState().entries).toBe(before);
  });
});
