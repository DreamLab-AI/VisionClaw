// REC-2 / D3 (PRD-023 WP-4): the case queue renders the inbox, shows the ambient
// open-case count, and decides through the WS-9 operator route.

import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor, cleanup } from '@testing-library/react';
import { finalizeEvent, getPublicKey, verifyEvent, type EventTemplate } from 'nostr-tools/pure';
import { hexToBytes } from '@noble/hashes/utils';

// jsdom hands noble a Node-realm `TextEncoder` result that fails its
// `instanceof Uint8Array` guard; nostr-tools captures the encoder at import.
const { getDataSpy, postSpy, signSpy } = vi.hoisted(() => {
  const NodeEncoder = globalThis.TextEncoder;
  (globalThis as { TextEncoder: unknown }).TextEncoder = class {
    encoding = 'utf-8';
    encode(input?: string) {
      return new Uint8Array(new NodeEncoder().encode(input));
    }
  };
  return { getDataSpy: vi.fn(), postSpy: vi.fn(), signSpy: vi.fn() };
});

// The human's own key (test-only). The real signer is NIP-07 or passkey-derived.
const HUMAN_SECRET = hexToBytes('2'.repeat(64));
const REQUEST_ID = 'ab'.repeat(32);

vi.mock('../../../../services/nostrAuthService', () => ({
  nostrAuth: { signHumanEvent: (t: EventTemplate) => signSpy(t) },
}));

vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: {
    getData: (...args: unknown[]) => getDataSpy(...args),
    post: (...args: unknown[]) => postSpy(...args),
  },
}));

vi.mock('../../../../store/websocketStore', () => ({
  webSocketService: {
    onMessage: () => () => {},
  },
}));

import { unsavedWork } from '../../../../services/unsavedWork';
import { useControlCenterUI } from '../../state/useControlCenterUI';
import { AcspCaseQueue } from '../AcspCaseQueue';

beforeEach(() => {
  cleanup();
  getDataSpy.mockReset();
  postSpy.mockReset();
  signSpy.mockReset();
  signSpy.mockImplementation(async (t: EventTemplate) => finalizeEvent(t, HUMAN_SECRET));
});

describe('AcspCaseQueue (D3)', () => {
  it('renders open-case count and decides via the operator route', async () => {
    getDataSpy.mockResolvedValue({
      cases: [
        {
          id: 'case-7',
          category: 'knowledge_enrichment',
          status: 'pending',
          metadata: { target_path: 'pages/foo.md', content: 'proposed body', request_event_id: REQUEST_ID },
        },
      ],
      total: 1,
    });
    postSpy.mockResolvedValue({ data: { success: true, attributed: true } });

    render(<AcspCaseQueue />);

    // Ambient indicator shows one open case.
    const indicator = await screen.findByTestId('acsp-indicator');
    await waitFor(() => expect(indicator).toHaveTextContent('1'));

    // Expand and approve the pending case.
    fireEvent.click(indicator);
    const approve = await screen.findByText('Approve');
    fireEvent.click(approve);

    await waitFor(() => expect(postSpy).toHaveBeenCalled());
    const [url, body] = postSpy.mock.calls[0];
    expect(url).toBe('/broker/cases/case-7/decide');
    expect(body).toMatchObject({ outcome: 'approve' });
    // The decision travels as the human's signed kind-31403, bound to the case
    // (d) and to the request that opened it (e).
    const signed = body.signed_decision;
    expect(verifyEvent(signed)).toBe(true);
    expect(signed.kind).toBe(31403);
    expect(signed.pubkey).toBe(getPublicKey(HUMAN_SECRET));
    expect(signed.tags).toEqual([
      ['d', 'case-7'],
      ['e', REQUEST_ID],
    ]);
    expect(JSON.parse(signed.content)).toEqual({ action: 'approve', case_id: 'case-7', reasoning: '' });
  });

  it('shows why the server refused a decision', async () => {
    getDataSpy.mockResolvedValue({
      cases: [{ id: 'case-8', status: 'pending', metadata: { request_event_id: REQUEST_ID } }],
      total: 1,
    });
    postSpy.mockRejectedValue(
      Object.assign(new Error('not on roster'), {
        isApiError: true,
        status: 403,
        data: { success: false, code: 'decision_signer_not_approver' },
      }),
    );
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(await screen.findByTestId('acsp-approve'));
    expect(await screen.findByTestId('acsp-decide-error')).toHaveTextContent(/approver roster/);
  });

  it('shows when the human has no signer, and sends nothing', async () => {
    getDataSpy.mockResolvedValue({
      cases: [{ id: 'case-9', status: 'pending', metadata: { request_event_id: REQUEST_ID } }],
      total: 1,
    });
    signSpy.mockRejectedValue(new Error('No signer available: sign in with a signing extension or your key to decide.'));
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(await screen.findByTestId('acsp-reject'));
    expect(await screen.findByTestId('acsp-decide-error')).toHaveTextContent(/No signer available/);
    expect(postSpy).not.toHaveBeenCalled();
  });

  it('says a case with no signed request cannot be decided here, and disables it', async () => {
    getDataSpy.mockResolvedValue({
      cases: [{ id: 'case-legacy', status: 'pending', metadata: { target_path: 'p.md' } }],
      total: 1,
    });
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    expect(await screen.findByTestId('acsp-case-unsignable')).toHaveTextContent(/no signed request/);
    expect((screen.getByTestId('acsp-approve') as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId('acsp-reject') as HTMLButtonElement).disabled).toBe(true);
  });
});

