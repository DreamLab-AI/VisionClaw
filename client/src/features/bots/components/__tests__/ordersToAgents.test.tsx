// An order to start or stop an agent: what is said when nobody knows what became of it, and that it is given once.
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen, fireEvent, cleanup, within } from '@testing-library/react';

const api = vi.hoisted(() => ({ post: vi.fn(), get: vi.fn() }));
const ctx = vi.hoisted(() => ({ agents: [] as unknown[] }));
vi.mock('../../contexts/BotsDataContext', () => ({ useBotsData: () => ({ botsData: { agents: ctx.agents } }) }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));

import { nostrAuth } from '../../../../services/nostrAuthService';
import { endSession } from '../../../../services/session';
import { useOwnRole } from '../../../../services/powerUserStatus';
import { useSettingsStore } from '../../../../store/settingsStore';
import { forgetStart, orderStart, setStartText } from '../../startOrder';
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

beforeEach(() => { vi.useFakeTimers(); api.post.mockReset(); api.get.mockReset(); endSession(); sessionStorage.clear(); ctx.agents = [alpha, beta]; });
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
    expect(screen.getByRole('status')).toHaveTextContent('Alpha is no longer on the task list. It may still be running.');
    expect(stopButton()).toBeEnabled();
  });

  it('does not call a second stop refused that found the task ended', async () => {
    api.post.mockRejectedValue({ status: 504 });
    render(<AgentDetailPanel />);
    await pressStop();
    api.post.mockRejectedValue({ status: 410, data: { stopped: false, resolution: 'ended' } });
    await pressStop();
    expect(screen.getByRole('status')).toHaveTextContent('Alpha is not at work any more, so there is nothing left to stop.');
    expect(screen.queryByText(/was not stopped|More than one task/)).toBeNull();
    expect(stopButton('Cannot be stopped from here')).toBeDisabled();
  });

  it.each([
    ['could not be ended', { status: 500, data: { stopped: false, resolution: 'still_running' } }, 'Alpha could not be stopped. It is still at work.'],
    ['is not on the list', { status: 404, data: { stopped: false, resolution: 'not_listed' } }, 'Alpha is no longer on the task list. It may still be running. You can ask again.'],
  ])('does not call an agent stopped, and can be asked again, when its task %s', async (_, error, words) => {
    api.post.mockRejectedValue(error);
    render(<AgentDetailPanel />);
    await pressStop();
    expect(screen.getByRole('status')).toHaveTextContent(words);
    expect(screen.getByRole('status')).not.toHaveTextContent(/not at work|nothing left/);
    await pressStop();
    expect(api.post).toHaveBeenCalledTimes(2);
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

describe('closing the panel while a start is out', () => {
  const reopen = () => { cleanup(); render(<AgentDetailPanel />); };

  it('allows no second start, and keeps the answer', async () => {
    const order = later();
    render(<AgentDetailPanel />);
    await pressStart();
    reopen();
    expect(within(form()).getByRole('button', { name: 'Starting…' })).toBeDisabled();
    cleanup();
    await order.answer({ data: { taskId: 't-9' } });
    render(<AgentDetailPanel />);
    expect(form()).toHaveTextContent('A new researcher has started on this task.');
    expect(within(form()).getByRole('button', { name: 'The new agent is at work' })).toBeDisabled();
    api.get.mockResolvedValue({ data: { status: 'completed' } });
    await tick(2_000);
    expect(form()).toHaveTextContent('The new agent has finished.');
    expect(api.post).toHaveBeenCalledTimes(1);
    expect(api.get).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['certain', { status: 500, data: { started: false } }, 'No new agent was started.'],
    ['not known', { status: 504 }, 'It is not known whether a new agent was started.'],
  ])('keeps the text of one that may not have started: %s', async (_, error, words) => {
    const order = later();
    render(<AgentDetailPanel />);
    await pressStart();
    cleanup();
    await order.fail(error);
    render(<AgentDetailPanel />);
    expect(form()).toHaveTextContent(words);
    expect(screen.getByRole('textbox', { name: 'Task for the new agent' })).toHaveValue('sort');
  });

  it('starts one, also if it is asked for again before the button is drawn anew', async () => {
    const order = later();
    setStartText('sort');
    void orderStart();
    void orderStart();
    await order.answer({ data: { taskId: 't-9' } });
    await orderStart();
    expect(api.post).toHaveBeenCalledTimes(1);
  });

  it('tells the next person nothing of it', async () => {
    const order = later();
    render(<AgentDetailPanel />);
    await pressStart();
    act(() => endSession());
    await order.answer({ data: { taskId: 't-9' } });
    expect(form()).not.toHaveTextContent('has started');
    expect(screen.getByRole('textbox', { name: 'Task for the new agent' })).toHaveValue('');
    await tick(4_000);
    expect(api.get).not.toHaveBeenCalled();
  });
});

describe('the id of an order to start', () => {
  const reload = () => { cleanup(); endSession(); render(<AgentDetailPanel />); };
  const again = async () => { fireEvent.click(within(form()).getByRole('button', { name: 'Start a new researcher' })); await tick(); };
  const ids = () => api.post.mock.calls.map(([, body]) => (body as { orderId: string }).orderId);
  const box = () => screen.getByRole('textbox', { name: 'Task for the new agent' });

  it('is the same after a reload, and nothing is sent before the person asks', async () => {
    later();
    render(<AgentDetailPanel />);
    await pressStart();
    reload();
    expect(box()).toHaveValue('sort');
    expect(form()).toHaveTextContent('start again with the same text: within ten minutes that asks for the same agent');
    expect(api.post).toHaveBeenCalledTimes(1);
    api.post.mockResolvedValue({ data: { taskId: 't-9' } });
    await again();
    expect(form()).toHaveTextContent('Task ID: t-9');
    expect(ids()[1]).toBe(ids()[0]);
  });

  it.each([
    ['a timeout', { status: 504 }, true],
    ['no connection', { status: 0 }, true],
    ['a word of the server', { status: 500, data: { success: false } }, false],
    ['a certain no', { status: 500, data: { success: false, started: false } }, false],
    ['a refusal', { status: 403 }, false],
  ])('is kept only while the server has said nothing of the order: %s', async (_, error, same) => {
    api.post.mockRejectedValue(error);
    render(<AgentDetailPanel />);
    await pressStart();
    expect(!!form().textContent?.includes('asks for the same agent')).toBe(same);
    await again();
    expect(ids()[1] === ids()[0]).toBe(same);
  });

  it('is another for another text, and ten minutes later', async () => {
    api.post.mockRejectedValue({ status: 504 });
    render(<AgentDetailPanel />);
    await pressStart();
    await tick(599_000);
    await again();
    expect(ids()[1]).toBe(ids()[0]);
    fireEvent.change(box(), { target: { value: 'count' } });
    await again();
    expect(ids()[2]).not.toBe(ids()[0]);
    await tick(600_000);
    await again();
    expect(new Set(ids()).size).toBe(3);
  });

  it('does not take the refusal of a second request for a no to the first', async () => {
    api.post.mockRejectedValue({ status: 504 });
    render(<AgentDetailPanel />);
    await pressStart();
    api.post.mockRejectedValue({ status: 403 });
    await again();
    expect(form()).toHaveTextContent('It is not known whether a new agent was started.');
    expect(form()).toHaveTextContent('Starting an agent takes the Editor role.');
    await again();
    expect(new Set(ids()).size).toBe(1);
    api.post.mockRejectedValue({ status: 500, data: { started: false } });
    await again();
    expect(form()).toHaveTextContent('No new agent was started.');
  });

  it('leads back to the agent after a reload, until it has ended', async () => {
    api.post.mockResolvedValue({ data: { taskId: 't-9' } });
    render(<AgentDetailPanel />);
    await pressStart();
    reload();
    expect(form()).toHaveTextContent('Task ID: t-9');
    expect(within(form()).getByRole('button', { name: 'The new agent is at work' })).toBeDisabled();
    api.get.mockResolvedValue({ data: { status: 'completed' } });
    await tick(2_000);
    expect(form()).toHaveTextContent('The new agent has finished.');
    reload();
    expect(box()).toHaveValue('');
    expect(api.post).toHaveBeenCalledTimes(1);
  });

  it('is nothing to another person, nor to anybody after a sign-out', async () => {
    const user = vi.spyOn(nostrAuth, 'getCurrentUser');
    const as = (pubkey: string) => user.mockReturnValue({ pubkey } as ReturnType<typeof nostrAuth.getCurrentUser>);
    as('aa');
    later();
    render(<AgentDetailPanel />);
    await pressStart();
    as('bb');
    reload();
    expect(box()).toHaveValue('');
    as('aa');
    reload();
    expect(box()).toHaveValue('sort');
    forgetStart();
    reload();
    expect(box()).toHaveValue('');
    expect(sessionStorage.length).toBe(0);
    user.mockRestore();
  });

  it('serves this page also where the browser keeps nothing', async () => {
    const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('full'); });
    api.post.mockRejectedValue({ status: 504 });
    render(<AgentDetailPanel />);
    await pressStart();
    await again();
    expect(ids()[1]).toBe(ids()[0]);
    set.mockRestore();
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
