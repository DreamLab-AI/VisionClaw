import { describe, it, expect } from 'vitest';
import {
  approverLabelText,
  decideDisclosure,
  parseAttribution,
  parseDecideAttribution,
  unsignedAdministrativeText,
  unverifiedText,
  formatDecidedAt,
  noHumanSignerText,
  parseAgentOnlyDecisions,
  parseAgentOnlyPolicy,
  parseSupersessions,
  agentOnlyPolicyText,
  parseCaseHistory,
  shortKey,
} from '../decisionHistory';

const KEY = 'ab'.repeat(32);
const row = (over: Record<string, unknown> = {}) => ({
  outcome: 'approve',
  attributed: true,
  approver_label: 'human',
  no_human_signer: false,
  decided_by: KEY,
  request_signer: KEY,
  reasoning: 'ok',
  decided_at_ms: 1000,
  decision_event_id: KEY,
  writeback_committed: true,
  activity_urn: 'urn:visionclaw:execution:a',
  proposal_urn: 'urn:p',
  ...over,
});

describe('parseCaseHistory', () => {
  it('parses rows newest first', () => {
    const out = parseCaseHistory({
      case_id: 'c1',
      decisions: [row({ decided_at_ms: 1, activity_urn: 'urn:a' }), row({ decided_at_ms: 9, activity_urn: 'urn:b' })],
    });
    expect(out.map((d) => d.activityUrn)).toEqual(['urn:b', 'urn:a']);
    expect(out[0]).toMatchObject({ approverLabel: 'human', attributed: true, decidedBy: KEY, writebackCommitted: true });
  });

  it('treats unknown labels as no label and keeps nulls', () => {
    const [d] = parseCaseHistory({ decisions: [row({ approver_label: 'root', decided_by: null, reasoning: null, proposal_urn: null })] });
    expect(d.approverLabel).toBeNull();
    expect(d.decidedBy).toBeNull();
    expect(d.reasoning).toBeNull();
  });

  it('survives malformed input', () => {
    expect(parseCaseHistory(null)).toEqual([]);
    expect(parseCaseHistory('x')).toEqual([]);
    expect(parseCaseHistory({ decisions: 'nope' })).toEqual([]);
    expect(parseCaseHistory({ decisions: [null, 3, {}, { outcome: 'approve' }, row({ activity_urn: 'urn:ok' })] })).toHaveLength(1);
  });

  it('does not treat a truthy non-boolean as attributed', () => {
    const [d] = parseCaseHistory({ decisions: [row({ attributed: 'yes', no_human_signer: 1 })] });
    expect(d.attributed).toBe(false);
    expect(d.noHumanSigner).toBe(false);
  });
});

describe('parseAgentOnlyDecisions', () => {
  const agent = (over: Record<string, unknown> = {}) => ({
    case_id: 'c1', outcome: 'approve', request_signer: KEY, approving_key: KEY, decided_at_ms: 5,
    decision_event_id: KEY, writeback_committed: true, activity_urn: 'urn:x', written_back: [], ...over,
  });

  it('sorts newest first and keeps well-formed triples only', () => {
    const out = parseAgentOnlyDecisions({
      total: 99,
      decisions: [
        agent({ decided_at_ms: 1, activity_urn: 'urn:old' }),
        agent({ decided_at_ms: 7, activity_urn: 'urn:new', written_back: [{ s: 'urn:s', p: 'https://p', o: 'approve' }, { s: 'x' }, null] }),
      ],
    });
    expect(out.total).toBe(2);
    expect(out.decisions.map((d) => d.activityUrn)).toEqual(['urn:new', 'urn:old']);
    expect(out.decisions[0].writtenBack).toEqual([{ s: 'urn:s', p: 'https://p', o: 'approve' }]);
    expect(out.decisions[1].writtenBack).toEqual([]);
  });

  it('survives malformed input', () => {
    expect(parseAgentOnlyDecisions(undefined)).toEqual({ total: 0, decisions: [] });
    expect(parseAgentOnlyDecisions({ decisions: [{ case_id: 'c' }, 'x'] })).toEqual({ total: 0, decisions: [] });
    expect(parseAgentOnlyDecisions({ decisions: [agent({ written_back: 'bad' })] }).decisions[0].writtenBack).toEqual([]);
  });
});

