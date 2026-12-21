// Decision history and agent-only sign-off views (custodial-key disclosure).
//
// The server labels every approver key on its roster `human` (the owner's own
// key) or `custodial` (a key an agent holds on the owner's behalf). A custodial
// decision must never read as a human's, and an approval with no human signer at
// all (a custodial key approving an agent's proposal) must be easy to see.
//
// Renderer-free: wire types, defensive parsers (unknown JSON in, typed values
// out, malformed rows dropped) and the presentation helpers the queue uses.
// Fetching lives in `useDecisionHistory`.

/** Who stands behind an approving key, as the server's roster records it. */
export type ApproverLabel = 'human' | 'custodial';

/**
 * How the server attributes a history row. Only `signed` is a verified,
 * human-or-custodial signature. `unsigned-administrative` is an ingest
 * write-back with no signature (never a human review); `unverified` was
 * recorded as attributed before signed ingest, so there is no signed event to
 * show; `none` is an unattributed recommendation.
 */
export type Attribution = 'signed' | 'unsigned-administrative' | 'unverified' | 'none';

/** The attribution a decide response carries (it never reports `unverified`). */
export type DecideAttribution = 'signed' | 'unsigned-administrative' | 'none';

/** One decision on a case, from `GET /api/broker/cases/{id}/history`. */
export interface CaseDecision {
  outcome: string;
  /** `false`: an unattributed recommendation (no verified signature; not applied). */
  attributed: boolean;
  /** How the row is attributed; `attributed` is true only for `signed`. */
  attribution: Attribution;
  approverLabel: ApproverLabel | null;
  /** No human signed anything: an agent's key approved an agent's proposal. */
  noHumanSigner: boolean;
  decidedBy: string | null;
  requestSigner: string | null;
  reasoning: string | null;
  decidedAtMs: number | null;
  decisionEventId: string | null;
  writebackCommitted: boolean;
  activityUrn: string;
  proposalUrn: string | null;
}

/** A triple written back to the graph by an approval. */
export interface WrittenBackTriple {
  s: string;
  p: string;
  o: string;
}

/** One approval with no human signer, from `GET /api/broker/decisions/agent-only`. */
export interface AgentOnlyDecision {
  caseId: string;
  outcome: string;
  requestSigner: string | null;
  approvingKey: string | null;
  decidedAtMs: number | null;
  decisionEventId: string | null;
  writebackCommitted: boolean;
  activityUrn: string;
  writtenBack: WrittenBackTriple[];
}

export interface AgentOnlyDecisions {
  total: number;
  decisions: AgentOnlyDecision[];
}

/**
 * The server's effective agent-only sign-off policy, from the top-level
 * `policy` field of `GET /api/broker/decisions/agent-only`.
 */
export interface AgentOnlyPolicy {
  /** Agent-only sign-off (a custodial key approving an agent's proposal) is ON. */
  allowed: boolean;
  /** The server determined it is a production profile. */
  production: boolean;
  /** The value came from the VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF setting, not the profile default. */
  overridden: boolean;
  /** Free text naming which input decided the profile. */
  determinedFrom: string | null;
}

/** The rows and the effective policy the agent-only view shows together. */
export interface AgentOnlyView {
  decisions: AgentOnlyDecision[];
  policy: AgentOnlyPolicy | null;
}

/** One verified supersession the forum relayed against an already-decided case. */
export type SupersessionAuthority = 'original-signer' | 'forum-higher-role';

/** What VisionClaw did about the superseded decision. */
export type SupersessionEffect = 'application-stopped' | 'pending-review' | 'recorded';

export interface Supersession {
  caseId: string;
  caseStatus: string | null;
  supersedingEventId: string;
  supersededEventId: string | null;
  supersededOutcome: string | null;
  supersededSigner: string | null;
  signer: string | null;
  approverLabel: ApproverLabel | null;
  action: string | null;
  reasoning: string | null;
  signedAtS: number | null;
  recordedAtMs: number | null;
  authority: SupersessionAuthority | null;
  effect: SupersessionEffect;
  /** VisionClaw had already applied the superseded decision; a human must review. */
  pendingReview: boolean;
}

function obj(v: unknown): Record<string, unknown> | null {
  return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
}

function str(v: unknown): string | null {
  return typeof v === 'string' && v.length > 0 ? v : null;
}

function ms(v: unknown): number | null {
  return typeof v === 'number' && Number.isFinite(v) ? v : null;
}

