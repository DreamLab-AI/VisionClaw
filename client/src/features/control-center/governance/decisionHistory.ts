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
