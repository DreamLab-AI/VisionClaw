// agents-5: the activity feed in the agent panel, named like the nameplates, filtered by agent.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React from 'react';
import { render, screen, fireEvent, cleanup, act } from '@testing-library/react';

const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../contexts/BotsDataContext', () => ({ useBotsDataOptional: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../graph/managers/graphDataManager', () => ({
  graphDataManager: {
    getLastGraphData: () => ({ nodes: [{ id: '7', label: 'Knowledge graphs' }], edges: [] }),
    onGraphDataChange: () => () => {},
  },
}));

import { ActivityLogPanel } from '../components/ActivityLogPanel';
import { clockTime } from '../../../utils/clockTime';
import { useAgentActivityStore } from '../agentActivityStore';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { AgentActionType } from '../../../services/binaryProtocol/frameTypes';

const DEMO = 0x8000d001;
const REAL = 0x82000005;
const action = (id: number, over: object = {}) => ({
  sourceAgentId: id, targetNodeId: 7, actionType: AgentActionType.Update, timestamp: 1234, durationMs: 0, ...over,
});
const push = (events: ReturnType<typeof action>[]) => act(() => useAgentActivityStore.getState().push(events));

describe('agent activity feed', () => {
  beforeEach(() => {
    ctx.agents = [{ id: 'task-1', wireId: 0x02000005, name: 'Indexer', type: 'coder', status: 'active' }];
    useAgentActivityStore.getState().clear();
    useAgentTargetStore.getState().clear();
  });
  afterEach(cleanup);

  it('shows actions taken before it was opened, with agent and node names and the real time', () => {
    useAgentActivityStore.getState().push([action(DEMO), action(REAL)], new Date(2026, 0, 2, 14, 5, 9).getTime());
    render(<ActivityLogPanel />);
    const rows = screen.getAllByTestId('activity-row');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent('Indexer');
    expect(rows[1]).toHaveTextContent(/Architect.*demo/i);
    for (const row of rows) {
      expect(row).toHaveTextContent('updated');
      expect(row).toHaveTextContent('Knowledge graphs');
      expect(row).toHaveTextContent(new Date(2026, 0, 2, 14, 5, 9).toLocaleTimeString());
    }
  });

  it('repeats nothing that was said about a page that is not in the graph', () => {
    render(<ActivityLogPanel />);
    const said = (words: object) => ({ payload: new TextEncoder().encode(JSON.stringify(words)) });
    push([action(DEMO, { targetNodeId: 99, ...said({ intent: 'merge Private plan', verification: 'read Private plan' }) }), action(REAL, said({ intent: 'tidy links' }))]);
    expect(document.body.innerHTML).not.toContain('Private plan');
    expect(screen.getByText(/tidy links/)).toBeInTheDocument();
  });

  it('flies to the node when a line is activated', () => {
    const focus = vi.fn();
    window.addEventListener('visionclaw:search', focus);
    render(<ActivityLogPanel />);
    push([action(DEMO)]);
    fireEvent.click(screen.getByRole('button', { name: /Architect updated Knowledge graphs/ }));
    expect((focus.mock.calls[0][0] as CustomEvent).detail).toEqual({ nodeId: '7' });
    window.removeEventListener('visionclaw:search', focus);
  });

  it('keeps the name of an agent that has since left', () => {
    render(<ActivityLogPanel />);
    push([action(REAL)]);
    ctx.agents = [];
    push([action(DEMO)]);
    expect(screen.getAllByTestId('activity-row')[1]).toHaveTextContent('Indexer');
  });

  it('filters to the selected agent and offers the way back', () => {
    const showAll = vi.fn();
    render(<ActivityLogPanel filter={{ wireId: REAL, name: 'Indexer' }} onShowAll={showAll} />);
    push([action(DEMO), action(REAL)]);
    expect(screen.getAllByTestId('activity-row')).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Show all agents' }));
    expect(showAll).toHaveBeenCalled();
  });

  it('has an empty state, for everyone and for one agent, and invents no lines from the roster', () => {
    const { rerender } = render(<ActivityLogPanel />);
    expect(screen.getByText('No agent activity received yet.')).toBeInTheDocument();
    expect(screen.queryByTestId('activity-row')).toBeNull();
    rerender(<ActivityLogPanel filter={{ wireId: REAL, name: 'Indexer' }} />);
    expect(screen.getByText('No activity received from Indexer.')).toBeInTheDocument();
  });

  it('tells a screen reader what the line shows: demo, intent and time', () => {
    const at = new Date(2026, 0, 2, 14, 5, 9);
    const payload = new TextEncoder().encode(JSON.stringify({ intent: 'tidying' }));
    useAgentActivityStore.getState().push([action(DEMO, { payload })], at.getTime());
    render(<ActivityLogPanel />);
    const name = screen.getByRole('button', { name: /Architect updated/ }).getAttribute('aria-label');
    for (const part of ['demo', 'tidying', at.toLocaleTimeString()]) expect(name).toContain(part);
  });

  it('counts a repeated action on one line instead of filling the list with it', () => {
    const at = (s: number) => new Date(2026, 0, 2, 14, 5, s);
    const { push: record } = useAgentActivityStore.getState();
    for (const s of [1, 2, 3]) record([action(REAL)], at(s).getTime());
    record([action(DEMO)], at(4).getTime());
    render(<ActivityLogPanel />);
    const rows = screen.getAllByTestId('activity-row');
    expect(rows).toHaveLength(2);
    expect(rows[1]).toHaveTextContent(`3 times since ${clockTime(at(1).getTime())}`);
    expect(rows[1]).toHaveTextContent(at(3).toLocaleTimeString());
    expect(rows[0]).not.toHaveTextContent('times since');
  });

  it('marks a demo agent also where the list is narrowed to it', () => {
    render(<ActivityLogPanel filter={{ wireId: DEMO, name: 'Architect' }} />);
    expect(screen.getByText(/^Only Architect/)).toHaveTextContent('Only Architect demo');
  });
});
