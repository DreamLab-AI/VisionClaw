// The human's governance decision as a signed Nostr kind-31403 event.
//
// The estate's rule (the "golden thread"): a shared fact changes only when an
// applied change cites a human-signed decision bound to the agent-signed
// proposal it answers. The forum's governance contract defines the event
// (nostr-rust-forum `contracts/governance/v1`, generated from
// `nostr-bbs-core`; a verbatim copy is in `__fixtures__/governance-v1/`):
//
//   kind     31403
//   tags     ["d", <case id>]            the case, equal to the request's `d`
//            ["e", <31402 event id>]     the request this decision answers
//   content  {"action", "case_id"?, "iri"?, "reasoning"?}  canonical JSON
//
// The server attributes a decision only when this event verifies, binds to the
// stored case and is signed by a key on its approver roster
// (`src/services/signed_decision.rs`). Hashing and signing are nostr-tools'
// (`getEventHash` and the signer's own `finalizeEvent` or NIP-07 `signEvent`);
// nothing cryptographic is written here.

import { verifyEvent, type EventTemplate, type VerifiedEvent } from 'nostr-tools/pure';
import type { Event as NostrEvent } from 'nostr-tools';
import { MIN_RATIONALE_CHARS, rationaleLength, rationaleRequired } from './brokerCaseQueue';

/** Kind of the human's decision (the contract's `action-response`). */
export const DECISION_KIND = 31403;

/** The decision verbs the contract allows (`manifest.json` `decision_actions`). */
export const DECISION_ACTIONS = [
  'approve',
  'reject',
  'amend',
  'delegate',
  'promote',
  'demote',
  'precedent',
] as const;

/**
 * Verbs that resolve a case and so need the human's own words at a high or
 * critical tier (`nostr_bbs_core::governance::outcome_requires_rationale`).
 * Only `precedent`, which records a scope on an already decided case, is not
 * gated.
 */
export function outcomeRequiresRationale(action: string): boolean {
  return action !== 'precedent' && (DECISION_ACTIONS as readonly string[]).includes(action);
}

/** Why the client will not build or send a decision. */
export class DecisionRefused extends Error {
  constructor(
    readonly code:
      | 'rationale_required'
      | 'unknown_action'
      | 'no_case'
      | 'no_request'
      | 'signer_altered_event'
      | 'signature_invalid',
    message: string,
  ) {
    super(message);
    this.name = 'DecisionRefused';
  }
}

/**
 * The contract's rationale rule (`check_rationale`): on a high or critical
 * case, a resolving decision needs at least [`MIN_RATIONALE_CHARS`] Unicode
 * scalars after trimming. Returns the message to show, or `undefined` when the
 * rationale is acceptable. Never supplies text of its own.
 */
export function rationaleShortfall(
  tier: string | undefined,
  action: string,
  reasoning: string,
): string | undefined {
  if (!rationaleRequired(tier) || !outcomeRequiresRationale(action)) return undefined;
  const chars = rationaleLength(reasoning);
  if (chars >= MIN_RATIONALE_CHARS) return undefined;
  const t = tier!.trim().toLowerCase();
  return chars === 0
    ? `A ${t}-risk case needs your own rationale: at least ${MIN_RATIONALE_CHARS} characters.`
    : `A ${t}-risk case needs your own rationale: at least ${MIN_RATIONALE_CHARS} characters (${chars} so far).`;
}

/**
 * Canonical JSON for event content (contract rule `content_key_order`):
 * compact, every object's keys sorted by UTF-16 code unit, arrays in order.
 * Each object is written from its sorted key list, because a JavaScript object
 * would list integer-like keys first whatever order they were inserted in.
 */
export function canonicalJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    const obj = value as Record<string, unknown>;
    const keys = Object.keys(obj)
      .filter((k) => obj[k] !== undefined)
      .sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(obj[k])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

/** What a human decided, and about which signed request. */
export interface DecisionInput {
  /** The case id: the `d` tag of the request and of this decision. */
  caseId: string;
  /** The id of the agent's signed kind-31402 request this decision answers. */
  requestEventId: string;
  /** One of [`DECISION_ACTIONS`]. */
  action: string;
  /** The human's own words, verbatim. May be empty where the tier allows. */
  reasoning: string;
  /** The subject IRI, when the case names one. */
  iri?: string;
  /** The case's risk tier; `high` and `critical` require a rationale. */
  tier?: string;
  /** Seconds since the Unix epoch; defaults to now. */
  createdAt?: number;
}

const HEX64 = /^[0-9a-f]{64}$/;

/**
 * The unsigned kind-31403 for `input`, refusing anything the contract refuses.
 * The reasoning is carried exactly as the human typed it.
 */
export function buildDecisionTemplate(input: DecisionInput): EventTemplate {
  const caseId = input.caseId.trim();
  if (caseId.length === 0) throw new DecisionRefused('no_case', 'The decision names no case.');
  if (!HEX64.test(input.requestEventId)) {
    throw new DecisionRefused(
      'no_request',
      'This case has no signed request to answer, so a decision on it cannot be signed.',
    );
  }
  if (!(DECISION_ACTIONS as readonly string[]).includes(input.action)) {
    throw new DecisionRefused('unknown_action', `'${input.action}' is not a decision the contract allows.`);
  }
  const shortfall = rationaleShortfall(input.tier, input.action, input.reasoning);
  if (shortfall) throw new DecisionRefused('rationale_required', shortfall);

  return {
    kind: DECISION_KIND,
    created_at: input.createdAt ?? Math.floor(Date.now() / 1000),
    tags: [
      ['d', caseId],
      ['e', input.requestEventId],
    ],
    content: canonicalJson({
      action: input.action,
      case_id: caseId,
      iri: input.iri,
      reasoning: input.reasoning,
    }),
  };
}

/**
 * Signs an event template with the human's own key and returns the signed
 * event. In the app this is `nostrAuth.signHumanEvent` (passkey-derived key or
 * NIP-07 extension, never the per-session delegated key).
 */
export type DecisionSigner = (template: EventTemplate) => Promise<NostrEvent>;

/**
 * Build, sign and check the human's decision. The signed event must be the
 * template the human was shown (same kind, time, tags and content) and must
 * verify; a signer that changes anything is refused.
 */
export async function signDecision(input: DecisionInput, signer: DecisionSigner): Promise<VerifiedEvent> {
  const template = buildDecisionTemplate(input);
  const signed = await signer(template);
  const same =
    signed.kind === template.kind &&
    signed.created_at === template.created_at &&
    signed.content === template.content &&
    JSON.stringify(signed.tags) === JSON.stringify(template.tags);
  if (!same) {
    throw new DecisionRefused('signer_altered_event', 'The signer returned a different event than it was asked to sign.');
  }
  if (!verifyEvent(signed)) {
    throw new DecisionRefused('signature_invalid', 'The signed decision does not verify.');
  }
  return signed as VerifiedEvent;
}