// ---------------------------------------------------------------------------
// FR2.3 / FR2.4 / FR6.5 (EXP-AC-002, EXP-AC-006): the card must make a NON-
// VACUOUS decision possible — the proposal in view, the human's own words
// published, the agent's self-assessment kept below the controls where it
// cannot anchor the judgment, and the oldest case surfaced first.
// ---------------------------------------------------------------------------

const CRITICAL_CASE = {
  id: 'case-crit',
  category: 'knowledge_enrichment',
  status: 'pending',
  created_at_ms: 1_000,
  metadata: {
    target_path: 'pages/critical.md',
    content: 'the proposed body',
    risk_tier: 'critical',
    confidence: 0.82,
    proposal_urn: 'urn:visionclaw:kg:aaaa:enrichment-proposal:case-crit',
    reasoning_summary: 'Frontier concept with 12 axiom references.',
    reasoning_hash: 'sha256-deadbeef',
    provenance: { model: 'qwen3.8-27B', source_excerpt: 'the seed sentence' },
    request_event_id: REQUEST_ID,
  },
};

describe('AcspCaseQueue — non-vacuous decision surface (EXP-AC-002)', () => {
  const expand = async () => {
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
  };

  it('renders the full proposal payload, URNs, reasoning and provenance', async () => {
    getDataSpy.mockResolvedValue({ cases: [CRITICAL_CASE], total: 1 });
    await expand();

    const payload = await screen.findByTestId('acsp-case-payload');
    // Pretty-printed and complete — not a clipped preview.
    expect(payload.textContent).toContain('"content": "the proposed body"');
    expect(payload.textContent).toContain('"target_path": "pages/critical.md"');
    expect(payload.className).not.toMatch(/line-clamp/);

    expect(screen.getByTestId('acsp-case-proposal-urn')).toHaveTextContent(
      'urn:visionclaw:kg:aaaa:enrichment-proposal:case-crit',
    );
    expect(screen.getByTestId('acsp-case-reasoning-hash')).toHaveTextContent('sha256-deadbeef');
    expect(screen.getByTestId('acsp-case-reasoning')).toHaveTextContent(
      'Frontier concept with 12 axiom references.',
    );
    const prov = screen.getByTestId('acsp-case-provenance');
    expect(prov).toHaveTextContent('qwen3.8-27B');
    expect(prov).toHaveTextContent('the seed sentence');
  });

  it('renders no provenance and no confidence when the agent produced none', async () => {
    getDataSpy.mockResolvedValue({
      cases: [{ id: 'c-bare', status: 'pending', metadata: { target_path: 'p.md' } }],
      total: 1,
    });
    await expand();
    await screen.findByTestId('acsp-case-payload');
    expect(screen.queryByTestId('acsp-case-provenance')).toBeNull();
    expect(screen.queryByTestId('acsp-case-confidence')).toBeNull();
  });

  it('keeps the agent self-assessment BELOW the decision controls', async () => {
    getDataSpy.mockResolvedValue({ cases: [CRITICAL_CASE], total: 1 });
    await expand();

    const card = await screen.findByTestId('acsp-case');
    const controls = screen.getByTestId('acsp-case-controls');
    const selfAssessment = screen.getByTestId('acsp-case-self-assessment');
    const order = [...card.querySelectorAll('[data-testid]')];
    expect(order.indexOf(controls)).toBeLessThan(order.indexOf(selfAssessment));
    expect(selfAssessment).toHaveTextContent('critical');
    expect(screen.getByTestId('acsp-case-confidence')).toHaveTextContent('0.82');
  });

  it('shows no risk or confidence of the proposal above the decision controls', async () => {
    const scored = {
      ...CRITICAL_CASE,
      metadata: {
        ...CRITICAL_CASE.metadata,
        tier: 'high',
        risk_score: 0.11,
        provenance: { ...CRITICAL_CASE.metadata.provenance, confidence: 0.93 },
      },
    };
    getDataSpy.mockResolvedValue({ cases: [scored], total: 1 });
    await expand();

    const card = await screen.findByTestId('acsp-case');
    const controls = screen.getByTestId('acsp-case-controls');
    const above = card.textContent!.slice(0, card.textContent!.indexOf(controls.textContent!));
    expect(above).toContain('"content": "the proposed body"');
    for (const score of ['risk_tier', '"tier"', 'confidence', 'risk_score', '0.82', '0.93', '0.11']) {
      expect(above).not.toContain(score);
    }
    // Nothing is dropped: each is shown below.
    const below = screen.getByTestId('acsp-case-self-assessment');
    for (const score of ['critical', '0.82', '0.93', '0.11']) {
      expect(below).toHaveTextContent(score);
    }
  });

  it('keeps each reason with its own case: refused it stays, accepted it goes, the other is untouched', async () => {
    const other = { ...CRITICAL_CASE, id: 'case-other', created_at_ms: 2_000 };
    getDataSpy.mockResolvedValue({ cases: [CRITICAL_CASE, other], total: 2 });
    await expand();
    await screen.findAllByTestId('acsp-rationale');
    const fields = () => screen.getAllByTestId('acsp-rationale') as HTMLTextAreaElement[];
    const [mine, theirs] = ['The first case: checked against its sources.', 'half a thought on the second'];
    fireEvent.change(fields()[0], { target: { value: mine } });
    expect(fields().map((f) => f.value)).toEqual([mine, '']);
    fireEvent.change(fields()[1], { target: { value: theirs } });

    postSpy.mockRejectedValueOnce(new Error('down'));
    fireEvent.click(screen.getAllByTestId('acsp-approve')[0]);
    await screen.findByTestId('acsp-decide-error');
    expect(fields().map((f) => f.value)).toEqual([mine, theirs]);

    postSpy.mockResolvedValue({ data: { success: true } });
    fireEvent.click(screen.getAllByTestId('acsp-approve')[0]);
    await waitFor(() => expect(fields().map((f) => f.value)).toEqual(['', theirs]));
    expect(JSON.parse(postSpy.mock.calls.at(-1)![1].signed_decision.content).reasoning).toBe(mine);
  });

  it('keeps a typed reason while another panel or view has its place', async () => {
    getDataSpy.mockResolvedValue({ cases: [CRITICAL_CASE], total: 1 });
    await expand();
    const text = () => (screen.getByTestId('acsp-rationale') as HTMLTextAreaElement).value;
    fireEvent.change(await screen.findByTestId('acsp-rationale'), { target: { value: 'half a rea' } });
    act(() => useControlCenterUI.getState().setCornerPanel('left', 'headset-signer'));
    expect(screen.queryByTestId('acsp-rationale')).toBeNull();
    expect(unsavedWork()).toEqual(['the reason for a decision']);
    act(() => useControlCenterUI.getState().setCornerPanel('left', 'governance'));
    expect(text()).toBe('half a rea');
    fireEvent.click(screen.getByTestId('acsp-view-superseded'));
    fireEvent.click(screen.getByTestId('acsp-view-pending'));
    expect(text()).toBe('half a rea');
  });

  it('disables a critical decision until 20 characters of rationale are typed', async () => {
    getDataSpy.mockResolvedValue({ cases: [CRITICAL_CASE], total: 1 });
    postSpy.mockResolvedValue({ data: { success: true } });
    await expand();

    const approve = (await screen.findByTestId('acsp-approve')) as HTMLButtonElement;
    expect(approve.disabled).toBe(true);

    expect(screen.getByTestId('acsp-rationale-shortfall')).toHaveTextContent(
      'A critical-risk case needs your own rationale: at least 20 characters.',
    );

    const rationale = screen.getByTestId('acsp-rationale');
    fireEvent.change(rationale, { target: { value: 'too short' } });
    expect(unsavedWork()).toEqual(['the reason for a decision']);
    expect((screen.getByTestId('acsp-approve') as HTMLButtonElement).disabled).toBe(true);
    // A clear message, counted as the contract counts: trimmed Unicode scalars.
    expect(screen.getByTestId('acsp-rationale-shortfall')).toHaveTextContent('(9 so far)');
    fireEvent.click(screen.getByTestId('acsp-approve'));
    expect(signSpy).not.toHaveBeenCalled();
    expect(postSpy).not.toHaveBeenCalled();

    const typed = 'Checked the axioms; the draft definition matches the corpus.';
    fireEvent.change(rationale, { target: { value: typed } });
    expect((screen.getByTestId('acsp-approve') as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByTestId('acsp-rationale-shortfall')).toBeNull();

    fireEvent.click(screen.getByTestId('acsp-approve'));
    await waitFor(() => expect(postSpy).toHaveBeenCalled());
    const [, body] = postSpy.mock.calls[0];
    // Byte-for-byte the human's own words — nothing the UI authored — in the
    // body and in the signed content alike.
    expect(body.reasoning).toBe(typed);
    expect(body.outcome).toBe('approve');
    expect(JSON.parse(body.signed_decision.content).reasoning).toBe(typed);
  });

  it('never publishes a fabricated rationale on an untiered case', async () => {
    getDataSpy.mockResolvedValue({
      cases: [{ id: 'c-low', status: 'pending', metadata: { target_path: 'p.md', request_event_id: REQUEST_ID } }],
      total: 1,
    });
    postSpy.mockResolvedValue({ data: { success: true } });
    await expand();

    fireEvent.click(await screen.findByTestId('acsp-reject'));
    await waitFor(() => expect(postSpy).toHaveBeenCalled());
    const [, body] = postSpy.mock.calls[0];
    expect(body.reasoning).toBeUndefined();
    expect(JSON.parse(body.signed_decision.content).reasoning).toBe('');
  });
});

describe('AcspCaseQueue — ageing and ordering (EXP-AC-006)', () => {
  it('shows the oldest case first and labels its age', async () => {
    const now = Date.now();
    getDataSpy.mockResolvedValue({
      cases: [
        { id: 'newer', status: 'pending', created_at_ms: now - 60 * 60 * 1000, metadata: {} },
        { id: 'oldest', status: 'pending', created_at_ms: now - 4 * 24 * 60 * 60 * 1000, metadata: {} },
      ],
      total: 2,
    });
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));

    const cards = await screen.findAllByTestId('acsp-case');
    expect(cards[0].textContent).toContain('oldest');
    expect(screen.getAllByTestId('acsp-case-age')[0]).toHaveTextContent('4d');
  });
});