describe('attribution', () => {
  it('parses each known attribution and keeps attributed true only for signed', () => {
    const cases: Array<[string, boolean]> = [
      ['signed', true],
      ['unsigned-administrative', false],
      ['unverified', false],
      ['none', false],
    ];
    for (const [attribution, attributed] of cases) {
      const [d] = parseCaseHistory({ decisions: [row({ attribution, attributed })] });
      expect(d.attribution).toBe(attribution);
      expect(d.attributed).toBe(attributed);
    }
  });

  it('never reads a non-signed row as attributed, even when the flag says so', () => {
    for (const attribution of ['unsigned-administrative', 'unverified', 'none']) {
      const [d] = parseCaseHistory({ decisions: [row({ attribution, attributed: true })] });
      expect(d.attribution).toBe(attribution);
      expect(d.attributed).toBe(false);
    }
  });

  it('maps an unsigned administrative row to no roster label', () => {
    const [d] = parseCaseHistory({
      decisions: [row({ attribution: 'unsigned-administrative', attributed: false, approver_label: 'unsigned-administrative' })],
    });
    expect(d.approverLabel).toBeNull();
  });

  it('derives attribution from the flag when it is missing or unknown', () => {
    expect(parseAttribution(undefined, true)).toBe('signed');
    expect(parseAttribution(undefined, false)).toBe('none');
    expect(parseAttribution('mystery', true)).toBe('signed');
    expect(parseAttribution(7, false)).toBe('none');
    const [d] = parseCaseHistory({ decisions: [row({ attribution: 'bogus' })] });
    expect(d).toMatchObject({ attribution: 'signed', attributed: true });
  });

  it('parses a decide attribution, which never reports unverified', () => {
    expect(parseDecideAttribution('signed', true)).toBe('signed');
    expect(parseDecideAttribution('unsigned-administrative', false)).toBe('unsigned-administrative');
    expect(parseDecideAttribution('none', false)).toBe('none');
    expect(parseDecideAttribution('unverified', true)).toBe('signed');
    expect(parseDecideAttribution(undefined, false)).toBe('none');
  });

  it('words unsigned administrative and unverified rows distinctly from human and custodial', () => {
    expect(approverLabelText(null, false, 'unsigned-administrative')).toBe(unsignedAdministrativeText);
    expect(unsignedAdministrativeText).toMatch(/unsigned administrative/i);
    expect(approverLabelText('human', false, 'unverified')).toBe(unverifiedText);
    expect(unverifiedText).toMatch(/^Unverified/);
    expect(approverLabelText('human', true, 'signed')).toBe('Human approver');
    expect(approverLabelText('human', true, 'none')).toBe('Unattributed recommendation (not applied)');
    expect(decideDisclosure(null, false, 'unsigned-administrative')).toMatch(/unsigned administrative write/);
    expect(decideDisclosure('human', false, 'signed')).toBeUndefined();
  });
});

describe('presentation helpers', () => {
  it('words the approver label', () => {
    expect(approverLabelText('human', true)).toBe('Human approver');
    expect(approverLabelText('custodial', true)).toBe('Custodial backup (agent-held key)');
    expect(approverLabelText('human', false)).toBe('Unattributed recommendation (not applied)');
    expect(approverLabelText(null, false)).toBe('Unattributed recommendation (not applied)');
    expect(approverLabelText(null, true)).toMatch(/not on the roster/);
  });

  it('words the no-human-signer text and decide disclosure', () => {
    expect(noHumanSignerText).toMatch(/^No human signer/);
    expect(decideDisclosure('custodial', false)).toMatch(/custodial key/);
    expect(decideDisclosure('custodial', true)).toMatch(/No human signer/);
    expect(decideDisclosure('human', false)).toBeUndefined();
    expect(decideDisclosure(null, undefined)).toBeUndefined();
  });

  it('shortens keys', () => {
    expect(shortKey(KEY)).toBe('abababab…');
    expect(shortKey('abc')).toBe('abc');
    expect(shortKey(null)).toBe('unknown');
  });

  it('formats time', () => {
    expect(formatDecidedAt(0)).toBe('1970-01-01 00:00:00 UTC');
    expect(formatDecidedAt(null)).toBe('unknown time');
  });
});

