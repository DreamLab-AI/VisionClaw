/**
 * The candidate routes (ADR-2281). The shared client signs each request with the person's key, body
 * included. Nothing is repeated by itself and nothing is logged: a 404 here is the ordinary answer of
 * a server without the feature, and says nothing about why.
 */
import { unifiedApiClient, type ApiError, type RequestConfig } from '../../services/api/UnifiedApiClient';
import {
  CANDIDATE_REFUSAL_WORDING,
  type CandidateProposalDraft,
  type CandidateReply,
  type CandidateVerdictRequest,
} from '../../types/generated/candidates';
import { readCandidate, readDraft, readFreshBlind, readList, readRefusal, type ListEntry } from './readReply';
import { NOT_KNOWN_HERE, NOT_SIGNED, TOO_OFTEN, UNREACHABLE, bundleFault, unexplained } from './wording';

const ROUTE = '/candidates';
const QUIET: RequestConfig = { retries: 0, quiet: true };
const UNAUTHORISED = 401;
const FORBIDDEN = 403;
const NOT_FOUND = 404;
const TOO_MANY = 429;

/** Why there is no answer, with the sentence to show. */
export type Failure =
  /**
   * The answer of a path that does not exist: a 404, or for a write by somebody without the role a 403
   * without a code. Not there, hidden, erased, no right to it, or no such feature: nobody says which.
   */
  | { kind: 'not-found' }
  /** The server cannot say yet. */
  | { kind: 'unavailable'; text: string }
  /** No answer, so it is not known whether a write was carried out. */
  | { kind: 'unreachable'; text: string }
  | { kind: 'refused'; text: string; /** By the gate in front of every path, for want of a signature it takes. */ byGate?: true };

export type Answer<T> = { ok: true; value: T } | { ok: false; why: Failure };

export type VerdictAnswer =
  | Answer<CandidateReply>
  | { ok: false; conflict: 'basis-changed'; fresh: CandidateReply }
  | { ok: false; conflict: 'already-given' | 'nothing-to-revise' };

function failureOf(error: unknown): Failure {
  const e = error as Partial<ApiError>;
  // Without a signature every answer is that of a stranger.
  if (e.unsigned) return { kind: 'refused', text: NOT_SIGNED };
  if (e.status === NOT_FOUND) return { kind: 'not-found' };
  const refusal = readRefusal(e.data);
  if (refusal) {
    const words = CANDIDATE_REFUSAL_WORDING[refusal.error];
    const text = refusal.at ? `${words} ${bundleFault(refusal.at.line, refusal.at.column)}` : words;
    return { kind: refusal.error === 'unavailable' ? 'unavailable' : 'refused', text };
  }
  if (e.status === FORBIDDEN) return { kind: 'not-found' };
  if (e.status === UNAUTHORISED) return { kind: 'refused', text: unexplained(e.status), byGate: true };
  if (e.status === TOO_MANY) return { kind: 'unavailable', text: TOO_OFTEN };
  return e.status ? { kind: 'refused', text: unexplained(e.status) } : { kind: 'unreachable', text: UNREACHABLE };
}

/** Send, and read what comes back with `read`. */
async function ask<T>(request: Promise<{ data: unknown }>, read: (data: unknown) => T | null): Promise<Answer<T>> {
  try {
    const value = read((await request).data);
    return value === null ? { ok: false, why: { kind: 'refused', text: NOT_KNOWN_HERE } } : { ok: true, value };
  } catch (error) {
    return { ok: false, why: failureOf(error) };
  }
}

const done = (): true => true;
/** An identifier in an address. Its colons stay, so that no proxy can rewrite what has been signed. */
const inAddress = (id: string): string => encodeURIComponent(id).replace(/%3A/g, ':');
const pathOf = (id: string): string => `${ROUTE}/${inAddress(id)}`;

/** The entries after `after`, or the first ones. How many is left to the server. */
export function fetchList(after?: string): Promise<Answer<{ items: ListEntry[]; more: boolean }>> {
  const query = after === undefined ? '' : `?after=${inAddress(after)}`;
  return ask(unifiedApiClient.get(`${ROUTE}${query}`, QUIET), readList);
}

export function fetchCandidate(id: string): Promise<Answer<CandidateReply>> {
  return ask(unifiedApiClient.get(pathOf(id), QUIET), readCandidate);
}

export async function sendVerdict(id: string, request: CandidateVerdictRequest): Promise<VerdictAnswer> {
  try {
    const { data } = await unifiedApiClient.post<unknown>(`${pathOf(id)}/verdicts`, request, QUIET);
    const value = readCandidate(data);
    return value ? { ok: true, value } : { ok: false, why: { kind: 'refused', text: NOT_KNOWN_HERE } };
  } catch (error) {
    const said = (error as Partial<ApiError>).data as { error?: unknown; candidate?: unknown } | null | undefined;
    if (said?.error === 'already-given' || said?.error === 'nothing-to-revise') {
      return { ok: false, conflict: said.error };
    }
    if (said?.error === 'basis-changed') {
      const fresh = readFreshBlind(said.candidate);
      return fresh
        ? { ok: false, conflict: 'basis-changed', fresh }
        : { ok: false, why: { kind: 'refused', text: NOT_KNOWN_HERE } };
    }
    return { ok: false, why: failureOf(error) };
  }
}

export function fetchDraft(id: string): Promise<Answer<CandidateProposalDraft>> {
  return ask(unifiedApiClient.get(`${pathOf(id)}/proposal`, QUIET), readDraft);
}

export function eraseMyVerdicts(): Promise<Answer<true>> {
  return ask(unifiedApiClient.delete(`${ROUTE}/verdicts/mine`, QUIET), done);
}

/** Load a run. `bundle` is sent as it is: its digest is over these bytes. */
export function sendRun(bundle: string): Promise<Answer<true>> {
  return ask(unifiedApiClient.post(`${ROUTE}/runs`, bundle, QUIET), done);
}
