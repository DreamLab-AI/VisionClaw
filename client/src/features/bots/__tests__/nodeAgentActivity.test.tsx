// What an analyst asks of a node: who touched it, what did they do, and when.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, cleanup, act } from '@testing-library/react';

vi.mock('../contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => ({ botsData: { agents: [{ id: 'task-1', wireId: 0x02000005, name: 'Indexer', type: 'coder', status: 'active' }] } }),
}));

import { NodeDetailPanel } from '../../graph/components/NodeDetailPanel';
import { activityOnNode, activityRuns } from '../activityRuns';
import { useAgentActivityStore } from '../agentActivityStore';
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
  it('joins the same action in a row and keeps apart what differs or was interrupted', () => {
    const { push } = useAgentActivityStore.getState();
    push([act23(REAL, 7)], at(1));
    push([act23(REAL, 7)], at(2));
    push([act23(DEMO, 7)], at(3));
    push([act23(REAL, 7)], at(4));
    push([act23(REAL, 7, AgentActionType.Delete)], at(5));
    expect(activityRuns(entries()).map(r => [r.entry.sourceAgentId, r.count, r.since, r.entry.ts])).toEqual([
      [REAL, 1, at(5), at(5)], [REAL, 1, at(4), at(4)], [DEMO, 1, at(3), at(3)], [REAL, 2, at(1), at(2)],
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
    expect(activityOnNode(entries(), '7')).toHaveLength(2);
    expect(activityOnNode(entries(), '0')).toHaveLength(0);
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
    expect(rows[0]).toBe(`Indexer updated it 2 times, last at ${new Date(at(3)).toLocaleTimeString()}`);
    expect(rows[1]).toMatch(/^Architect .*queried it at /i);
  });

  it('says nothing about agents on a node none has touched', () => {
    useAgentActivityStore.getState().push([act23(REAL, 7)], at(1));
    show('8');
    expect(screen.queryByRole('region', { name: 'Agent activity on this node' })).toBeNull();
  });
});