describe('parseAgentOnlyPolicy', () => {
  const policy = { allowed: true, production: false, overridden: false, determined_from: 'NODE_ENV=development' };
  it('parses a present policy', () => {
    expect(parseAgentOnlyPolicy({ decisions: [], policy })).toEqual({
      allowed: true, production: false, overridden: false, determinedFrom: 'NODE_ENV=development',
    });
  });
  it('is null when absent or malformed', () => {
    expect(parseAgentOnlyPolicy({ decisions: [] })).toBeNull();
    expect(parseAgentOnlyPolicy(undefined)).toBeNull();
    expect(parseAgentOnlyPolicy({ policy: 'on' })).toBeNull();
    expect(parseAgentOnlyPolicy({ policy: [] })).toBeNull();
    expect(parseAgentOnlyPolicy({ policy: { allowed: 'yes' } })).toBeNull();
  });
  it('words the three states', () => {
    expect(agentOnlyPolicyText(null)).toBeNull();
    expect(agentOnlyPolicyText(parseAgentOnlyPolicy({ policy }))).toEqual({
      text: 'Agent-only sign-off is ON (development profile, from: NODE_ENV=development)', warn: true,
    });
    expect(agentOnlyPolicyText(parseAgentOnlyPolicy({ policy: { ...policy, production: true, overridden: true } }))?.text)
      .toContain('ON in a PRODUCTION profile (acknowledged');
    expect(agentOnlyPolicyText(parseAgentOnlyPolicy({ policy: { ...policy, allowed: false, production: true } }))).toEqual({
      text: 'Agent-only sign-off is OFF (production profile, from: NODE_ENV=development)', warn: false,
    });
  });
});

describe('parseSupersessions', () => {
  const sup = (over: Record<string, unknown> = {}) => ({
    case_id: 'vc-elev-golden', case_status: 'elevated', superseding_event_id: KEY, superseded_event_id: 'cd'.repeat(32),
    superseded_outcome: 'approve', superseded_signer: KEY, signer: KEY, approver_label: 'human', action: 'reject',
    reasoning: 'why', signed_at_s: 1790000000, recorded_at_ms: 1790000000123, authority: 'original-signer',
    effect: 'pending-review', pending_review: true, ...over,
  });
  it('parses rows newest first', () => {
    const out = parseSupersessions({
      total: 2,
      supersessions: [sup({ superseding_event_id: 'a', recorded_at_ms: 1 }), sup({ superseding_event_id: 'b', recorded_at_ms: 2, authority: 'forum-higher-role', effect: 'application-stopped', pending_review: false })],
    });
    expect(out.map((r) => r.supersedingEventId)).toEqual(['b', 'a']);
    expect(out[0]).toMatchObject({ authority: 'forum-higher-role', effect: 'application-stopped', pendingReview: false });
    expect(out[1]).toMatchObject({ caseId: 'vc-elev-golden', approverLabel: 'human', pendingReview: true });
  });
  it('drops rows missing case_id, superseding_event_id or effect', () => {
    expect(parseSupersessions({ supersessions: [sup({ case_id: undefined }), sup({ superseding_event_id: '' }), sup({ effect: 'bogus' }), 'x', null] })).toEqual([]);
  });
  it('yields an empty list for malformed input', () => {
    expect(parseSupersessions(undefined)).toEqual([]);
    expect(parseSupersessions({ supersessions: 'bad' })).toEqual([]);
  });
  it('treats an unknown label or authority as null', () => {
    const [r] = parseSupersessions({ supersessions: [sup({ approver_label: 'robot', authority: 'x' })] });
    expect(r.approverLabel).toBeNull();
    expect(r.authority).toBeNull();
  });
});

import {
  parseCaseHistoryView,
  parseCaseLifecycle,
  parseForumForward,
  lifecycleAttentionCount,
  transitionLink,
  transitionText,
  causeText,
  outcomeInForceText,
  retryRefusalSentence,
} from '../decisionHistory';

