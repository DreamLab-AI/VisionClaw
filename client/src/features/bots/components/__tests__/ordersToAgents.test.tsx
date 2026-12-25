// An order to start or stop an agent: what is said when nobody knows what became of it, and that it is given once.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen, fireEvent, cleanup, within } from '@testing-library/react';

const api = vi.hoisted(() => ({ post: vi.fn(), get: vi.fn() }));
const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../../contexts/BotsDataContext', () => ({ useBotsData: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));

import { endSession } from '../../../../services/session';
import { useOwnRole } from '../../../../services/powerUserStatus';
import { useSettingsStore } from '../../../../store/settingsStore';
import { orderStop } from '../../stopOrders';
import { AgentDetailPanel } from '../AgentDetailPanel';

const alpha = { id: 'task-1', name: 'Alpha', type: 'coder', status: 'active' };
const beta = { id: 'task-2', name: 'Beta', type: 'coder', status: 'active' };
const tick = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const stopButton = (name = 'Stop this agent') => screen.getByRole('button', { name });
const pressStop = async () => { fireEvent.click(stopButton()); await tick(); };
const form = () => screen.getByRole('region', { name: 'Start a new agent' });
const pressStart = async () => {
  fireEvent.change(screen.getByRole('textbox', { name: 'Task for the new agent' }), { target: { value: 'sort' } });
  fireEvent.click(within(form()).getByRole('button', { name: 'Start a new researcher' }));
  await tick();
};
/** An answer that comes when the test says so. */
const later = () => {
  let answer: (value: unknown) => void = () => {};
  let fail: (error: unknown) => void = () => {};
  api.post.mockReturnValueOnce(new Promise((resolve, reject) => { answer = resolve; fail = reject; }));
  return { answer: (v: unknown) => act(async () => answer(v)), fail: (e: unknown) => act(async () => fail(e)) };
};

beforeEach(() => { vi.useFakeTimers(); api.post.mockReset(); api.get.mockReset(); endSession(); ctx.agents = [alpha, beta]; });
afterEach(() => { cleanup(); vi.useRealTimers(); useOwnRole.setState(null, true); useSettingsStore.setState({ user: null }); });

const UNKNOWN = [
  ['a timeout of the server', { status: 504 }],
  ['a timeout here', { status: 0 }],
  ['a failure', { status: 500, data: { success: false, error: 'x' } }],
] as const;

describe('when nobody knows what became of an order', () => {
  it.each(UNKNOWN)('does not say that no agent was started: %s', async (_, error) => {
    api.post.mockRejectedValue(error);
    render(<AgentDetailPanel />);
    await pressStart();
    expect(form()).toHaveTextContent('It is not known whether a new agent was started. Look at the list of agents');
    expect(form()).not.toHaveTextContent('No new agent was started');
    expect(api.post).toHaveBeenCalledTimes(1);
  });

  it.each(UNKNOWN)('does not say that the agent was not stopped: %s', async (_, error) => {
    api.post.mockRejectedValue(error);
    render(<AgentDetailPanel />);
    await pressStop();
    expect(screen.getByRole('status')).toHaveTextContent('It is not known whether Alpha was stopped. The list of agents says');
    // The first may have done it: then there is no task by this id any more.
    api.post.mockRejectedValue({ status: 422, data: { resolution: 'unresolved' } });
    await pressStop();
    expect(screen.getByRole('status')).toHaveTextContent('No running task is listed for Alpha any more');
  });

  it('says no where the server is certain', async () => {
    render(<AgentDetailPanel />);
    api.post.mockRejectedValue({ status: 500, data: { started: false } });
    await pressStart();
    expect(form()).toHaveTextContent('No new agent was started.');
    api.post.mockRejectedValue({ status: 500, data: { stopped: false } });
    await pressStop();
    expect(screen.getByText('Alpha was not stopped.')).toBeInTheDocument();
    api.post.mockRejectedValue({ status: 409, data: { stopped: false, resolution: 'ambiguous' } });
    await pressStop();
    expect(screen.getByText('Alpha was not stopped. More than one task was made for it, so none was chosen.')).toBeInTheDocument();
  });
});