/** Only the two labels the server defines; anything else is no label at all. */
function label(v: unknown): ApproverLabel | null {
  return v === 'human' || v === 'custodial' ? v : null;
}

/**
 * Parse `attribution` defensively. An unknown or missing value is derived from
 * `attributed`: true reads as `signed`, anything else as `none`.
 */
export function parseAttribution(v: unknown, attributed: boolean): Attribution {
  if (v === 'signed' || v === 'unsigned-administrative' || v === 'unverified' || v === 'none') return v;
  return attributed ? 'signed' : 'none';
}

/** As `parseAttribution`, for a decide response (`unverified` is not a decide value). */
export function parseDecideAttribution(v: unknown, attributed: boolean): DecideAttribution {
  if (v === 'signed' || v === 'unsigned-administrative' || v === 'none') return v;
  return attributed ? 'signed' : 'none';
}

/** Newest first; a row with no timestamp sorts last. Returns a new array. */
function newestFirst<T extends { decidedAtMs: number | null }>(rows: T[]): T[] {
  return rows
    .map((row, i) => ({ row, i }))
    .sort((a, b) => {
      const x = a.row.decidedAtMs;
      const y = b.row.decidedAtMs;
      if (x === null && y === null) return a.i - b.i;
      if (x === null) return 1;
      if (y === null) return -1;
      return y - x || a.i - b.i;
    })
    .map((e) => e.row);
}

/** Parse one history row, or `null` when it lacks an outcome or activity. */
export function toCaseDecision(raw: unknown): CaseDecision | null {
  const r = obj(raw);
  if (!r) return null;
  const outcome = str(r.outcome);
  const activityUrn = str(r.activity_urn);
  if (!outcome || !activityUrn) return null;
  const attribution = parseAttribution(r.attribution, r.attributed === true);
  return {
    outcome,
    // Attributed means signed and nothing else, whatever the row's flag says.
    attributed: attribution === 'signed' && r.attributed === true,
    attribution,
    approverLabel: label(r.approver_label),
    noHumanSigner: r.no_human_signer === true,
    decidedBy: str(r.decided_by),
    requestSigner: str(r.request_signer),
    reasoning: str(r.reasoning),
    decidedAtMs: ms(r.decided_at_ms),
    decisionEventId: str(r.decision_event_id),
    writebackCommitted: r.writeback_committed === true,
    activityUrn,
    proposalUrn: str(r.proposal_urn),
  };
}

/** Parse the history response; any malformed payload yields an empty list. */
export function parseCaseHistory(raw: unknown): CaseDecision[] {
  const list = obj(raw)?.decisions;
  if (!Array.isArray(list)) return [];
  const rows: CaseDecision[] = [];
  for (const item of list) {
    const row = toCaseDecision(item);
    if (row) rows.push(row);
  }
  return newestFirst(rows);
}

function toTriple(raw: unknown): WrittenBackTriple | null {
  const t = obj(raw);
  if (!t) return null;
  const s = str(t.s);
  const p = str(t.p);
  const o = str(t.o);
  return s && p && o ? { s, p, o } : null;
}

/** Parse one agent-only row, or `null` when it lacks a case, outcome or activity. */
export function toAgentOnlyDecision(raw: unknown): AgentOnlyDecision | null {
  const r = obj(raw);
  if (!r) return null;
  const caseId = str(r.case_id);
  const outcome = str(r.outcome);
  const activityUrn = str(r.activity_urn);
  if (!caseId || !outcome || !activityUrn) return null;
  const triples: WrittenBackTriple[] = [];
  if (Array.isArray(r.written_back)) {
    for (const t of r.written_back) {
      const triple = toTriple(t);
      if (triple) triples.push(triple);
    }
  }
  return {
    caseId,
    outcome,
    requestSigner: str(r.request_signer),
    approvingKey: str(r.approving_key),
    decidedAtMs: ms(r.decided_at_ms),
    decisionEventId: str(r.decision_event_id),
    writebackCommitted: r.writeback_committed === true,
    activityUrn,
    writtenBack: triples,
  };
}

/** Parse the agent-only response; malformed input yields `{ total: 0, decisions: [] }`. */
export function parseAgentOnlyDecisions(raw: unknown): AgentOnlyDecisions {
  const list = obj(raw)?.decisions;
  const rows: AgentOnlyDecision[] = [];
  if (Array.isArray(list)) {
    for (const item of list) {
      const row = toAgentOnlyDecision(item);
      if (row) rows.push(row);
    }
  }
  const decisions = newestFirst(rows);
  return { total: decisions.length, decisions };
}

