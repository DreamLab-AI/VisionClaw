// The case history shows the elevation state machine (status, forum forward,
// parked supersessions, transitions, retry) and the lifecycle panel lists what
// needs a human.

import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor, cleanup, within } from '@testing-library/react';

const { getDataSpy, postSpy } = vi.hoisted(() => ({ getDataSpy: vi.fn(), postSpy: vi.fn() }));

vi.mock('../../../../services/nostrAuthService', () => ({ nostrAuth: { signHumanEvent: vi.fn() } }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: {
    getData: (...args: unknown[]) => getDataSpy(...args),
    post: (...args: unknown[]) => postSpy(...args),
  },
}));
vi.mock('../../../../store/websocketStore', () => ({ webSocketService: { onMessage: () => () => {} } }));

import { AcspCaseQueue } from '../AcspCaseQueue';

const KEY = 'ab'.repeat(32);
const decision = {
  outcome: 'approve', attributed: true, approver_label: 'human', no_human_signer: false,
  decided_by: KEY, request_signer: KEY, reasoning: null, decided_at_ms: 1797800000000,
  decision_event_id: 'ev1', writeback_committed: true, activity_urn: 'urn:a', proposal_urn: null,
};

function route(history: unknown, lifecycle: unknown = {}) {
  getDataSpy.mockImplementation(async (url: string) => {
    if (url === '/broker/inbox') return { cases: [{ id: 'c1', category: 'x', status: 'pending', metadata: {} }] };
    if (url === '/broker/cases/c1/history') return typeof history === 'function' ? (history as () => unknown)() : history;
    if (url === '/broker/cases/lifecycle') return lifecycle;
    throw new Error(`unexpected ${url}`);
  });
}

async function openHistory() {
  render(<AcspCaseQueue />);
  fireEvent.click(await screen.findByTestId('acsp-indicator'));
  fireEvent.click(await screen.findByTestId('acsp-history-toggle'));
}

beforeEach(() => {
  cleanup();
  getDataSpy.mockReset();
  postSpy.mockReset();
});

describe('case history state machine', () => {
  it('shows status, reason, unbound warning, forum outcome, inbox and transitions', async () => {
    route({
      decisions: [decision],
      status: 'pending',
      status_reason: 'awaiting a signed decision',
      request_unbound: true,
      forum_forward: { ev1: 'refused: not on the forum roster' },
      supersession_inbox: [{ superseding_event_id: 's1', superseded_event_id: 'ev1', state: 'refused', reason: 'signer unknown', signed_at_s: 1 }],
      transitions: [
        { case_id: 'c1', from_status: null, to_status: 'pending', cause: 'created', at_ms: 1797800000000 },
        { case_id: 'c1', from_status: 'applying', to_status: 'elevating', cause: 'pr-opened', reason: null, detail: 'https://example.org/pull/9', at_ms: 1797800001000 },
      ],
    });
    await openHistory();
    expect(await screen.findByTestId('acsp-case-status')).toHaveTextContent('pending');
    expect(screen.getByTestId('acsp-case-status-reason')).toHaveTextContent('awaiting a signed decision');
    expect(screen.getByTestId('acsp-request-unbound')).toHaveTextContent('records no request: re-propose it');
    const ff = screen.getByTestId('acsp-forum-forward');
    expect(ff).toHaveAttribute('data-state', 'refused');
    expect(ff).toHaveTextContent('not on the forum roster');
    expect(ff).toHaveTextContent('The forum did not take this decision, so no forum supersession can name it');
    expect(screen.getByTestId('acsp-inbox-row')).toHaveTextContent('signer unknown');
    const transitions = screen.getAllByTestId('acsp-transition');
    expect(transitions[0]).toHaveTextContent('new → pending (created)');
    expect(transitions[1]).toHaveTextContent('applying → elevating (pr-opened)');
    expect(within(transitions[1]).getByRole('link', { name: 'pull request' })).toHaveAttribute('href', 'https://example.org/pull/9');
    expect(screen.queryByTestId('acsp-retry')).toBeNull();
  });

  it('renders an older server response without the new sections', async () => {
    route({ decisions: [decision] });
    await openHistory();
    await screen.findByTestId('acsp-history-row');
    expect(screen.queryByTestId('acsp-case-status')).toBeNull();
    expect(screen.queryByTestId('acsp-request-unbound')).toBeNull();
    expect(screen.queryByTestId('acsp-forum-forward')).toBeNull();
  });

  it('shows a published forward quietly', async () => {
    route({ decisions: [decision], status: 'elevated', forum_forward: { ev1: 'published' } });
    await openHistory();
    const ff = await screen.findByTestId('acsp-forum-forward');
    expect(ff).toHaveAttribute('data-state', 'published');
    expect(ff).not.toHaveTextContent('did not take');
  });

  it('retries a failed case and refreshes the history', async () => {
    let status = 'failed';
    route(() => ({ decisions: [decision], status, status_reason: 'pull request rejected' }));
    postSpy.mockImplementation(async () => {
      status = 'approved';
      return { data: { success: true, case_id: 'c1', status: 'approved' } };
    });
    await openHistory();
    expect(await screen.findByTestId('acsp-case-status-reason')).toHaveTextContent('pull request rejected');
    fireEvent.click(screen.getByRole('button', { name: 'Retry application' }));
    await waitFor(() => expect(postSpy).toHaveBeenCalledWith('/broker/cases/c1/retry'));
    await waitFor(() => expect(screen.getByTestId('acsp-case-status')).toHaveTextContent('approved'));
    expect(screen.queryByTestId('acsp-retry')).toBeNull();
  });

  it('shows the server error text on a 409', async () => {
    route({ decisions: [decision], status: 'failed', status_reason: 'x' });
    postSpy.mockRejectedValue({
      isApiError: true, status: 409, message: 'Conflict',
      data: { success: false, code: 'case_reproposed', error: 'case c1 was re-proposed; retry the new case' },
    });
    await openHistory();
    fireEvent.click(await screen.findByTestId('acsp-retry'));
    expect(await screen.findByTestId('acsp-retry-error')).toHaveTextContent('case c1 was re-proposed; retry the new case');
    expect(screen.getByTestId('acsp-case-status')).toHaveTextContent('failed');
  });
});

