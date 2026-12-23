// agents-4: the pill and the panel count what is on screen, and a clicked marker selects its agent.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, cleanup, act } from '@testing-library/react';

vi.mock('../../../bots/agentDemo', () => ({ useAgentDemo: () => ({ running: true, error: null, busy: false, toggle: vi.fn() }) }));
vi.mock('../../../bots/contexts/BotsDataContext', () => ({ useBotsDataOptional: () => ({ botsData: { agents: [] } }) }));
vi.mock('../../../bots/components/AgentDetailPanel', () => ({ AgentDetailPanel: () => <div data-testid="detail" /> }));
vi.mock('../../../bots/chain/ChainPaymentsPanel', () => ({ ChainPaymentsPanel: () => <div /> }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: vi.fn(async () => ({})) } }));
vi.mock('../../../graph/managers/graphDataManager', () => ({
  graphDataManager: { getLastGraphData: () => null, onGraphDataChange: () => () => {} },
}));

import { AgentOpsSurface } from '../AgentOpsSurface';
import { useAgentTargetStore } from '../../../../store/agentTargetStore';
import { agentMarkerSelection } from '../../../bots/agentSelection';

const demoIds = [1, 2, 3, 4, 5, 6].map(n => 0x8000d000 + n);

describe('Agent Ops with demo agents and an empty roster', () => {
  beforeEach(() => useAgentTargetStore.getState().clear());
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
    expect(screen.getByTestId('agent-ops-panel')).toHaveTextContent('nothing to steer');
  });
});