/**
 * Parse the top-level `policy` of the agent-only response. Absent or malformed
 * (not an object, or `allowed` not a boolean) yields `null`, never a guess.
 */
export function parseAgentOnlyPolicy(raw: unknown): AgentOnlyPolicy | null {
  const p = obj(obj(raw)?.policy);
  if (!p || typeof p.allowed !== 'boolean') return null;
  return {
    allowed: p.allowed,
    production: p.production === true,
    overridden: p.overridden === true,
    determinedFrom: str(p.determined_from),
  };
}

/** Parse the agent-only response into rows plus policy. */
export function parseAgentOnlyView(raw: unknown): AgentOnlyView {
  return { decisions: parseAgentOnlyDecisions(raw).decisions, policy: parseAgentOnlyPolicy(raw) };
}

/** The line shown at the top of the agent-only view, or `null` when the server sent no policy. */
export function agentOnlyPolicyText(policy: AgentOnlyPolicy | null): { text: string; warn: boolean } | null {
  if (!policy) return null;
  const from = policy.determinedFrom ? `, from: ${policy.determinedFrom}` : '';
  const how = policy.overridden ? '; set by VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF' : '';
  if (policy.allowed) {
    return policy.production
      ? { text: `Agent-only sign-off is ON in a PRODUCTION profile (acknowledged${from}${how})`, warn: true }
      : { text: `Agent-only sign-off is ON (development profile${from}${how})`, warn: true };
  }
  return {
    text: `Agent-only sign-off is OFF (${policy.production ? 'production' : 'development'} profile${from}${how})`,
    warn: false,
  };
}

function authority(v: unknown): SupersessionAuthority | null {
  return v === 'original-signer' || v === 'forum-higher-role' ? v : null;
}

function effect(v: unknown): SupersessionEffect | null {
  return v === 'application-stopped' || v === 'pending-review' || v === 'recorded' ? v : null;
}

/** Parse one supersession row, or `null` when it lacks case_id, superseding_event_id or a known effect. */
export function toSupersession(raw: unknown): Supersession | null {
  const r = obj(raw);
  if (!r) return null;
  const caseId = str(r.case_id);
  const supersedingEventId = str(r.superseding_event_id);
  const eff = effect(r.effect);
  if (!caseId || !supersedingEventId || !eff) return null;
  return {
    caseId,
    caseStatus: str(r.case_status),
    supersedingEventId,
    supersededEventId: str(r.superseded_event_id),
    supersededOutcome: str(r.superseded_outcome),
    supersededSigner: str(r.superseded_signer),
    signer: str(r.signer),
    approverLabel: label(r.approver_label),
    action: str(r.action),
    reasoning: str(r.reasoning),
    signedAtS: ms(r.signed_at_s),
    recordedAtMs: ms(r.recorded_at_ms),
    authority: authority(r.authority),
    effect: eff,
    pendingReview: r.pending_review === true || eff === 'pending-review',
  };
}

/** Parse the superseded response, newest first; malformed input yields an empty list. */
export function parseSupersessions(raw: unknown): Supersession[] {
  const list = obj(raw)?.supersessions;
  if (!Array.isArray(list)) return [];
  const rows: Supersession[] = [];
  for (const item of list) {
    const row = toSupersession(item);
    if (row) rows.push(row);
  }
  return rows
    .map((row, i) => ({ row, i }))
    .sort((a, b) => {
      const x = a.row.recordedAtMs;
      const y = b.row.recordedAtMs;
      if (x === null && y === null) return a.i - b.i;
      if (x === null) return 1;
      if (y === null) return -1;
      return y - x || a.i - b.i;
    })
    .map((e) => e.row);
}

/** Shown on a row where VisionClaw had already applied a decision the forum overturned. */
export const supersededPendingReviewText =
  'Superseded — pending review: VisionClaw applied a decision the forum has overturned; nothing was undone';

/** Shown on a row where the application was stopped before it happened. */
export const supersededStoppedText = 'Superseded — application stopped: the decision had not been applied yet';

/** Shown on a row with nothing to stop or review. */
export const supersededRecordedText = 'Superseded — recorded: nothing to stop or review';

/** Who had the authority to supersede, in words. */
export function authorityText(a: SupersessionAuthority | null): string {
  if (a === 'original-signer') return 'the original signer';
  if (a === 'forum-higher-role') return 'a key with a strictly higher forum role';
  return 'unknown authority';
}

// ---------------------------------------------------------------------------
// Presentation
// ---------------------------------------------------------------------------

