// What the Rust producers really send: constants in place of measurements, container-wide telemetry and
// `{:?}` task states. None of it may reach the analyst as an agent's own figure.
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

  it('Management API: health and workload are constants, CPU and memory are the container\'s', () => {
    const a = agent({ status: 'Running', health: '1', workload: '0.8', cpu_usage: '42.5', memory_usage: '2048' });
    expect([a.health, a.workload]).toEqual([undefined, undefined]);
    ctx.agents = [a];
    render(<AgentDetailPanel />);
    expect(screen.queryByText('Health')).toBeNull();
    expect(screen.queryByText('CPU Usage')).toBeNull();
    expect(screen.getByText('Container CPU').parentElement).toHaveTextContent('42.5%');
    expect(screen.getByText('Container Memory').parentElement).toHaveTextContent('2048.0 MB');
  });

  it.each([
    ['MCP', { cpu_usage: '25', memory_usage: '35', health: '100', workload: '0.5' }],
    ['REST', { cpu_usage: '50', memory_usage: '30', health: '90', workload: '0.7' }],
  ])('%s: the defaults for an agent that reported nothing are dropped', (_, figures) => {
    const a = agent(figures);
    expect([a.cpuUsage, a.memoryUsage, a.health, a.workload]).toEqual([undefined, undefined, undefined, undefined]);
  });

  it('keeps figures that were measured', () => {
    const a = agent({ cpu_usage: '12', memory_usage: '35', health: '100', workload: '0.5' });
    expect([a.cpuUsage, a.memoryUsage, a.health, a.workload]).toEqual([12, 35, 100, 0.5]);
  });

  it('drops the zero age MCP agents get from being stamped at every poll', () => {
    const a = agent({ age: '0', created_at: '2026-12-23T00:00:00Z' });
    expect([a.age, a.createdAt]).toEqual([undefined, undefined]);
  });

  it('shows workload, a 0-1 fraction on the wire, as a percentage', () => {
    render(<AgentList rows={[row({ cpu_usage: '12', workload: '0.6' }, 'working')]} />);
    expect(screen.getByTestId('agent-row')).toHaveTextContent('workload 60%');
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