describe('case state machine parsing', () => {
  it('tolerates an older server with none of the new fields', () => {
    const v = parseCaseHistoryView({ case_id: 'c', decisions: [row({ activity_urn: 'urn:a' })] });
    expect(v.decisions).toHaveLength(1);
    expect(v.status).toBeNull();
    expect(v.statusReason).toBeNull();
    expect(v.requestUnbound).toBe(false);
    expect(v.forumForward).toEqual({});
    expect(v.supersessionInbox).toEqual([]);
    expect(v.transitions).toEqual([]);
    expect(parseCaseHistoryView(null).decisions).toEqual([]);
  });

  it('parses status, reason, forum forward, inbox and transitions', () => {
    const v = parseCaseHistoryView({
      decisions: [],
      status: 'published',
      status_reason: 'merged',
      request_unbound: true,
      forum_forward: { e1: 'published', e2: 'skipped: no relay', e3: 'refused: bad key', e4: 'odd', e5: 7 },
      supersession_inbox: [
        { superseding_event_id: 's1', superseded_event_id: 'd1', state: 'awaiting-target', reason: 'target unseen', signed_at_s: 5 },
        { superseding_event_id: 's2', state: 'bogus' },
      ],
      transitions: [
        { case_id: 'c', from_status: null, to_status: 'pending', cause: 'created', at_ms: 1 },
        { case_id: 'c', from_status: 'applying', to_status: 'elevating', cause: 'pr', reason: null, detail: 'https://example.org/pr/1', at_ms: 2 },
        { to_status: 'x' },
      ],
    });
    expect(v.status).toBe('elevated');
    expect(v.statusReason).toBe('merged');
    expect(v.requestUnbound).toBe(true);
    expect(v.forumForward.e1.kind).toBe('published');
    expect(v.forumForward.e2).toMatchObject({ kind: 'skipped', reason: 'no relay' });
    expect(v.forumForward.e3).toMatchObject({ kind: 'refused', reason: 'bad key' });
    expect(v.forumForward.e4.kind).toBe('unknown');
    expect(v.forumForward.e5).toBeUndefined();
    expect(v.supersessionInbox).toHaveLength(1);
    expect(v.supersessionInbox[0]).toMatchObject({ state: 'awaiting-target', reason: 'target unseen', signedAtS: 5 });
    expect(v.transitions).toHaveLength(2);
    expect(transitionText(v.transitions[0])).toBe('new → pending');
    expect(transitionLink(v.transitions[0])).toBeNull();
    expect(transitionLink(v.transitions[1])).toBe('https://example.org/pr/1');
  });

  it('never links a non-http detail', () => {
    const v = parseCaseHistoryView({ transitions: [{ from_status: 'a', to_status: 'elevating', cause: 'c', detail: 'javascript:alert(1)' }] });
    expect(transitionLink(v.transitions[0])).toBeNull();
  });

  it('parses a bare forum-forward string', () => {
    expect(parseForumForward('skipped')).toMatchObject({ kind: 'skipped', reason: null });
    expect(parseForumForward('')).toBeNull();
  });

  it('parses the lifecycle report and drops malformed rows', () => {
    const l = parseCaseLifecycle({
      transitions: [{ from: null, to: 'published', cause: 'x' }, { to: 'a' }],
      failed: [{ case_id: 'f1', reason: 'pr failed' }, { reason: 'no id' }],
      publish_failed: [{ case_id: 'p1', reason: 'refused' }],
      awaiting_application: [{ case_id: 'a1' }],
      approved_without_signed_decision: [{ case_id: 'u1' }],
      pending_without_request: [{ case_id: 'n1', created_at: '2026-12-01' }, { case_id: 'n2', created_at: 0 }],
      supersessions_awaiting_target: [{ superseding_event_id: 's1' }],
      supersessions_refused: [{ superseding_event_id: 's2', reason: 'bad' }],
      forum_forward_not_published: [
        { case_id: 'c', decision_event_id: 'd', forum_forward: 'refused: no' },
        { case_id: 'c', decision_event_id: 'd2', forum_forward: 'published' },
      ],
    });
    expect(l.transitions).toEqual([{ from: null, to: 'elevated', cause: 'x' }]);
    expect(l.failed).toEqual([{ caseId: 'f1', reason: 'pr failed', retryable: false, retryRefusal: null }]);
    expect(l.pendingWithoutRequest[0].createdAt).toBe('2026-12-01');
    expect(l.pendingWithoutRequest[1].createdAt).toBe('1970-01-01T00:00:00.000Z');
    expect(l.supersessionsAwaitingTarget[0].state).toBe('awaiting-target');
    expect(l.supersessionsRefused[0]).toMatchObject({ state: 'refused', reason: 'bad' });
    expect(l.forumForwardNotPublished).toHaveLength(1);
    expect(lifecycleAttentionCount(l)).toBe(9);
    expect(lifecycleAttentionCount(parseCaseLifecycle('junk'))).toBe(0);
  });

  it('parses the unconfirmed marker and the lifecycle lists added by review 8', () => {
    const v = parseCaseHistoryView({ request_unconfirmed: { reason: 'r', since_ms: 5, checks: 1 } });
    expect(v.requestUnconfirmed).toEqual({ reason: 'r', sinceMs: 5, checks: 1 });
    expect(parseCaseHistoryView({}).requestUnconfirmed).toBeNull();
    expect(parseCaseHistoryView({ request_unconfirmed: 'junk' }).requestUnconfirmed).toBeNull();
    const l = parseCaseLifecycle({
      pending_unconfirmed: [{ case_id: 'u1', reason: 'r', since_ms: 5, checks: 2 }, { reason: 'no id' }],
      unreadable_cases: [{ case_id: 'b1', error: 'bad json' }, {}],
    });
    expect(l.pendingUnconfirmed).toEqual([{ caseId: 'u1', reason: 'r', sinceMs: 5, checks: 2 }]);
    expect(l.unreadableCases).toEqual([{ caseId: 'b1', error: 'bad json' }]);
    expect(lifecycleAttentionCount(l)).toBe(1);
  });

  it('reads absent retry and outcome_in_force as not retryable and none', () => {
    const v = parseCaseHistoryView({ decisions: [], status: 'failed' });
    expect(v.retry).toEqual({ retryable: false, code: null, reason: null });
    expect(v.outcomeInForce).toBeNull();
    expect(parseCaseHistoryView({ retry: 'junk', outcome_in_force: 3 }).retry.retryable).toBe(false);
  });

  it('parses retry and the outcome in force', () => {
    const v = parseCaseHistoryView({
      retry: { retryable: false, code: 'approval_superseded', reason: 'overturned' },
      outcome_in_force: { decision_event_id: 'd', decision_outcome: 'approve', decision_attributed: true, event_id: 'abcdefghijklmnop', outcome: 'reject', depth: 2 },
    });
    expect(v.retry).toEqual({ retryable: false, code: 'approval_superseded', reason: 'overturned' });
    expect(v.outcomeInForce).toMatchObject({ outcome: 'reject', depth: 2, decisionAttributed: true });
    expect(outcomeInForceText(v.outcomeInForce)).toBe('In force: reject (superseded 2×), event abcdefghijkl');
    expect(outcomeInForceText({ ...v.outcomeInForce!, depth: 0 })).toBeNull();
    expect(parseCaseHistoryView({ outcome_in_force: { outcome: 'reject', depth: 1 } }).outcomeInForce).toBeNull();
    expect(retryRefusalSentence('case_reproposed')).toContain('re-proposed');
    expect(retryRefusalSentence('approval_not_readmittable')).toContain('re-propose the subject');
  });

  it('labels the legacy reconciliation cause', () => {
    expect(causeText('legacy_reconciliation')).toBe('legacy reconciliation');
    expect(causeText('pr-opened')).toBe('pr-opened');
  });

  it('parses the new lifecycle fields and tolerates their absence', () => {
    const l = parseCaseLifecycle({
      failed: [{ case_id: 'f1', retryable: false, retry_refusal: { code: 'no_signed_approval', reason: 'none' } }],
      publish_failed: [
        { case_id: 'p1', reason_class: 'held_by_another_request' },
        { case_id: 'p2', reason_class: 'surprising' },
        { case_id: 'p3' },
      ],
      legacy_reconciled: [{ case_id: 'l1', from: 'approved', to: 'elevating', reason: 'r', detail: 'https://x.org/1', at_ms: 5 }, { from: 'a' }],
      elevating_without_pull_request: [{ case_id: 'e1' }, {}],
      applying: [{ case_id: 'a1', claimed_by: 'k', at_ms: 9 }, { case_id: 'a2' }],
    });
    expect(l.failed[0]).toMatchObject({ retryable: false, retryRefusal: { code: 'no_signed_approval', reason: 'none' } });
    expect(l.publishFailed.map((p) => p.reasonClass)).toEqual(['held_by_another_request', 'unknown', 'unknown']);
    expect(l.legacyReconciled).toEqual([{ caseId: 'l1', from: 'approved', to: 'elevating', reason: 'r', detail: 'https://x.org/1', atMs: 5 }]);
    expect(l.elevatingWithoutPullRequest).toEqual([{ caseId: 'e1' }]);
    expect(l.applying).toEqual([{ caseId: 'a1', claimedBy: 'k', atMs: 9 }, { caseId: 'a2', claimedBy: null, atMs: null }]);
    // failed + 3 publish_failed + elevating-no-pr count; legacy and applying do not.
    expect(lifecycleAttentionCount(l)).toBe(1 + 3 + 1);
    const old = parseCaseLifecycle({ failed: [{ case_id: 'f' }] });
    expect(old.legacyReconciled).toEqual([]);
    expect(old.applying).toEqual([]);
    expect(old.elevatingWithoutPullRequest).toEqual([]);
  });
});
