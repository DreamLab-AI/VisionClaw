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
    route(() => ({ decisions: [decision], status, status_reason: 'pull request rejected', retry: { retryable: status === 'failed', code: null, reason: null } }));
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
    route({ decisions: [decision], status: 'failed', status_reason: 'x', retry: { retryable: true, code: null, reason: null } });
    postSpy.mockRejectedValue({
      isApiError: true, status: 409, message: 'Conflict',
      data: { success: false, code: 'case_reproposed', error: 'case c1 was re-proposed; retry the new case' },
    });
    await openHistory();
    fireEvent.click(await screen.findByTestId('acsp-retry'));
    expect(await screen.findByTestId('acsp-retry-error')).toHaveTextContent('case c1 was re-proposed; retry the new case');
    expect(screen.getByTestId('acsp-retry-error')).toHaveTextContent('(case_reproposed)');
    expect(screen.getByTestId('acsp-case-status')).toHaveTextContent('failed');
  });

  it('offers the retry button for a failed, retryable case', async () => {
    route({ decisions: [decision], status: 'failed', retry: { retryable: true, code: null, reason: null } });
    await openHistory();
    expect(await screen.findByTestId('acsp-retry')).toBeInTheDocument();
    expect(screen.queryByTestId('acsp-retry-refused')).toBeNull();
  });

  it('withholds the button and says why when the forum superseded the approval', async () => {
    route({
      decisions: [decision],
      status: 'failed',
      retry: { retryable: false, code: 'approval_superseded', reason: 'event ev2 rejects ev1' },
    });
    await openHistory();
    const refused = await screen.findByTestId('acsp-retry-refused');
    expect(refused).toHaveTextContent('The forum superseded this approval; it cannot be retried. Re-propose the subject if it should still be applied.');
    expect(refused).toHaveTextContent('event ev2 rejects ev1');
    expect(screen.queryByTestId('acsp-retry')).toBeNull();
  });

  it('withholds the button when an older server sends no retry field', async () => {
    route({ decisions: [decision], status: 'failed' });
    await openHistory();
    expect(await screen.findByTestId('acsp-retry-refused')).toBeInTheDocument();
    expect(screen.queryByTestId('acsp-retry')).toBeNull();
  });

  it('shows the outcome in force only when the chain changed it', async () => {
    const inForce = { decision_event_id: 'ev1', decision_outcome: 'approve', decision_attributed: true, event_id: 'abcdef0123456789', outcome: 'reject', depth: 1 };
    route({ decisions: [decision], status: 'failed', outcome_in_force: inForce });
    await openHistory();
    expect(await screen.findByTestId('acsp-outcome-in-force')).toHaveTextContent('In force: reject (superseded 1×), event abcdef012345');
    cleanup();
    route({ decisions: [decision], status: 'approved', outcome_in_force: { ...inForce, depth: 0 } });
    await openHistory();
    await screen.findByTestId('acsp-case-status');
    expect(screen.queryByTestId('acsp-outcome-in-force')).toBeNull();
  });

  it('shows a request the relay has not confirmed, with its reason, since and checks (review 8, N1)', async () => {
    route({
      decisions: [],
      status: 'pending',
      request_unconfirmed: { reason: 'the relay could not be asked whether it holds the request', since_ms: 1797800000000, checks: 2 },
      transitions: [],
    });
    await openHistory();
    const u = await screen.findByTestId('acsp-request-unconfirmed');
    expect(u).toHaveTextContent('The relay has not confirmed it holds this case\'s request');
    expect(u).toHaveTextContent('the relay could not be asked whether it holds the request');
    expect(u).toHaveTextContent('2 re-check(s)');
    expect(u).toHaveAttribute('data-checks', '2');
  });

  it('labels the legacy reconciliation cause', async () => {
    route({
      decisions: [decision],
      status: 'failed',
      transitions: [{ case_id: 'c1', from_status: 'applying', to_status: 'superseded', cause: 'legacy_reconciliation', at_ms: 1797800000000 }],
    });
    await openHistory();
    expect(await screen.findByTestId('acsp-transition')).toHaveTextContent('applying → superseded (legacy reconciliation)');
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

  async function openLifecycle(lifecycle: unknown) {
    route({}, lifecycle);
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(screen.getByTestId('acsp-view-lifecycle'));
    await screen.findByTestId('acsp-lifecycle');
  }

  it('shows per failed row whether it is retryable or why not, without a retry button', async () => {
    await openLifecycle({
      failed: [
        { case_id: 'f1', reason: 'pr failed', retryable: true, retry_refusal: null },
        { case_id: 'f2', reason: 'pr failed', retryable: false, retry_refusal: { code: 'approval_superseded', reason: 'overturned by ev9' } },
      ],
    });
    const section = screen.getByTestId('acsp-lifecycle-failed');
    expect(within(section).getByTestId('acsp-lifecycle-retryable')).toHaveTextContent('retryable');
    const refusal = within(section).getByTestId('acsp-lifecycle-not-retryable');
    expect(refusal).toHaveTextContent('The forum superseded this approval; it cannot be retried.');
    expect(refusal).toHaveTextContent('overturned by ev9');
    expect(screen.queryByTestId('acsp-retry')).toBeNull();
  });

  it('shows a case held by another request distinctly and classes the other failures', async () => {
    await openLifecycle({
      publish_failed: [
        { case_id: 'p1', reason: 'x', reason_class: 'held_by_another_request' },
        { case_id: 'p2', reason: 'x', reason_class: 'transient' },
        { case_id: 'p3', reason: 'x', reason_class: 'transport' },
        { case_id: 'p4', reason: 'x', reason_class: 'refused' },
        { case_id: 'p5', reason: 'x' },
      ],
    });
    expect(screen.getByTestId('acsp-lifecycle-held')).toHaveTextContent("Held by another request: another author opened this case id on the forum first");
    expect(screen.getByTestId('acsp-lifecycle-held')).toHaveTextContent('Accepted risk pending the owner');
    const section = screen.getByTestId('acsp-lifecycle-publish-failed');
    expect(section).toHaveTextContent('the forum refused it temporarily and retries ran out');
    expect(section).toHaveTextContent('the relay could not be reached');
    expect(section).toHaveTextContent('the forum refused it');
    expect(screen.getAllByTestId('acsp-lifecycle-held')).toHaveLength(1);
  });

  it('renders the legacy, elevating-without-pull-request and applying sections with counts', async () => {
    await openLifecycle({
      legacy_reconciled: [
        { case_id: 'l1', from: 'approved', to: 'elevating', reason: 'older version', detail: 'https://example.org/pull/4', at_ms: 1797800000000 },
        { case_id: 'l2', from: 'failed', to: 'superseded', reason: 'overturned', detail: null, at_ms: null },
      ],
      elevating_without_pull_request: [{ case_id: 'e1' }],
      applying: [{ case_id: 'ap1', claimed_by: 'claimed by process 0123456789abcdef', at_ms: 1797800000000 }, { case_id: 'ap2', claimed_by: null, at_ms: null }],
    });
    const count = (id: string) => screen.getByTestId(`acsp-lifecycle-${id}-count`).textContent;
    expect(count('legacy')).toBe('(2)');
    expect(count('elevating-no-pr')).toBe('(1)');
    expect(count('applying')).toBe('(2)');
    expect(screen.getByTestId('acsp-lifecycle-legacy')).toHaveTextContent('Moved at boot from an older version');
    expect(screen.getByTestId('acsp-lifecycle-legacy')).toHaveTextContent('approved → elevating (legacy reconciliation): older version');
    expect(within(screen.getByTestId('acsp-lifecycle-legacy')).getByRole('link', { name: 'pull request' })).toHaveAttribute('href', 'https://example.org/pull/4');
    expect(screen.getByTestId('acsp-lifecycle-elevating-no-pr')).toHaveTextContent('Elevating with no pull request recorded');
    expect(screen.getByTestId('acsp-lifecycle-applying')).toHaveTextContent('Being applied');
    expect(screen.getByTestId('acsp-lifecycle-claimed-by')).toHaveTextContent('claimed by process 0123456789abcdef');
    // Only the elevating-without-pull-request case needs attention.
    expect(screen.getByTestId('acsp-lifecycle-total')).toHaveTextContent('1 item(s) need attention');
  });
  it('lists unconfirmed requests and unreadable rows (review 8, N1 and item 5)', async () => {
    await openLifecycle({
      pending_unconfirmed: [{ case_id: 'u1', reason: 'relay timed out', since_ms: 1797800000000, checks: 3 }],
      unreadable_cases: [{ case_id: 'bad1', error: 'expected value at line 1 column 2' }],
    });
    const count = (id: string) => screen.getByTestId(`acsp-lifecycle-${id}-count`).textContent;
    expect(count('unconfirmed')).toBe('(1)');
    expect(count('unreadable')).toBe('(1)');
    expect(screen.getByTestId('acsp-lifecycle-unconfirmed')).toHaveTextContent('u1');
    expect(screen.getByTestId('acsp-lifecycle-unconfirmed')).toHaveTextContent('relay timed out');
    expect(screen.getByTestId('acsp-lifecycle-unconfirmed')).toHaveTextContent('3 re-check(s)');
    expect(screen.getByTestId('acsp-lifecycle-unreadable')).toHaveTextContent('bad1');
    expect(screen.getByTestId('acsp-lifecycle-unreadable')).toHaveTextContent('expected value at line 1 column 2');
    // The unreadable row needs a person; an unconfirmed request resolves itself within the bound.
    expect(screen.getByTestId('acsp-lifecycle-total')).toHaveTextContent('1 item(s) need attention');
  });
});
