// The provider must not restart the poll loop each time it renders: a restart polls at once, so a render
// caused by a failed poll would turn the backoff into a tight loop.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React from 'react';
import { render, act, cleanup } from '@testing-library/react';

const api = vi.hoisted(() => ({ getData: vi.fn(), post: vi.fn(), get: vi.fn() }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));
vi.mock('../../../telemetry/AgentTelemetry', () => ({ agentTelemetry: { logAgentAction: vi.fn() } }));

import { BotsDataProvider } from '../contexts/BotsDataContext';

const polls = () => api.getData.mock.calls.filter(([url]) => url === '/bots/data').length;
const minute = () => act(async () => { for (let i = 0; i < 60; i++) await vi.advanceTimersByTimeAsync(1000); });

describe('poll cadence through the provider', () => {
  beforeEach(() => { vi.useFakeTimers(); api.getData.mockReset(); });
  afterEach(() => { cleanup(); vi.useRealTimers(); });

  it('backs off while the server refuses', async () => {
    api.getData.mockImplementation(async (url: string) => {
      if (url === '/bots/data') throw new Error('401');
      return { connected: false };
    });
    render(<BotsDataProvider><i /></BotsDataProvider>);
    await minute();
    // 0, 2, 6, 14 and 30 s.
    expect(polls()).toBeLessThanOrEqual(6);
  });

  it('keeps the configured interval while a figure changes on every poll', async () => {
    let age = 0;
    api.getData.mockImplementation(async (url: string) => (url === '/bots/data'
      ? { nodes: [{ id: 1, metadataId: 't', label: 'a', metadata: { agent_type: 'coder', status: 'active', age: String(age += 1000) } }], edges: [] }
      : { connected: true }));
    render(<BotsDataProvider><i /></BotsDataProvider>);
    await minute();
    expect(polls()).toBeLessThanOrEqual(8);
  });
});
