// agents-4: a figure is shown only when a producer sent it. Absent is never zero.
import { describe, it, expect, vi, afterEach } from 'vitest';
import React from 'react';
import { render, screen, cleanup } from '@testing-library/react';

const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => ({ botsData: { agents: ctx.agents, tokenCount: 0 } }),
  useBotsData: () => ({ botsData: { agents: ctx.agents, tokenCount: 0 } }),
}));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: vi.fn(async () => ({})) } }));

import { transformAgentData } from '../hooks/useAgentPolling';
import { computeSwarmSummary } from '../swarmObservability';
import { SwarmObservabilityPanel } from '../components/SwarmObservabilityPanel';
import { AgentDetailPanel } from '../components/AgentDetailPanel';

const bare = () => transformAgentData({
  nodes: [{ id: 5, metadataId: 't', label: 'Bare', metadata: { agent_type: 'coder' } }], edges: [],
}).agents;

describe('unknown agent figures', () => {
  afterEach(cleanup);

  it('leaves absent fields absent', () => {
    const [a] = bare();
    expect(a.status).toBe('unknown');
    for (const k of ['health', 'cpuUsage', 'memoryUsage', 'workload', 'tokens', 'createdAt', 'age'] as const) {
      expect(a[k], k).toBeUndefined();
    }
    const s = computeSwarmSummary({ agents: [a], tokenCount: 0 });
    expect([s.successRatePct, s.totalTokens, s.totalTasks, s.completedTasks]).toEqual([undefined, undefined, undefined, undefined]);
  });

  it('draws no success, token, task or health figure without one', () => {
    ctx.agents = bare();
    render(<><SwarmObservabilityPanel /><AgentDetailPanel /></>);
    for (const label of ['Success', 'Tokens', 'Tasks', 'Token Usage', 'Task Activity', 'CPU Usage', 'Memory Usage', 'Health']) {
      expect(screen.queryByText(label), label).toBeNull();
    }
    expect(document.body.textContent).not.toMatch(/\b0(\.0)?%/);
    expect(document.body.textContent).not.toMatch(/NaN|undefined/);
  });

  it('draws them when a producer sends them', () => {
    ctx.agents = [{ id: 't', name: 'Full', type: 'coder', status: 'active', tokens: 1200, tasksActive: 1, tasksCompleted: 3, memoryUsage: 128 }];
    render(<><SwarmObservabilityPanel /><AgentDetailPanel /></>);
    expect(screen.getByText('Success')).toBeInTheDocument();
    expect(screen.getByText('3/4')).toBeInTheDocument();
    expect(screen.getByText('128.0 MB')).toBeInTheDocument();
  });
});
