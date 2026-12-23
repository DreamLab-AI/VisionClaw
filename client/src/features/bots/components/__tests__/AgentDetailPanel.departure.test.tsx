// The panel holds the Interrupt button, so the agent it acts on must never change by itself.
import React from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, screen, cleanup } from '@testing-library/react';

const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../../contexts/BotsDataContext', () => ({ useBotsData: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { post: vi.fn(), get: vi.fn() } }));

import { AgentDetailPanel } from '../AgentDetailPanel';

const agent = (n: number, status = 'active') => ({ id: `task-${n}`, name: `Agent ${n}`, type: 'coder', status });

describe('AgentDetailPanel when the roster changes', () => {
  afterEach(cleanup);

  it('offers nothing to interrupt once its agent has gone, rather than the next one', () => {
    ctx.agents = [agent(1), agent(2)];
    const { rerender } = render(<AgentDetailPanel />);
    expect(screen.getByRole('heading', { name: 'Agent 1' })).toBeInTheDocument();
    ctx.agents = [agent(2)];
    rerender(<AgentDetailPanel />);
    expect(screen.queryByText('Interrupt / Stop Agent')).toBeNull();
    expect(screen.getByText('Select an agent to view details')).toBeInTheDocument();
  });

  it('stays on its agent when another sorts ahead of it', () => {
    ctx.agents = [agent(2)];
    const { rerender } = render(<AgentDetailPanel />);
    ctx.agents = [agent(1), agent(2)];
    rerender(<AgentDetailPanel />);
    expect(screen.getByRole('heading', { name: 'Agent 2' })).toBeInTheDocument();
  });

  it('draws a visible dot for an idle agent', () => {
    ctx.agents = [agent(1, 'idle')];
    render(<AgentDetailPanel />);
    expect(screen.getByTestId('agent-state-dot').style.background).not.toBe('');
  });
});
