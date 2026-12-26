// agents-4: the pill and the panel count what is on screen, and a clicked marker selects its agent.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, cleanup, act, within } from '@testing-library/react';

vi.mock('../../../bots/agentDemo', () => ({ useAgentDemo: () => ({ running: true, error: null, busy: false, toggle: vi.fn() }) }));
const roster = vi.hoisted(() => ({ agents: [] as unknown[] }));
const polls = vi.hoisted(() => ({ sourceSilent: null as { lastAnswer: string; everySource: boolean } | null, error: null as Error | null }));
vi.mock('../../../bots/contexts/BotsDataContext', () => ({ useBotsDataOptional: () => ({ botsData: roster, pollingStatus: polls }) }));
vi.mock('../../../bots/components/AgentDetailPanel', () => ({ AgentDetailPanel: () => <div data-testid="detail" /> }));
vi.mock('../../../bots/chain/ChainPaymentsPanel', () => ({ ChainPaymentsPanel: () => <div /> }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: vi.fn(async () => ({})) } }));
vi.mock('../../../graph/managers/graphDataManager', () => ({
  graphDataManager: { getLastGraphData: () => null, onGraphDataChange: () => () => {} },
}));

import { AgentOpsSurface } from '../AgentOpsSurface';
import { useControlCenterUI } from '../../state/useControlCenterUI';
import { useAgentTargetStore } from '../../../../store/agentTargetStore';
import { reportNameless } from '../../../bots/namedAgents';
import { useSelectedAgent } from '../../../bots/selectedAgentStore';
import { agentMarkerSelection } from '../../../bots/agentSelection';

const demoIds = [1, 2, 3, 4, 5, 6].map(n => 0x8000d000 + n);

describe('Agent Ops with demo agents and an empty roster', () => {
  beforeEach(() => { roster.agents = []; useAgentTargetStore.getState().clear(); });
  afterEach(cleanup);

  it('counts the agents on screen and selects a clicked marker', () => {
    render(<AgentOpsSurface />);
    act(() => useAgentTargetStore.getState().pushActions(
      demoIds.map(id => ({ sourceAgentId: id, targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 })),
    ));
    expect(screen.getByTestId('agent-ops-toggle')).toHaveTextContent('6');

    act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
        detail: agentMarkerSelection(demoIds[0], undefined, undefined),
      }));
    });
    expect(screen.getByRole('button', { name: /Architect/, pressed: true })).toBeInTheDocument();
    expect(screen.queryByTestId('detail')).toBeNull();
    expect(screen.getByTestId('agent-ops-panel')).toHaveTextContent('cannot be stopped from here');
  });

  it('says how many agents on the graph have no name there, and tells the graph which one is selected', () => {
    render(<AgentOpsSurface />);
    expect(screen.queryByTestId('agents-nameless')).toBeNull();
    act(() => { reportNameless(demoIds[0], true); reportNameless(demoIds[1], true); });
    expect(screen.getByTestId('agents-nameless')).toHaveTextContent('2 more without a name on the graph');
    act(() => { reportNameless(demoIds[0], false); reportNameless(demoIds[1], false); });
    act(() => useAgentTargetStore.getState().pushActions([{ sourceAgentId: demoIds[2], targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }]));
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: agentMarkerSelection(demoIds[2], undefined, undefined) })); });
    expect(useSelectedAgent.getState().wireId).toBe(demoIds[2]);
  });

  it('a selected agent does not take the place of a panel somebody works in', () => {
    render(<AgentOpsSurface />);
    act(() => useControlCenterUI.getState().setCornerPanel('left', 'governance'));
    act(() => useAgentTargetStore.getState().pushActions([{ sourceAgentId: demoIds[1], targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }]));
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: agentMarkerSelection(demoIds[1], undefined, undefined) })); });
    expect(useControlCenterUI.getState().cornerPanel.left).toBe('governance');
    act(() => useControlCenterUI.getState().setCornerPanel('left', null));
    expect(useSelectedAgent.getState().wireId).toBe(demoIds[1]);
  });

  it('says beside the count that the source or the roster does not answer, the panel closed', () => {
    const { rerender } = render(<AgentOpsSurface />);
    expect(screen.queryByTestId('agents-notice')).toBeNull();
    polls.sourceSilent = { lastAnswer: '2026-12-01T00:00:00Z', everySource: true };
    rerender(<AgentOpsSurface />);
    expect(screen.getByTestId('agent-ops-toggle')).toHaveTextContent(/Agents as of .*, source not answering/);
    polls.sourceSilent = null;
    polls.error = new Error('503');
    rerender(<AgentOpsSurface />);
    expect(screen.getByTestId('agent-ops-toggle')).toHaveTextContent('Agent roster not available');
    polls.error = null;
  });

  it('selects the marker clicked, not a roster agent that shares its name', () => {
    roster.agents = [{ id: 'task-9', wireId: 0x02000009, name: 'Architect', type: 'architect', status: 'active' }];
    render(<AgentOpsSurface />);
    act(() => useAgentTargetStore.getState().pushActions(
      [{ sourceAgentId: demoIds[0], targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }],
    ));
    act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
        detail: agentMarkerSelection(demoIds[0], undefined, 'Architect'),
      }));
    });
    expect(screen.getByRole('button', { name: /Architect demo/, pressed: true })).toBeInTheDocument();
  });

  it('does not fall back to steering another agent when the selected one leaves', () => {
    roster.agents = [
      { id: 'task-1', wireId: 0x02000001, name: 'First', type: 'coder', status: 'active' },
      { id: 'task-2', wireId: 0x02000002, name: 'Second', type: 'coder', status: 'active' },
    ];
    const { rerender } = render(<AgentOpsSurface />);
    act(() => { screen.getByTestId('agent-ops-toggle').click(); });
    act(() => { screen.getByRole('button', { name: /^Second/ }).click(); });
    expect(screen.getByTestId('detail')).toBeInTheDocument();
    roster.agents = roster.agents.slice(0, 1);
    rerender(<AgentOpsSurface />);
    act(() => useAgentTargetStore.getState().clear());
    expect(screen.queryByTestId('detail')).toBeNull();
    expect(screen.getByTestId('agent-ops-panel')).toHaveTextContent('The selected agent has left');
  });

  it('puts who is at work and what they did before the figures, and keeps the graph out from under itself', () => {
    render(<AgentOpsSurface />);
    act(() => { screen.getByTestId('agent-ops-toggle').click(); });
    const panel = screen.getByTestId('agent-ops-panel');
    expect(panel).toHaveAttribute('data-scene-occluder');
    const headings = within(panel).getAllByRole('heading', { level: 3 }).map(h => h.textContent);
    expect(headings).toEqual(['At work (0 of 0)', 'Activity', 'Figures']);
  });
});