/** Shown for an ingest write-back: unsigned, administrative, never a human review. */
export const unsignedAdministrativeText = 'Unsigned administrative write (not a human review)';

/** Shown for a row recorded as attributed before signed ingest existed. */
export const unverifiedText = 'Unverified: recorded as attributed before signed ingest; no signed event to show';

/**
 * Who a decision is from, in words. An unattributed decision is a
 * recommendation only, whatever label it carries; a custodial key is named as
 * an agent-held backup so nobody reads it as the human's own. An unsigned
 * administrative write or an unverified row is named as such, never as human.
 */
export function approverLabelText(
  label: ApproverLabel | null,
  attributed: boolean,
  attribution?: Attribution,
): string {
  if (attribution === 'unsigned-administrative') return unsignedAdministrativeText;
  if (attribution === 'unverified') return unverifiedText;
  if (attribution !== undefined && attribution !== 'signed') return 'Unattributed recommendation (not applied)';
  if (!attributed) return 'Unattributed recommendation (not applied)';
  if (label === 'custodial') return 'Custodial backup (agent-held key)';
  if (label === 'human') return 'Human approver';
  return 'Approver not on the roster';
}

/** Shown when no human signed: an agent's key approved an agent's proposal. */
export const noHumanSignerText = "No human signer: an agent's key approved an agent's proposal";

/** The sentence shown with a decide result, or `undefined` when nothing needs saying. */
export function decideDisclosure(
  approverLabel: ApproverLabel | null | undefined,
  noHumanSigner: boolean | undefined,
  attribution?: DecideAttribution,
): string | undefined {
  const parts: string[] = [];
  if (attribution === 'unsigned-administrative') parts.push('Recorded as an unsigned administrative write, not a human review.');
  if (approverLabel === 'custodial') parts.push('Decided with a custodial key (an agent holds it on the owner\'s behalf), not a human\'s own.');
  if (noHumanSigner) parts.push('No human signer.');
  return parts.length > 0 ? parts.join(' ') : undefined;
}

/** First 8 characters of a key followed by an ellipsis; the caller shows the full key in `title`. */
export function shortKey(key: string | null | undefined): string {
  if (!key) return 'unknown';
  return key.length > 8 ? `${key.slice(0, 8)}…` : key;
}

/** A readable UTC timestamp, or `unknown time` when none was recorded. */
export function formatDecidedAt(ms: number | null): string {
  if (ms === null) return 'unknown time';
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return 'unknown time';
  return d.toISOString().replace('T', ' ').replace(/\.\d+Z$/, ' UTC');
}

/** `s p o` for one written-back triple. */
export function tripleText(t: WrittenBackTriple): string {
  return `${t.s} ${t.p} ${t.o}`;
}

// ---------------------------------------------------------------------------
// Elevation case state machine (history detail, lifecycle report, retry)
// ---------------------------------------------------------------------------

/** What forwarding a decision to the forum did, as the server reports it. */
export type ForumForwardKind = 'published' | 'skipped' | 'refused' | 'unknown';

/** One decision's forum-forward outcome, split into a kind and its reason. */
export interface ForumForward {
  kind: ForumForwardKind;
  /** The text after `skipped:` or `refused:`; `null` for `published`. */
  reason: string | null;
  /** The server's string, verbatim. */
  raw: string;
}

/** A supersession the server parked or refused, from `supersession_inbox`. */
export interface SupersessionInboxEntry {
  caseId: string | null;
  supersedingEventId: string;
  supersededEventId: string | null;
  state: 'awaiting-target' | 'refused';
  reason: string | null;
  signedAtS: number | null;
}

/** One row of a case's durable transition log. */
export interface CaseTransition {
  caseId: string | null;
  fromStatus: string | null;
  toStatus: string;
  cause: string;
  reason: string | null;
  /** The pull-request URL when the case moved to `elevating`. */
  detail: string | null;
  atMs: number | null;
}

/** Why a retry is or is not on offer, from the history's top-level `retry`. */
export interface CaseRetry {
  retryable: boolean;
  /** `approval_superseded`, `no_signed_approval`, `approval_not_readmittable`, `case_not_failed`, `case_reproposed`, or another the server adds. */
  code: string | null;
  reason: string | null;
}

/** The outcome in force after following the supersession chain (depth 0 is the decision itself). */
export interface OutcomeInForce {
  decisionEventId: string;
  decisionOutcome: string;
  decisionAttributed: boolean;
  eventId: string;
  outcome: string;
  depth: number;
}

