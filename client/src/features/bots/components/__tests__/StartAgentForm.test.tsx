// The route behind the form starts another agent. The panel must not read as if the selected one got the text.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen, fireEvent, cleanup, within } from '@testing-library/react';

const api = vi.hoisted(() => ({ post: vi.fn(), get: vi.fn() }));
const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../../contexts/BotsDataContext', () => ({ useBotsData: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));

import { endSession } from '../../../../services/session';
import { AgentDetailPanel } from '../AgentDetailPanel';

const alpha = { id: 'task-1', name: 'Alpha', type: 'coder', status: 'active', swarmId: 'swarm-a' };
const beta = { id: 'task-2', name: 'Beta', type: 'coder', status: 'active' };
const form = () => screen.getByRole('region', { name: 'Start a new agent' });
const box = () => screen.getByRole('textbox', { name: 'Task for the new agent' });
const tick = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const start = async () => {
  fireEvent.change(box(), { target: { value: 'sort the notes' } });
  fireEvent.click(within(form()).getByRole('button', { name: 'Start a new researcher' }));
  await tick(0);
};

describe('starting an agent from the panel of another', () => {
  beforeEach(() => { vi.useFakeTimers(); api.post.mockReset(); api.get.mockReset(); endSession(); sessionStorage.clear(); ctx.agents = [alpha]; });
  afterEach(() => { cleanup(); vi.useRealTimers(); });

  it('says that a new agent gets the text, and that the selected one does not', () => {
    render(<AgentDetailPanel />);
    expect(form()).toHaveTextContent('This starts another agent, a researcher, with the text below.');
    expect(box()).toHaveAccessibleDescription(/Agents already at work do not get it, nor does the selected one\./);
    expect(form()).not.toHaveTextContent(/Alpha|swarm|steer|priority/i);
  });

  it('asks for the type it shows, and for nothing the server would ignore', async () => {
    api.post.mockResolvedValue({ data: { taskId: 't-9' } });
    render(<AgentDetailPanel />);
    await start();
    expect(api.post.mock.calls).toEqual([['/bots/submit-task', { task: 'sort the notes', agentType: 'researcher', orderId: expect.stringMatching(/^[0-9a-f]{32}$/) }]]);
    expect(form()).toHaveTextContent('A new researcher has started on this task.');
    expect(form()).not.toHaveTextContent('%');
  });

  it.each([
    ['completed', 'The new agent has finished.'],
    ['failed', 'The new agent failed.'],
    ['stopped', 'The new agent was stopped.'],
  ])('says how it ended: %s', async (status, words) => {
    api.post.mockResolvedValue({ data: { taskId: 't-9' } });
    api.get.mockResolvedValue({ data: { status } });
    render(<AgentDetailPanel />);
    await start();
    await tick(2_000);
    expect(form()).toHaveTextContent(words);
    await tick(10_000);
    expect(api.get).toHaveBeenCalledTimes(1);
  });

  it('gives the box back when nobody can say any more what became of it', async () => {
    api.post.mockResolvedValue({ data: { taskId: 't-9' } });
    api.get.mockRejectedValue(new Error('404'));
    render(<AgentDetailPanel />);
    await start();
    expect(box()).toBeDisabled();
    await tick(2_000);
    expect(form()).toHaveTextContent('No more news of the new agent here.');
    expect(box()).toBeEnabled();
  });

  it('keeps the text while the roster empties', () => {
    const { rerender } = render(<AgentDetailPanel />);
    fireEvent.change(box(), { target: { value: 'half a sentence' } });
    ctx.agents = [];
    rerender(<AgentDetailPanel />);
    expect(box()).toHaveValue('half a sentence');
  });
});

describe('stopping an agent', () => {
  beforeEach(() => { api.post.mockReset(); ctx.agents = [alpha, beta]; });
  afterEach(cleanup);

  it('says whom it stops, and is not offered once that agent has finished', () => {
    const { rerender } = render(<AgentDetailPanel />);
    expect(screen.getByRole('button', { name: 'Stop this agent' }))
      .toHaveAccessibleDescription('Ends the task of Alpha for good. No other agent is stopped.');
    ctx.agents = [{ ...alpha, status: 'completed' }, beta];
    rerender(<AgentDetailPanel />);
    expect(screen.queryByRole('button', { name: 'Stop this agent' })).toBeNull();
  });

  it('does not say of the next agent what was answered about the last', async () => {
    let refuse: (error: unknown) => void = () => {};
    api.post.mockReturnValue(new Promise((_, reject) => { refuse = reject; }));
    const { rerender } = render(<AgentDetailPanel selectedAgentId="task-1" />);
    fireEvent.click(screen.getByRole('button', { name: 'Stop this agent' }));
    rerender(<AgentDetailPanel selectedAgentId="task-2" />);
    await act(async () => refuse({ status: 422 }));
    expect(screen.getByRole('button', { name: 'Stop this agent' })).toBeEnabled();
  });
});
