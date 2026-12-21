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