/**
 * The marker of a pending case whose signed request the relay has not
 * confirmed it holds (review 6, F1; shown since review 8, N1): why, since
 * when, and how many times the relay has been asked again. The case stays
 * pending and counts against the open-case budget until the relay confirms
 * the request or the re-check bound closes the case.
 */
export interface RequestUnconfirmed {
  reason: string | null;
  sinceMs: number | null;
  checks: number | null;
}

/** A case's decisions together with its state-machine position. */
export interface CaseHistoryView {
  decisions: CaseDecision[];
  /** Normalised status (legacy `published` reads as `elevated`); `null` from an older server. */
  status: string | null;
  statusReason: string | null;
  /** A pending case that records no request: it can never be decided. */
  requestUnbound: boolean;
  /** A pending case whose request the relay has not confirmed; `null` otherwise or from an older server. */
  requestUnconfirmed: RequestUnconfirmed | null;
  /** Forum-forward outcome by `decision_event_id`. */
  forumForward: Record<string, ForumForward>;
  supersessionInbox: SupersessionInboxEntry[];
  transitions: CaseTransition[];
  /** Absent from an older server: reads as not retryable, with no code or reason. */
  retry: CaseRetry;
  outcomeInForce: OutcomeInForce | null;
}

/** Statuses the server defines, for display. Legacy `published` is mapped to `elevated`. */
export function normaliseCaseStatus(v: unknown): string | null {
  const s = str(v);
  if (!s) return null;
  return s === 'published' ? 'elevated' : s;
}

/** Parse a forum-forward string such as `published`, `skipped: no relay` or `refused: bad key`. */
export function parseForumForward(v: unknown): ForumForward | null {
  const raw = str(v);
  if (!raw) return null;
  const trimmed = raw.trim();
  if (trimmed === 'published') return { kind: 'published', reason: null, raw };
  const m = /^(skipped|refused)\s*:?\s*(.*)$/s.exec(trimmed);
  if (m) {
    return { kind: m[1] as 'skipped' | 'refused', reason: m[2].length > 0 ? m[2] : null, raw };
  }
  return { kind: 'unknown', reason: null, raw };
}

function toInboxEntry(raw: unknown, fallback?: 'awaiting-target' | 'refused'): SupersessionInboxEntry | null {
  const r = obj(raw);
  if (!r) return null;
  const supersedingEventId = str(r.superseding_event_id);
  const state = r.state === 'awaiting-target' || r.state === 'refused' ? r.state : (fallback ?? null);
  if (!supersedingEventId || !state) return null;
  return {
    caseId: str(r.case_id),
    supersedingEventId,
    supersededEventId: str(r.superseded_event_id),
    state,
    reason: str(r.reason),
    signedAtS: ms(r.signed_at_s),
  };
}

function toTransition(raw: unknown): CaseTransition | null {
  const r = obj(raw);
  if (!r) return null;
  const toStatus = normaliseCaseStatus(r.to_status);
  const cause = str(r.cause);
  if (!toStatus || !cause) return null;
  return {
    caseId: str(r.case_id),
    fromStatus: normaliseCaseStatus(r.from_status),
    toStatus,
    cause,
    reason: str(r.reason),
    detail: str(r.detail),
    atMs: ms(r.at_ms),
  };
}

function rows<T>(v: unknown, parse: (x: unknown) => T | null): T[] {
  if (!Array.isArray(v)) return [];
  const out: T[] = [];
  for (const item of v) {
    const p = parse(item);
    if (p) out.push(p);
  }
  return out;
}

/** Parse a `request_unconfirmed` marker; `null` when absent or not an object. */
export function parseRequestUnconfirmed(raw: unknown): RequestUnconfirmed | null {
  const r = obj(raw);
  if (!r) return null;
  return { reason: str(r.reason), sinceMs: ms(r.since_ms), checks: ms(r.checks) };
}

/** The sentence for a request the relay has not confirmed. */
export function requestUnconfirmedText(u: RequestUnconfirmed): string {
  const since = u.sinceMs !== null ? ` since ${formatDecidedAt(u.sinceMs)}` : '';
  const checks = u.checks !== null ? `; ${u.checks} re-check(s) so far` : '';
  return `The relay has not confirmed it holds this case's request${since}${checks}. It is asked again each cycle; the case stays open, counting against the open-case budget, until the relay confirms it or the bound closes it.`;
}

/** Parse the `retry` object; anything absent or malformed reads as not retryable. */
export function parseCaseRetry(raw: unknown): CaseRetry {
  const r = obj(raw);
  return { retryable: r?.retryable === true, code: str(r?.code), reason: str(r?.reason) };
}