describe('AcspCaseQueue decision history and agent-only sign-offs', () => {
  const KEY_A = 'ab'.repeat(32);
  const KEY_B = 'cd'.repeat(32);
  const hrow = (over: Record<string, unknown>) => ({
    outcome: 'approve', attributed: true, approver_label: 'human', no_human_signer: false,
    decided_by: KEY_A, request_signer: KEY_B, reasoning: null, decided_at_ms: 1797800000000,
    decision_event_id: KEY_A, writeback_committed: true, activity_urn: 'urn:a', proposal_urn: null, ...over,
  });

  function route(history: unknown, agentOnly: unknown) {
    getDataSpy.mockImplementation(async (url: string) => {
      if (url === '/broker/inbox') {
        return {
          cases: [{ id: 'c1', category: 'knowledge_enrichment', status: 'pending', metadata: { request_event_id: REQUEST_ID } }],
        };
      }
      if (url === '/broker/cases/c1/history') return history;
      if (url === '/broker/decisions/agent-only') return agentOnly;
      throw new Error(`unexpected ${url}`);
    });
  }

  async function open() {
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
  }

  it('lists human, custodial and no-human rows distinctly, newest first', async () => {
    route(
      {
        case_id: 'c1',
        decisions: [
          hrow({ activity_urn: 'urn:old', decided_at_ms: 1000 }),
          hrow({ activity_urn: 'urn:nh', approver_label: 'custodial', no_human_signer: true, decided_at_ms: 3000 }),
          hrow({ activity_urn: 'urn:cu', approver_label: 'custodial', decided_at_ms: 2000, decided_by: KEY_B }),
        ],
      },
      { total: 0, decisions: [] },
    );
    await open();
    fireEvent.click(await screen.findByTestId('acsp-history-toggle'));
    const rows = await screen.findAllByTestId('acsp-history-row');
    expect(rows.map((r) => r.getAttribute('data-kind'))).toEqual(['no-human', 'custodial', 'human']);
    expect(rows[0]).toHaveTextContent('No human signer');
    expect(rows[1]).toHaveTextContent('Custodial backup (agent-held key)');
    expect(rows[1]).not.toHaveTextContent('No human signer');
    expect(rows[2]).toHaveTextContent('Human approver');
    expect(rows[2]).toHaveTextContent('abababab…');
    expect(rows[2].querySelector(`[title="${KEY_A}"]`)).not.toBeNull();
    expect(getDataSpy).toHaveBeenCalledWith('/broker/cases/c1/history');
  });

  it('marks an unattributed recommendation as not applied', async () => {
    route({ decisions: [hrow({ attributed: false, approver_label: null, decided_by: null })] }, { decisions: [] });
    await open();
    fireEvent.click(await screen.findByTestId('acsp-history-toggle'));
    const [row] = await screen.findAllByTestId('acsp-history-row');
    expect(row).toHaveTextContent('Unattributed recommendation (not applied)');
    expect(row.getAttribute('data-kind')).toBe('unattributed');
  });

  it('shows the agent-only view newest first with written-back triples', async () => {
    const a = (over: Record<string, unknown>) => ({
      case_id: 'c1', outcome: 'approve', request_signer: KEY_B, approving_key: KEY_A, decided_at_ms: 1,
      decision_event_id: KEY_A, writeback_committed: true, activity_urn: 'urn:x', written_back: [], ...over,
    });
    route({ decisions: [] }, {
      total: 2,
      decisions: [
        a({ case_id: 'older', decided_at_ms: 1000, activity_urn: 'urn:1' }),
        a({ case_id: 'newer', decided_at_ms: 2000, activity_urn: 'urn:2', written_back: [{ s: 'urn:s', p: 'https://p.example/x', o: 'approve' }] }),
      ],
    });
    await open();
    fireEvent.click(await screen.findByTestId('acsp-view-agent-only'));
    const rows = await screen.findAllByTestId('acsp-agent-only-row');
    expect(rows[0]).toHaveTextContent('newer');
    expect(rows[1]).toHaveTextContent('older');
    expect(rows[0]).toHaveTextContent('urn:s https://p.example/x approve');
    expect(rows[1]).toHaveTextContent('Nothing written back');
    expect(rows[0]).toHaveTextContent('Proposal signer cdcdcdcd…');
    expect(rows[0]).toHaveTextContent('Approving key abababab…');
  });

  it('says so when there are no agent-only sign-offs', async () => {
    route({ decisions: [] }, { total: 0, decisions: [] });
    await open();
    fireEvent.click(await screen.findByTestId('acsp-view-agent-only'));
    expect(await screen.findByTestId('acsp-agent-only-empty')).toBeInTheDocument();
  });

  it('shows an unsigned administrative write distinctly, never as human', async () => {
    route({ decisions: [hrow({ attribution: 'unsigned-administrative', attributed: false, approver_label: 'unsigned-administrative', decided_by: null })] }, { decisions: [] });
    await open();
    fireEvent.click(await screen.findByTestId('acsp-history-toggle'));
    const row = await screen.findByTestId('acsp-history-row');
    expect(row.getAttribute('data-kind')).toBe('unsigned-administrative');
    expect(screen.getByTestId('acsp-history-label')).toHaveTextContent(/unsigned administrative write/i);
    expect(row).not.toHaveTextContent('Human approver');
  });

  it('shows an unverified row as unverified, never as human-signed', async () => {
    route({ decisions: [hrow({ attribution: 'unverified', attributed: false })] }, { decisions: [] });
    await open();
    fireEvent.click(await screen.findByTestId('acsp-history-toggle'));
    const row = await screen.findByTestId('acsp-history-row');
    expect(row.getAttribute('data-kind')).toBe('unverified');
    expect(screen.getByTestId('acsp-history-label')).toHaveTextContent(/^Unverified/);
    expect(row).not.toHaveTextContent('Human approver');
  });

  it('discloses an unsigned administrative decide result', async () => {
    route({ decisions: [] }, { decisions: [] });
    postSpy.mockResolvedValue({ data: { success: true, attributed: false, attribution: 'unsigned-administrative' } });
    await open();
    fireEvent.click(await screen.findByText('Approve'));
    const notice = await screen.findByTestId('acsp-decide-notice');
    expect(notice).toHaveTextContent(/unsigned administrative write/);
  });

  it('discloses a custodial decide result', async () => {
    route({ decisions: [] }, { decisions: [] });
    postSpy.mockResolvedValue({ data: { success: true, attributed: true, approver_label: 'custodial', no_human_signer: true } });
    await open();
    fireEvent.click(await screen.findByText('Approve'));
    const notice = await screen.findByTestId('acsp-decide-notice');
    expect(notice).toHaveTextContent(/custodial key/);
    expect(notice).toHaveTextContent(/No human signer/);
  });
});

