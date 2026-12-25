// A roster whose source went away keeps its last agents: the desktop says how old they are.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React from 'react';
import { render, screen, act, cleanup } from '@testing-library/react';

const api = vi.hoisted(() => ({ getData: vi.fn(), post: vi.fn(), get: vi.fn() }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));
vi.mock('../../../telemetry/AgentTelemetry', () => ({ agentTelemetry: { logAgentAction: vi.fn() } }));

import { BotsDataProvider, useBotsData } from '../contexts/BotsDataContext';
import { SwarmObservabilityPanel } from '../components/SwarmObservabilityPanel';
import { rosterNotice, sourceSilenceText, type SourceSilence } from '../sourceSilence';

const at = new Date(2026, 11, 25, 12, 3);
const clock = at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
const silence = (lastAnswer: string | null, everySource = true): SourceSilence => ({ lastAnswer, everySource });

describe('the words', () => {
  it('say how old the agents are', () => {
    const said = (s: SourceSilence | null | undefined, now = at) => sourceSilenceText(s, now);
    expect([said(null), said(undefined)]).toEqual([undefined, undefined]);
    expect(said(silence(at.toISOString()))).toBe(`Agents as of ${clock}, source not answering`);
    expect(said(silence(at.toISOString()), new Date(2026, 11, 26, 9))).toBe(`Agents as of ${at.toLocaleDateString()} ${clock}, source not answering`);
    expect(said(silence(null))).toBe('Agent source not answering');
    expect(said(silence('soon'))).toBe('Agent source not answering');
  });

  it('do not call the agents of the other source old', () => {
    expect(sourceSilenceText(silence(at.toISOString(), false), at)).toBe(`One agent source not answering since ${clock}`);
    expect(sourceSilenceText(silence(null, false), at)).toBe('One agent source not answering');
  });
});

const Notice = () => <p data-testid="notice">{rosterNotice(useBotsData().pollingStatus)}</p>;

describe('the panel', () => {
  let body: Record<string, unknown>;
  const node = { id: 1, metadataId: 't', label: 'Coder', metadata: { agent_type: 'coder', status: 'Running', age: '61000' } };
  const tick = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  const told = () => screen.queryByTestId('agent-source-silent')?.textContent;

  beforeEach(() => {
    vi.useFakeTimers({ now: at });
    api.getData.mockImplementation(async (url: string) => (url === '/bots/data' ? { success: true, data: body } : {}));
  });
  afterEach(() => { cleanup(); vi.useRealTimers(); });

  it('says so while the source is silent, with agents or without, and stops when it answers', async () => {
    body = { nodes: [node], edges: [], sourceSilent: null };
    render(<BotsDataProvider><SwarmObservabilityPanel /></BotsDataProvider>);
    await tick(100);
    expect(told()).toBeUndefined();

    body = { ...body, sourceSilent: silence(at.toISOString()) };
    await tick(16_000);
    expect(told()).toBe(`Agents as of ${clock}, source not answering`);
    expect(screen.getByText('Coder')).toBeInTheDocument();

    body = { nodes: [], edges: [], sourceSilent: silence(null) };
    await tick(16_000);
    expect(told()).toBe('Agent source not answering');

    body = { nodes: [node], edges: [] };
    await tick(16_000);
    expect(told()).toBeUndefined();
  });

  it('keeps the last list when the roster itself fails, and says so', async () => {
    body = { nodes: [node], edges: [], sourceSilent: null };
    render(<BotsDataProvider><SwarmObservabilityPanel /><Notice /></BotsDataProvider>);
    await tick(100);
    expect(screen.getByTestId('notice')).toBeEmptyDOMElement();

    api.getData.mockImplementation(async (url: string) => { if (url === '/bots/data') throw new Error('503'); return {}; });
    await tick(16_000);
    expect(screen.getByText('Coder')).toBeInTheDocument();
    expect(screen.getByTestId('roster-unavailable')).toHaveTextContent('Roster records shown are the last received');
    expect(screen.getByTestId('notice')).toHaveTextContent(`Agents as of ${clock}, roster not available`);
  });

  it('knows no time when no list ever came', () => {
    expect(rosterNotice({ error: new Error('503'), lastUpdate: 0 })).toBe('Agent roster not available');
  });
});