/** Parse `outcome_in_force`; `null` unless every field is well formed. */
export function parseOutcomeInForce(raw: unknown): OutcomeInForce | null {
  const r = obj(raw);
  if (!r) return null;
  const decisionEventId = str(r.decision_event_id);
  const decisionOutcome = str(r.decision_outcome);
  const eventId = str(r.event_id);
  const outcome = str(r.outcome);
  const depth = ms(r.depth);
  if (!decisionEventId || !decisionOutcome || !eventId || !outcome || depth === null || depth < 0) return null;
  return {
    decisionEventId,
    decisionOutcome,
    decisionAttributed: r.decision_attributed === true,
    eventId,
    outcome,
    depth,
  };
}

/** The "In force" line, shown only when the supersession chain changed the outcome (depth above 0). */
export function outcomeInForceText(o: OutcomeInForce | null): string | null {
  if (!o || o.depth <= 0) return null;
  return `In force: ${o.outcome} (superseded ${o.depth}×), event ${o.eventId.slice(0, 12)}`;
}

/** The sentence for a refused retry, by the server's code. */
export function retryRefusalSentence(code: string | null): string {
  switch (code) {
    case 'approval_superseded':
      return 'The forum superseded this approval; it cannot be retried. Re-propose the subject if it should still be applied.';
    case 'no_signed_approval':
      return 'This case has no signed approval to apply, so it cannot be retried.';
    case 'case_not_failed':
      return 'This case is not in the failed state, so there is nothing to retry.';
    case 'case_reproposed':
      return 'This case was re-proposed under a newer case; retry the new case instead.';
    case 'approval_not_readmittable':
      return 'This approval was recorded before signed decisions were kept, so it can never be applied again; re-propose the subject.';
    default:
      return 'The server did not offer a retry for this case.';
  }
}

/** A cause as shown to a person; the boot-time reconciliation gets its own words. */
export function causeText(cause: string): string {
  return cause === 'legacy_reconciliation' ? 'legacy reconciliation' : cause;
}

/**
 * Parse the whole history response. Every field added by the case state
 * machine is optional, so a response from an older server yields the decisions
 * with `status: null` and empty lists.
 */
export function parseCaseHistoryView(raw: unknown): CaseHistoryView {
  const r = obj(raw);
  const forumForward: Record<string, ForumForward> = {};
  const ff = obj(r?.forum_forward);
  if (ff) {
    for (const [eventId, value] of Object.entries(ff)) {
      const parsed = parseForumForward(value);
      if (parsed) forumForward[eventId] = parsed;
    }
  }
  return {
    decisions: parseCaseHistory(raw),
    status: normaliseCaseStatus(r?.status),
    statusReason: str(r?.status_reason),
    requestUnbound: r?.request_unbound === true,
    requestUnconfirmed: parseRequestUnconfirmed(r?.request_unconfirmed),
    forumForward,
    supersessionInbox: rows(r?.supersession_inbox, (x) => toInboxEntry(x)),
    transitions: rows(r?.transitions, toTransition),
    retry: parseCaseRetry(r?.retry),
    outcomeInForce: parseOutcomeInForce(r?.outcome_in_force),
  };
}

/** The history view an unloaded or failed fetch shows. */
export const EMPTY_CASE_HISTORY: CaseHistoryView = {
  decisions: [],
  status: null,
  statusReason: null,
  requestUnbound: false,
  requestUnconfirmed: null,
  forumForward: {},
  supersessionInbox: [],
  transitions: [],
  retry: { retryable: false, code: null, reason: null },
  outcomeInForce: null,
};

/** Shown on a pending case that records no request. */
export const requestUnboundText = 'This case records no request: re-propose it. It can never be decided.';

/** Shown against a decision the forum did not take. */
export const forumNotTakenText =
  'The forum did not take this decision, so no forum supersession can name it.';

/** Status words for the case badge. */
export function caseStatusText(status: string | null): string {
  switch (status) {
    case 'publish_failed':
      return 'publication failed';
    case 'elevated':
      return 'elevated';
    default:
      return status ?? 'unknown';
  }
}

/** Whether a status needs a human's eye (failure states). */
export function caseStatusIsFailure(status: string | null): boolean {
  return status === 'failed' || status === 'publish_failed' || status === 'abandoned';
}

