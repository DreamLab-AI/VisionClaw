// agents-4: the panel lists what is drawn and what the roster records, joined by wire id.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { VIRTUAL_AGENT_TTL_MS } from '../virtualAgents';
import React from 'react';
import { render, screen, fireEvent, cleanup, act } from '@testing-library/react';

const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
const graph = vi.hoisted(() => ({ data: { nodes: [{ id: '7', label: 'Knowledge graphs' }], edges: [] } }));
vi.mock('../contexts/BotsDataContext', () => ({ useBotsDataOptional: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../graph/managers/graphDataManager', () => ({
  graphDataManager: {
    getLastGraphData: () => graph.data,
    onGraphDataChange: () => () => {},
  },
}));

import { buildAgentRows } from '../agentRows';
import { AgentList } from '../components/AgentList';
import { useAgentRows } from '../hooks/useAgentRows';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { useAgentActivityStore } from '../agentActivityStore';
import { AgentActionType } from '../../../services/binaryProtocol/frameTypes';

const DEMO = 0x8000d001;
const REAL = 0x82000005;
const bytes = (o: object) => new TextEncoder().encode(JSON.stringify(o));
const act23 = (id: number, over: object = {}) => ({
  sourceAgentId: id, targetNodeId: 7, actionType: AgentActionType.Query, timestamp: 1, durationMs: 0,
  payload: bytes({ intent: 'reading the index' }), ...over,
});
const heard = (events: ReturnType<typeof act23>[]) => act(() => {
  useAgentTargetStore.getState().pushActions(events);
  useAgentActivityStore.getState().push(events);
});
const record = { id: 'task-1', wireId: 0x02000005, name: 'Indexer', type: 'coder', status: 'busy' };

const Harness = ({ onSelect = () => {} }) => <AgentList rows={useAgentRows()} onSelect={onSelect} />;

describe('agent rows', () => {
  beforeEach(() => {
    ctx.agents = [];
    useAgentTargetStore.getState().clear();
    useAgentActivityStore.getState().clear();
  });
  afterEach(cleanup);

  it('joins a roster record to the drawn agent by wire id', () => {
    const registry = { targets: new Map([[REAL, 7]]), seenAt: new Map([[REAL, 1000]]), agents: new Map([[REAL, { state: 'working' as const }]]) };
    const rows = buildAgentRows([record as never], registry, [], 2000);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ rosterId: 'task-1', wireId: REAL, name: 'Indexer', state: 'busy', targetNodeId: 7, live: true, demo: false });
  });

  it('lets a done frame override the roster status, and drops an expired signal', () => {
    const registry = { targets: new Map(), seenAt: new Map([[REAL, 1000]]), agents: new Map([[REAL, { state: 'done' as const }]]) };
    expect(buildAgentRows([record as never], registry, [], 2000)[0].state).toBe('done');
    expect(buildAgentRows([], registry, [], 1000 + VIRTUAL_AGENT_TTL_MS)).toEqual([]);
    expect(buildAgentRows([record as never], registry, [], 1000 + VIRTUAL_AGENT_TTL_MS)[0]).toMatchObject({ live: false, state: 'busy' });
  });

  it('never takes a state frame\'s "intent" (it is the agent\'s name) as an intent', () => {
    render(<Harness />);
    act(() => useAgentTargetStore.getState().pushActions([act23(REAL, { payload: bytes({ state: 'working', name: 'Indexer', intent: 'Indexer' }) })]));
    expect(screen.queryByTestId('agent-intent')).toBeNull();
  });

  it('drops an intent once the agent has moved to another node', () => {
    const entry = { sourceAgentId: DEMO, targetNodeId: 7, intent: 'old', ts: 1 };
    const registry = { targets: new Map([[DEMO, 9]]), seenAt: new Map([[DEMO, 1000]]), agents: new Map([[DEMO, { state: 'working' as const }]]) };
    expect(buildAgentRows([], registry, [entry as never], 2000)[0].intent).toBeUndefined();
  });

  it('lists a demo agent the roster has never heard of, marked demo, with its intent and target', () => {
    const focus = vi.fn();
    window.addEventListener('visionclaw:search', focus);
    const select = vi.fn();
    render(<Harness onSelect={select} />);
    heard([act23(DEMO)]);
    const row = screen.getByRole('button', { name: /Architect.*demo/i });
    expect(screen.getByTestId('agent-intent')).toHaveTextContent('reading the index');
    fireEvent.click(row);
    expect(select).toHaveBeenCalledWith(expect.objectContaining({ wireId: DEMO }));
    fireEvent.click(screen.getByRole('button', { name: 'Focus node Knowledge graphs' }));
    expect((focus.mock.calls[0][0] as CustomEvent).detail).toEqual({ nodeId: '7' });
    window.removeEventListener('visionclaw:search', focus);
  });

  it('says so when the target node is not loaded, and offers nothing to click', () => {
    render(<Harness />);
    heard([act23(DEMO, { targetNodeId: 99 })]);
    expect(screen.getByText(/node #99 \(not loaded\)/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Focus node/ })).toBeNull();
  });

  it('has a sensible empty state', () => {
    render(<Harness />);
    expect(screen.getByText(/No agents reporting/)).toBeInTheDocument();
  });

  it('rebuilds a few times a second at most under a flood of frames, and ends up current', () => {
    vi.useFakeTimers();
    let renders = 0;
    const Count = () => { renders++; return <p data-testid="target">{useAgentRows()[0]?.targetNodeId}</p>; };
    render(<Count />);
    heard([act23(DEMO)]);
    const before = renders;
    for (let i = 1; i <= 100; i++) {
      heard([act23(DEMO, { targetNodeId: 100 + i })]);
      act(() => { vi.advanceTimersByTime(10); });
    }
    act(() => { vi.advanceTimersByTime(300); });
    expect(renders - before).toBeLessThanOrEqual(8);
    expect(screen.getByTestId('target')).toHaveTextContent('200');
    vi.useRealTimers();
  });
});
