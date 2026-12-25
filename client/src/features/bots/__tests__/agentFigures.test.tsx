// What the Rust producers really send: only the figures their source told, and `{:?}` task states.
import { describe, it, expect, vi, afterEach } from 'vitest';
import React from 'react';
import { render, screen, cleanup } from '@testing-library/react';

const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => ({ botsData: { agents: ctx.agents } }),
  useBotsData: () => ({ botsData: { agents: ctx.agents } }),
}));

import { transformAgentData } from '../hooks/useAgentPolling';
import { buildAgentRows, isActiveState } from '../agentRows';
import { AgentDetailPanel } from '../components/AgentDetailPanel';
import { AgentList } from '../components/AgentList';
import { SystemHealthPanel } from '../components/SystemHealthPanel';

const WIRE = 0x82000005;
const agent = (metadata: Record<string, string>) => transformAgentData({
  nodes: [{ id: 0x02000005, metadataId: 't', label: 'A', metadata: { agent_type: 'coder', status: 'active', ...metadata } }], edges: [],
}).agents[0];
const registry = (state?: 'working' | 'done') => ({
  targets: new Map<number, number>(), seenAt: new Map(state ? [[WIRE, 1000]] : []),
  agents: new Map(state ? [[WIRE, { state }]] : []),
});
const row = (metadata: Record<string, string>, state?: 'working' | 'done') =>
  buildAgentRows([agent(metadata)], registry(state), [], 2000)[0];

describe('figures from the real producers', () => {
  afterEach(cleanup);

  it('a Management API task has an age and no other figure', () => {
    const a = agent({ status: 'Running', age: '61000', created_at: '2026-12-25T07:00:00Z' });
    expect([a.cpuUsage, a.memoryUsage, a.health, a.workload, a.tokens]).toEqual(Array(5).fill(undefined));
    ctx.agents = [a];
    render(<><AgentDetailPanel /><AgentList rows={[row({ status: 'Running' }, 'working')]} /></>);
    for (const label of ['Health', 'Success Rate', 'CPU Usage', 'Memory Usage', 'Token Usage']) {
      expect(screen.queryByText(label), label).toBeNull();
    }
    expect(document.body.textContent).toMatch(/Agent Age: 1m/);
    expect(document.body.textContent).not.toMatch(/%|NaN|undefined|null/);
  });

  it.each([[25, 35, 100, 0.5], [50, 30, 90, 0.7], [0, 0, 1, 0.8]])('a figure that was told is shown, whatever it is: %s %s %s %s', (cpu, memory, health, workload) => {
    const a = agent({ cpu_usage: `${cpu}`, memory_usage: `${memory}`, health: `${health}`, workload: `${workload}`, tokens: '12' });
    expect([a.cpuUsage, a.memoryUsage, a.health, a.workload, a.tokens]).toEqual([cpu, memory, health, workload, 12]);
  });

  it('a new agent has an age of zero, one nobody dated has none', () => {
    expect(agent({ age: '0', created_at: '2026-12-23T00:00:00Z' })).toMatchObject({ age: 0, createdAt: '2026-12-23T00:00:00Z' });
    expect([agent({}).age, agent({}).createdAt]).toEqual([undefined, undefined]);
  });

  it('shows workload, a 0-1 fraction on the wire, as a percentage', () => {
    render(<AgentList rows={[row({ cpu_usage: '12', workload: '0.6' }, 'working')]} />);
    expect(screen.getByTestId('agent-row')).toHaveTextContent('workload 60%');
  });
});

describe('the averages of the health panel', () => {
  afterEach(cleanup);
  const text = (agents: unknown[]) => { ctx.agents = agents; render(<SystemHealthPanel />); return document.body.textContent; };

  it('are unknown when no agent told the figure', () => {
    expect(text([agent({})])).toMatch(/Overall HealthunknownCPU UsageunknownMemory Usageunknown/);
  });
  it('are over the agents that told it', () => {
    expect(text([agent({}), agent({ health: '80' })])).toMatch(/Overall Health80\.0%/);
  });
});

describe('states from the real producers', () => {
  it('counts a Running task as active', () => {
    expect(isActiveState(row({ status: 'Running' }, 'working').state)).toBe(true);
    expect(isActiveState(row({ status: 'Running' }).state)).toBe(true);
  });

  it('does not hide a failure behind the done frame the server sends for it', () => {
    expect(row({ status: 'Failed' }, 'done').state).toBe('failed');
    expect(isActiveState('failed')).toBe(false);
  });

  it('does not call a stopped task working', () => {
    expect(row({ status: 'Stopped' }, 'working').state).toBe('stopped');
  });
});