/** A one-line description of a forum-forward outcome. */
export function forumForwardText(f: ForumForward): string {
  if (f.kind === 'published') return 'Forwarded to the forum: published';
  if (f.kind === 'skipped') return `Forum forward skipped${f.reason ? `: ${f.reason}` : ''}`;
  if (f.kind === 'refused') return `Forum refused${f.reason ? `: ${f.reason}` : ''}`;
  return `Forum forward: ${f.raw}`;
}

/** `from → to` for a transition; a first transition has no origin. */
export function transitionText(t: CaseTransition): string {
  return `${t.fromStatus ?? 'new'} → ${t.toStatus}`;
}

/** Whether a transition's `detail` is a link worth rendering (pull request for `elevating`). */
export function transitionLink(t: CaseTransition): string | null {
  return t.toStatus === 'elevating' && t.detail && /^https?:\/\//i.test(t.detail) ? t.detail : null;
}

/** One case with a reason, in the lifecycle report. */
export interface LifecycleCaseReason {
  caseId: string;
  reason: string | null;
}

/** A failed case, with whether a retry would be accepted. */
export interface LifecycleFailedCase extends LifecycleCaseReason {
  retryable: boolean;
  retryRefusal: { code: string; reason: string } | null;
}

/** Why a forum publication failed. `held_by_another_request` needs a human's decision. */
export type PublishFailureClass = 'held_by_another_request' | 'refused' | 'transient' | 'transport' | 'unknown';

/** A refused publication, with the server's classification of the failure. */
export interface LifecyclePublishFailed extends LifecycleCaseReason {
  reasonClass: PublishFailureClass;
}

/** A row an older version left with no way out, moved at boot. */
export interface LifecycleLegacyReconciled {
  caseId: string;
  from: string | null;
  to: string | null;
  reason: string | null;
  /** A pull-request URL when `to` is `elevating`. */
  detail: string | null;
  atMs: number | null;
}

/** A case being applied right now. */
export interface LifecycleApplying {
  caseId: string;
  claimedBy: string | null;
  atMs: number | null;
}

/** A decision the forum did not take, in the lifecycle report. */
export interface LifecycleForumForward {
  caseId: string;
  decisionEventId: string | null;
  forumForward: ForumForward;
}

/** The `GET /api/broker/cases/lifecycle` report. */
export interface CaseLifecycle {
  transitions: { from: string | null; to: string; cause: string }[];
  failed: LifecycleFailedCase[];
  publishFailed: LifecyclePublishFailed[];
  awaitingApplication: LifecycleCaseReason[];
  approvedWithoutSignedDecision: LifecycleCaseReason[];
  pendingWithoutRequest: { caseId: string; createdAt: string | null }[];
  supersessionsAwaitingTarget: SupersessionInboxEntry[];
  supersessionsRefused: SupersessionInboxEntry[];
  forumForwardNotPublished: LifecycleForumForward[];
  legacyReconciled: LifecycleLegacyReconciled[];
  elevatingWithoutPullRequest: { caseId: string }[];
  applying: LifecycleApplying[];
  /** Pending cases whose request the relay has not confirmed (informational: the bound closes them). */
  pendingUnconfirmed: ({ caseId: string } & RequestUnconfirmed)[];
  /** Case rows whose body could not be read: skipped by every read, listed here for a person. */
  unreadableCases: { caseId: string; error: string | null }[];
}

function caseReason(raw: unknown): LifecycleCaseReason | null {
  const r = obj(raw);
  const caseId = str(r?.case_id);
  return r && caseId ? { caseId, reason: str(r.reason) } : null;
}

function failedCase(raw: unknown): LifecycleFailedCase | null {
  const base = caseReason(raw);
  if (!base) return null;
  const r = obj(raw);
  const refusal = obj(r?.retry_refusal);
  const code = str(refusal?.code);
  const reason = str(refusal?.reason);
  return {
    ...base,
    retryable: r?.retryable === true,
    retryRefusal: refusal && code ? { code, reason: reason ?? '' } : null,
  };
}

function publishFailureClass(v: unknown): PublishFailureClass {
  return v === 'held_by_another_request' || v === 'refused' || v === 'transient' || v === 'transport' ? v : 'unknown';
}

function publishFailed(raw: unknown): LifecyclePublishFailed | null {
  const base = caseReason(raw);
  return base ? { ...base, reasonClass: publishFailureClass(obj(raw)?.reason_class) } : null;
}