describe('Case lifecycle panel', () => {
  it('lists each group with counts', async () => {
    route({}, {
      transitions: [],
      failed: [{ case_id: 'f1', reason: 'pr could not be opened' }],
      publish_failed: [{ case_id: 'p1', reason: 'forum refused' }, { case_id: 'p2', reason: 'forum refused' }],
      awaiting_application: [{ case_id: 'a1' }],
      approved_without_signed_decision: [{ case_id: 'u1' }],
      pending_without_request: [{ case_id: 'n1', created_at: '2026-12-01T00:00:00Z' }],
      supersessions_awaiting_target: [{ superseding_event_id: 's1', superseded_event_id: 'd1', reason: 'target unseen' }],
      supersessions_refused: [{ superseding_event_id: 's2', reason: 'signer unknown' }],
      forum_forward_not_published: [{ case_id: 'c9', decision_event_id: 'd9', forum_forward: 'skipped: no relay' }],
    });
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(screen.getByTestId('acsp-view-lifecycle'));
    await screen.findByTestId('acsp-lifecycle');
    const count = (id: string) => screen.getByTestId(`acsp-lifecycle-${id}-count`).textContent;
    expect(count('failed')).toBe('(1)');
    expect(count('publish-failed')).toBe('(2)');
    expect(count('awaiting-application')).toBe('(1)');
    expect(count('approved-unsigned')).toBe('(1)');
    expect(count('pending-no-request')).toBe('(1)');
    expect(count('supersessions-awaiting')).toBe('(1)');
    expect(count('supersessions-refused')).toBe('(1)');
    expect(count('forum-not-published')).toBe('(1)');
    expect(screen.getByTestId('acsp-lifecycle-total')).toHaveTextContent('9 item(s) need attention');
    expect(screen.getByTestId('acsp-lifecycle-failed')).toHaveTextContent('pr could not be opened');
    expect(screen.getByTestId('acsp-lifecycle-pending-no-request')).toHaveTextContent('Re-propose');
    expect(screen.getByTestId('acsp-lifecycle-forum-not-published')).toHaveTextContent('Forum forward skipped: no relay');
  });

  it('says so when nothing needs attention, and when the load fails', async () => {
    route({}, {});
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(screen.getByTestId('acsp-view-lifecycle'));
    expect(await screen.findByTestId('acsp-lifecycle-total')).toHaveTextContent('No case needs attention.');

    cleanup();
    getDataSpy.mockImplementation(async (url: string) => {
      if (url === '/broker/inbox') return { cases: [] };
      throw new Error('down');
    });
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(screen.getByTestId('acsp-view-lifecycle'));
    expect(await screen.findByTestId('acsp-lifecycle-error')).toBeInTheDocument();
  });
});