describe('AcspCaseQueue agent-only policy and superseded view', () => {
  const policy = (over: Record<string, unknown> = {}) => ({
    allowed: true, production: false, overridden: false, determined_from: 'debug/dev-auth build; NODE_ENV=development', ...over,
  });
  const sup = (over: Record<string, unknown> = {}) => ({
    case_id: 'vc-elev-golden', case_status: 'elevated', superseding_event_id: 'ab'.repeat(32), superseded_event_id: 'cd'.repeat(32),
    superseded_outcome: 'approve', superseded_signer: 'ab'.repeat(32), signer: 'ef'.repeat(32), approver_label: 'human',
    action: 'reject', reasoning: 'overturned', signed_at_s: 1790000000, recorded_at_ms: 1790000000123,
    authority: 'forum-higher-role', effect: 'pending-review', pending_review: true, ...over,
  });
  function routeBoth(agentOnly: unknown, superseded: unknown | Error) {
    getDataSpy.mockImplementation(async (url: string) => {
      if (url === '/broker/inbox') return { cases: [] };
      if (url === '/broker/decisions/agent-only') return agentOnly;
      if (url === '/broker/decisions/superseded') {
        if (superseded instanceof Error) throw superseded;
        return superseded;
      }
      throw new Error(`unexpected ${url}`);
    });
  }
  async function openView(view: 'agent-only' | 'superseded') {
    render(<AcspCaseQueue />);
    fireEvent.click(await screen.findByTestId('acsp-indicator'));
    fireEvent.click(await screen.findByTestId(`acsp-view-${view}`));
  }

  it('warns when agent-only sign-off is ON in development, even with no rows', async () => {
    routeBoth({ total: 0, decisions: [], policy: policy() }, { supersessions: [] });
    await openView('agent-only');
    const line = await screen.findByTestId('acsp-agent-only-policy');
    expect(line).toHaveTextContent('Agent-only sign-off is ON (development profile, from: debug/dev-auth build; NODE_ENV=development)');
    expect(screen.getByTestId('acsp-agent-only-empty')).toBeInTheDocument();
  });

  it('warns when ON in a production profile', async () => {
    routeBoth({ decisions: [], policy: policy({ production: true, overridden: true, determined_from: 'NODE_ENV=production' }) }, {});
    await openView('agent-only');
    expect(await screen.findByTestId('acsp-agent-only-policy')).toHaveTextContent('ON in a PRODUCTION profile (acknowledged');
  });

  it('shows a neutral line when refused', async () => {
    routeBoth({ decisions: [], policy: policy({ allowed: false, production: true, determined_from: 'NODE_ENV=production' }) }, {});
    await openView('agent-only');
    const line = await screen.findByTestId('acsp-agent-only-policy');
    expect(line).toHaveTextContent('Agent-only sign-off is OFF (production profile, from: NODE_ENV=production)');
    expect(line.className).not.toContain('red');
  });

  it('shows no policy line when the server sent none', async () => {
    routeBoth({ decisions: [] }, {});
    await openView('agent-only');
    await screen.findByTestId('acsp-agent-only-empty');
    expect(screen.queryByTestId('acsp-agent-only-policy')).toBeNull();
  });

  it('marks pending-review supersessions and words stopped ones', async () => {
    routeBoth({ decisions: [] }, {
      total: 2,
      supersessions: [
        sup({ superseding_event_id: '01'.repeat(32), recorded_at_ms: 1 , effect: 'application-stopped', pending_review: false, authority: 'original-signer' }),
        sup({ recorded_at_ms: 2 }),
      ],
    });
    await openView('superseded');
    const rows = await screen.findAllByTestId('acsp-superseded-row');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent('Case vc-elev-golden');
    expect(rows[0]).toHaveTextContent('Superseded — pending review: VisionClaw applied a decision the forum has overturned; nothing was undone');
    expect(rows[0]).toHaveTextContent('a key with a strictly higher forum role');
    expect(screen.getAllByTestId('acsp-superseded-pending-review')).toHaveLength(1);
    expect(rows[1]).toHaveTextContent('application stopped');
    expect(rows[1]).toHaveTextContent('the original signer');
  });

  it('says so when nothing was superseded', async () => {
    routeBoth({ decisions: [] }, { total: 0, supersessions: [] });
    await openView('superseded');
    expect(await screen.findByTestId('acsp-superseded-empty')).toBeInTheDocument();
  });

  it('reports a failed superseded load', async () => {
    routeBoth({ decisions: [] }, new Error('boom'));
    await openView('superseded');
    expect(await screen.findByTestId('acsp-superseded-error')).toHaveTextContent('could not be loaded');
  });
});