/** The sentence for a publication failure class, or `null` for `unknown`. */
export function publishFailureText(c: PublishFailureClass): string | null {
  switch (c) {
    case 'held_by_another_request':
      return "Held by another request: another author opened this case id on the forum first (the forum's case-holding rule). The subject cannot be proposed under this id; see the forum's case-audit list. Accepted risk pending the owner's decision on per-agent case-id namespaces.";
    case 'transient':
      return 'the forum refused it temporarily and retries ran out';
    case 'transport':
      return 'the relay could not be reached, or did not confirm the request in time';
    case 'refused':
      return 'the forum refused it';
    default:
      return null;
  }
}

/** Parse the lifecycle report; absent or malformed lists read as empty. */
export function parseCaseLifecycle(raw: unknown): CaseLifecycle {
  const r = obj(raw);
  const createdAt = (x: unknown) => {
    const o = obj(x);
    const caseId = str(o?.case_id);
    if (!o || !caseId) return null;
    const c = o.created_at;
    return { caseId, createdAt: typeof c === 'number' ? new Date(c).toISOString() : str(c) };
  };
  return {
    transitions: rows(r?.transitions, (x) => {
      const o = obj(x);
      const to = normaliseCaseStatus(o?.to);
      const cause = str(o?.cause);
      return o && to && cause ? { from: normaliseCaseStatus(o.from), to, cause } : null;
    }),
    failed: rows(r?.failed, failedCase),
    publishFailed: rows(r?.publish_failed, publishFailed),
    awaitingApplication: rows(r?.awaiting_application, caseReason),
    approvedWithoutSignedDecision: rows(r?.approved_without_signed_decision, caseReason),
    pendingWithoutRequest: rows(r?.pending_without_request, createdAt),
    supersessionsAwaitingTarget: rows(r?.supersessions_awaiting_target, (x) => toInboxEntry(x, 'awaiting-target')),
    supersessionsRefused: rows(r?.supersessions_refused, (x) => toInboxEntry(x, 'refused')),
    forumForwardNotPublished: rows(r?.forum_forward_not_published, (x) => {
      const o = obj(x);
      const caseId = str(o?.case_id);
      const ff = parseForumForward(o?.forum_forward);
      return o && caseId && ff && ff.kind !== 'published'
        ? { caseId, decisionEventId: str(o.decision_event_id), forumForward: ff }
        : null;
    }),
    legacyReconciled: rows(r?.legacy_reconciled, (x) => {
      const o = obj(x);
      const caseId = str(o?.case_id);
      return o && caseId
        ? {
            caseId,
            from: normaliseCaseStatus(o.from),
            to: normaliseCaseStatus(o.to),
            reason: str(o.reason),
            detail: str(o.detail),
            atMs: ms(o.at_ms),
          }
        : null;
    }),
    elevatingWithoutPullRequest: rows(r?.elevating_without_pull_request, (x) => {
      const caseId = str(obj(x)?.case_id);
      return caseId ? { caseId } : null;
    }),
    applying: rows(r?.applying, (x) => {
      const o = obj(x);
      const caseId = str(o?.case_id);
      return o && caseId ? { caseId, claimedBy: str(o.claimed_by), atMs: ms(o.at_ms) } : null;
    }),
    pendingUnconfirmed: rows(r?.pending_unconfirmed, (x) => {
      const caseId = str(obj(x)?.case_id);
      const marker = parseRequestUnconfirmed(x);
      return caseId && marker ? { caseId, ...marker } : null;
    }),
    unreadableCases: rows(r?.unreadable_cases, (x) => {
      const o = obj(x);
      const caseId = str(o?.case_id);
      return o && caseId ? { caseId, error: str(o.error) } : null;
    }),
  };
}

/** The lifecycle report an unloaded or failed fetch shows. */
export const EMPTY_CASE_LIFECYCLE: CaseLifecycle = parseCaseLifecycle(null);

/**
 * Total number of cases needing attention in a lifecycle report. `applying`,
 * `legacyReconciled` and `pendingUnconfirmed` are informational and not
 * counted.
 */
export function lifecycleAttentionCount(l: CaseLifecycle): number {
  return (
    l.failed.length +
    l.publishFailed.length +
    l.awaitingApplication.length +
    l.approvedWithoutSignedDecision.length +
    l.pendingWithoutRequest.length +
    l.supersessionsAwaitingTarget.length +
    l.supersessionsRefused.length +
    l.forumForwardNotPublished.length +
    l.elevatingWithoutPullRequest.length +
    l.unreadableCases.length
  );
}

/** What the retry route answered. */
export interface RetryResult {
  ok: boolean;
  /** The server's error text on refusal (409), or a fallback. */
  error?: string;
  /** The server's refusal code (409), when it sent one. */
  code?: string;
}
