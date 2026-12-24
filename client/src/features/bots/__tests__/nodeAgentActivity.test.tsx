// What an analyst asks of a node: who touched it, what did they do, and when.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, cleanup, act } from '@testing-library/react';

vi.mock('../contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => ({ botsData: { agents: [{ id: 'task-1', wireId: 0x02000005, name: 'Indexer', type: 'coder', status: 'active' }] } }),
}));

import { NodeDetailPanel } from '../../graph/components/NodeDetailPanel';
import { activityRuns, runsOnNode, RUN_PAUSE_MS } from '../activityRuns';
import { ActivityLogPanel } from '../components/ActivityLogPanel';
import { clockTime } from '../../../utils/clockTime';
import { AGENT_ACTIVITY_LIMIT, useAgentActivityStore } from '../agentActivityStore';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { AgentActionType } from '../../../services/binaryProtocol/frameTypes';

const REAL = 0x82000005;
const DEMO = 0x8000d001;
const at = (s: number) => new Date(2026, 0, 2, 14, 5, s).getTime();
const act23 = (sourceAgentId: number, targetNodeId: number, actionType = AgentActionType.Update) =>
  ({ sourceAgentId, targetNodeId, actionType, timestamp: 1, durationMs: 0 });
const entries = () => useAgentActivityStore.getState().entries;

beforeEach(() => { useAgentActivityStore.getState().clear(); useAgentTargetStore.getState().clear(); });
afterEach(cleanup);

describe('activity runs', () => {
  it('joins the same action in a row and keeps apart what differs; another agent in between ends nothing', () => {
    const { push } = useAgentActivityStore.getState();
    push([act23(REAL, 7)], at(1));
    push([act23(REAL, 7)], at(2));
    push([act23(DEMO, 7)], at(3));
    push([act23(REAL, 7)], at(4));
    push([act23(REAL, 7, AgentActionType.Delete)], at(5));
    expect(activityRuns(entries()).map(r => [r.entry.sourceAgentId, r.count, r.since, r.entry.ts])).toEqual([
      [REAL, 1, at(5), at(5)], [REAL, 3, at(1), at(4)], [DEMO, 1, at(3), at(3)],
    ]);
  });

  it('keeps the key of a run while it grows', () => {
    const { push } = useAgentActivityStore.getState();
    push([act23(REAL, 7)], at(1));
    const [before] = activityRuns(entries());
    push([act23(REAL, 7)], at(2));
    expect(activityRuns(entries())[0].key).toBe(before.key);
  });

  it('finds a node whether or not the wire id carries type bits', () => {
    useAgentActivityStore.getState().push([act23(REAL, 7), act23(REAL, 0x40000007), act23(REAL, 8), act23(REAL, 0)], at(1));
    expect(runsOnNode(activityRuns(entries()), '7')).toHaveLength(2);
    expect(runsOnNode(activityRuns(entries()), '0')).toHaveLength(0);
  });

  it('ends a run at a long pause', () => {
    const { push } = useAgentActivityStore.getState();
    for (const t of [0, RUN_PAUSE_MS, 2 * RUN_PAUSE_MS + 1]) push([act23(REAL, 7)], at(1) + t);
    expect(activityRuns(entries()).map(r => r.count)).toEqual([1, 2]);
  });
});

describe('the node panel', () => {
  const show = (nodeId: string) => {
    render(<NodeDetailPanel embedded />);
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId, label: 'Plan', connections: [], metadata: {} } })); });
  };

  it('says which agents did what to the node, and when', () => {
    useAgentActivityStore.getState().push([act23(DEMO, 7, AgentActionType.Query)], at(1));
    useAgentActivityStore.getState().push([act23(REAL, 7)], at(2));
    useAgentActivityStore.getState().push([act23(REAL, 7)], at(3));
    show('7');
    const rows = screen.getAllByTestId('node-activity-row').map(r => r.textContent);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toBe(`Indexer updated it 2 times, last at ${clockTime(at(3))}`);
    expect(rows[1]).toMatch(/^Architect .*queried it at /i);
  });

  it('marks a demo agent, shows five lines and counts only the rest as older', () => {
    const { push } = useAgentActivityStore.getState();
    for (let i = 0; i < 7; i++) push([act23(DEMO, 7, i % 2 ? AgentActionType.Query : AgentActionType.Update)], at(i));
    show('7');
    const rows = screen.getAllByTestId('node-activity-row');
    expect(rows).toHaveLength(5);
    expect(rows[0].textContent).toMatch(/Architect\s+demo/i);
    expect(screen.getByText('2 older in the Agents panel.')).toBeTruthy();
  });

  it('counts as the list does, also when the agent went elsewhere in between', () => {
    const { push } = useAgentActivityStore.getState();
    [7, 7, 9, 7].forEach((node, i) => push([act23(REAL, node)], at(i)));
    show('7');
    const inPanel = screen.getAllByTestId('node-activity-row').map(r => / (\d+) times/.exec(r.textContent!)?.[1] ?? '1');
    cleanup();
    render(<ActivityLogPanel />);
    const inList = screen.getAllByTestId('activity-row').map(r => / (\d+) times/.exec(r.textContent!)?.[1] ?? '1');
    expect(inPanel).toEqual(['1', '2']);
    expect(inList).toEqual(['1', '1', '2']);
  });

  it('says that older actions are not kept, once some are not', () => {
    const { push } = useAgentActivityStore.getState();
    push([act23(REAL, 7)], at(0));
    show('7');
    expect(screen.queryByText(/not kept/)).toBeNull();
    cleanup();
    push(Array.from({ length: AGENT_ACTIVITY_LIMIT }, () => act23(REAL, 7)), at(1));
    show('7');
    expect(screen.getByText(/last 200 actions of all agents/)).toBeTruthy();
    cleanup();
    render(<ActivityLogPanel />);
    expect(screen.getByText(/last 200 actions of all agents/)).toBeTruthy();
  });

  it('marks the card of a demo agent, not that of a page with an id in the same range', () => {
    const card = (nodeId: string, metadata: object) => {
      render(<NodeDetailPanel embedded />);
      act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId, label: 'Architect', connections: [], metadata } })); });
      return screen.getByRole('heading', { level: 2 }).textContent;
    };
    expect(card(String(DEMO), { node_type: 'agent' })).toBe('Architect demo');
    cleanup();
    expect(card(String(DEMO & 0xffff), {})).toBe('Architect');
  });

  it('says nothing about agents on a node none has touched', () => {
    useAgentActivityStore.getState().push([act23(REAL, 7)], at(1));
    show('8');
    expect(screen.queryByRole('region', { name: 'Agent activity on this node' })).toBeNull();
  });
});