describe('an agent that was told to stop', () => {
  it('stays so until the roster shows it, and can be told again only after a minute', async () => {
    api.post.mockResolvedValue({ data: { success: true } });
    render(<AgentDetailPanel />);
    await pressStop();
    await tick(59_000);
    expect(stopButton('Told to stop')).toBeDisabled();
    await tick(2_000);
    expect(screen.getByRole('status')).toHaveTextContent('Alpha was told to stop a minute ago and is still listed as at work.');
    api.post.mockRejectedValue({ status: 422, data: { interruptible: false } });
    await pressStop();
    expect(screen.getByRole('status')).not.toHaveTextContent('not started through the task list');
  });

  it('is forgotten once it has left, so that its id can come back', async () => {
    api.post.mockResolvedValue({ data: { success: true } });
    const { rerender } = render(<AgentDetailPanel />);
    await pressStop();
    ctx.agents = [beta];
    rerender(<AgentDetailPanel />);
    ctx.agents = [alpha, beta];
    rerender(<AgentDetailPanel />);
    expect(stopButton()).toBeEnabled();
    await tick(61_000);
    expect(screen.queryByRole('status')).toBeNull();
  });
});

describe('looking at another agent while an order is out', () => {
  it('allows no second order, and keeps the answer', async () => {
    const order = later();
    const { rerender } = render(<AgentDetailPanel selectedAgentId="task-1" />);
    await pressStop();
    rerender(<AgentDetailPanel selectedAgentId="task-2" />);
    expect(stopButton()).toBeEnabled();
    rerender(<AgentDetailPanel selectedAgentId="task-1" />);
    expect(stopButton('Stopping…')).toBeDisabled();
    rerender(<AgentDetailPanel selectedAgentId="task-2" />);
    await order.answer({ data: { success: true } });
    expect(screen.queryByRole('status')).toBeNull();
    rerender(<AgentDetailPanel selectedAgentId="task-1" />);
    expect(stopButton('Told to stop')).toBeDisabled();
    expect(screen.getByRole('status')).toHaveTextContent('Alpha was told to stop.');
    expect(api.post).toHaveBeenCalledTimes(1);
  });

  it('is given once, also if it is asked for again before the button is drawn anew', async () => {
    const order = later();
    void orderStop('task-1', 'Alpha');
    void orderStop('task-1', 'Alpha');
    await order.answer({ data: { success: true } });
    await orderStop('task-1', 'Alpha');
    expect(api.post).toHaveBeenCalledTimes(1);
  });

  it('nor does closing the panel, or a roster that is empty for a moment', async () => {
    const order = later();
    const { rerender } = render(<AgentDetailPanel />);
    await pressStop();
    ctx.agents = [];
    rerender(<AgentDetailPanel />);
    ctx.agents = [alpha, beta];
    cleanup();
    render(<AgentDetailPanel />);
    expect(stopButton('Stopping…')).toBeDisabled();
    await order.fail({ status: 504 });
    expect(screen.getByRole('status')).toHaveTextContent('It is not known whether Alpha was stopped.');
  });

  it('is not told to the next person', async () => {
    const order = later();
    render(<AgentDetailPanel />);
    await pressStop();
    act(() => endSession());
    await order.answer({ data: { success: true } });
    expect(stopButton()).toBeEnabled();
    expect(screen.queryByRole('status')).toBeNull();
  });
});

describe('a viewer', () => {
  const pubkey = 'ab'.repeat(32);
  const signIn = (role: string) => {
    useSettingsStore.setState({ user: { pubkey, isPowerUser: false } });
    useOwnRole.setState({ pubkey, role }, true);
  };

  it('is told which role it takes, and is offered neither order', () => {
    signIn('viewer');
    render(<AgentDetailPanel />);
    expect(stopButton()).toBeDisabled();
    expect(stopButton()).toHaveAccessibleDescription('Stopping an agent takes the Editor role.');
    expect(form()).toHaveTextContent('Starting an agent takes the Editor role.');
    expect(screen.getByRole('textbox', { name: 'Task for the new agent' })).toBeDisabled();
  });

  it('an editor is offered both', () => {
    signIn('editor');
    render(<AgentDetailPanel />);
    expect(stopButton()).toBeEnabled();
    expect(form()).not.toHaveTextContent('Editor role');
  });

  it('hears the reason too when only the server knows the role', async () => {
    api.post.mockRejectedValue({ status: 403 });
    render(<AgentDetailPanel />);
    await pressStop();
    expect(screen.getByText('Alpha was not stopped. Stopping an agent takes the Editor role.')).toBeInTheDocument();
    await pressStart();
    expect(form()).toHaveTextContent('No new agent was started. Starting an agent takes the Editor role.');
  });
});
