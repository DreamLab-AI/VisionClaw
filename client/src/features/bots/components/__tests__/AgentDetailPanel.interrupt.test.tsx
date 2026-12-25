// D2 (PRD-023 WP-3): the mounted per-agent panel invokes the live /bots/interrupt
// route. Guards the WP-3 falsification clause ("/bots/interrupt is never invoked
// from a mounted panel").

import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor, cleanup } from '@testing-library/react';

const { postSpy, getSpy } = vi.hoisted(() => ({ postSpy: vi.fn(), getSpy: vi.fn() }));

vi.mock('../../contexts/BotsDataContext', () => ({
  useBotsData: () => ({
    botsData: {
      agents: [
        {
          id: 'task-1',
          name: 'Alpha',
          type: 'coder',
          status: 'active',
          health: 90,
          cpuUsage: 10,
          memoryUsage: 20,
          workload: 5,
          age: 1000,
          swarmId: 'swarm-a',
        },
      ],
    },
  }),
}));

vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: {
    post: (...args: unknown[]) => postSpy(...args),
    get: getSpy,
    getData: vi.fn(),
  },
}));

import { endSession } from '../../../../services/session';
import { unsavedWork } from '../../../../services/unsavedWork';
import { AgentDetailPanel } from '../AgentDetailPanel';

beforeEach(() => {
  postSpy.mockReset();
  cleanup();
});

describe('AgentDetailPanel interrupt (D2)', () => {
  it('invokes POST /bots/interrupt for the selected agent', async () => {
    postSpy.mockResolvedValueOnce({ data: { success: true, message: 'Agent task task-1 interrupted' } });

    render(<AgentDetailPanel />);

    // The panel auto-selects the first agent, so the interrupt control mounts.
    const button = await screen.findByText('Stop this agent');
    fireEvent.click(button);

    await waitFor(() => expect(postSpy).toHaveBeenCalled());
    const [url, body] = postSpy.mock.calls[0];
    expect(url).toBe('/bots/interrupt');
    // One name for the id: the server refuses a body that carries both.
    expect(body).toEqual({ agentId: 'task-1' });

    await screen.findByText('Alpha was told to stop.');
  });

  it('stops asking about a task once the person who set it has gone', async () => {
    postSpy.mockResolvedValue({ data: { taskId: 't-9' } });
    getSpy.mockResolvedValue({ data: { status: 'running' } });
    render(<AgentDetailPanel />);
    fireEvent.change(await screen.findByPlaceholderText('What the new agent should do'), { target: { value: 'sort' } });
    expect(unsavedWork()).toEqual(['a task for a new agent']);
    vi.useFakeTimers();
    try {
      fireEvent.click(screen.getByRole('button', { name: 'Start a new researcher' }));
      await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
      expect(unsavedWork()).toEqual([]); // handed in, though its text is still in the box
      expect(getSpy).toHaveBeenCalledTimes(1);
      cleanup();
      endSession();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(getSpy).toHaveBeenCalledTimes(1);
    } finally { vi.useRealTimers(); }
  });
});
