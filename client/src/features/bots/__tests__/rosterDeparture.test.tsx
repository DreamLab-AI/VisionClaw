// agents-2: the desktop roster follows /bots/data down as well as up.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React from 'react';
import { render, screen, act, cleanup } from '@testing-library/react';

const api = vi.hoisted(() => ({ getData: vi.fn(), post: vi.fn(), get: vi.fn() }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));
vi.mock('../../../telemetry/AgentTelemetry', () => ({ agentTelemetry: { logAgentAction: vi.fn() } }));

import { BotsDataProvider, useBotsData } from '../contexts/BotsDataContext';

const node = (id: number, name: string, status = 'active') => ({
  id, metadataId: `task-${id}`, label: name, metadata: { agent_type: 'coder', status },
});

let roster: ReturnType<typeof node>[] = [];
const Probe = () => (
  <div data-testid="roster">{useBotsData().botsData?.agents.map(a => `${a.name}:${a.status}`).join(',')}</div>
);
const tick = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const shown = () => screen.getByTestId('roster').textContent;

describe('desktop roster departures', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    api.getData.mockImplementation(async (url: string) =>
      url === '/bots/data' ? { success: true, nodes: roster, edges: [] } : { connected: true });
  });
  afterEach(() => { cleanup(); vi.useRealTimers(); });

  it('follows status changes and departures, down to an empty roster', async () => {
    roster = [node(1, 'a'), node(2, 'b')];
    render(<BotsDataProvider><Probe /></BotsDataProvider>);
    await tick(100);
    expect(shown()).toBe('a:active,b:active');

    roster = [node(1, 'a', 'idle'), node(2, 'b')];
    await tick(16_000);
    expect(shown()).toBe('a:idle,b:active');

    roster = [node(1, 'a', 'idle')];
    await tick(16_000);
    expect(shown()).toBe('a:idle');

    roster = [];
    await tick(16_000);
    expect(shown()).toBe('');
  });
});
