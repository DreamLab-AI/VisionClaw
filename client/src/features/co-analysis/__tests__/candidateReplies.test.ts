/**
 * The desktop's readers on the shared replies (T22). `tests/candidate-replies.json` is written from
 * the server's types by `crates/visionclaw-candidate/tests/reply_fixture.rs`, so this fails when the
 * server and this client no longer mean the same.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import shared from '../../../../../tests/candidate-replies.json';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import {
  CANDIDATE_CONFLICT_WORDING,
  CANDIDATE_KIND_WORDING,
  CANDIDATE_PASSAGE_WORDING,
  CANDIDATE_QUESTION_WORDING,
  CANDIDATE_REFUSAL_WORDING,
  CANDIDATE_SIMPLEST_WORDING,
} from '../../../types/generated/candidates';
import { fetchCandidate, sendVerdict } from '../candidateApi';
import { readCandidate, readDraft, readFreshBlind, readList, readRefusal } from '../readReply';
import { askedText, titlesOf } from '../wording';

type Json = Record<string, unknown>;

/** What only a revealed reply has. */
const HIDDEN = ['findings', 'verdicts', 'verdictRemoved'];
const revealedPart = Object.fromEntries(HIDDEN.map((key) => [key, (shared.revealed[0] as Json)[key]]));

/** As `UnifiedApiClient` throws for a status that is not a success. */
const refusedWith = (status: number, data: unknown) => Object.assign(new Error(`status ${status}`), { status, data });

/** `value` with a field that this client does not know in every object of it. */
function newer(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(newer);
  if (typeof value !== 'object' || value === null) return value;
  return { ...Object.fromEntries(Object.entries(value).map(([k, v]) => [k, newer(v)])), addedLater: 1 };
}

function expectBlind(reply: object | null): void {
  expect(reply).not.toBeNull();
  for (const key of HIDDEN) expect(reply).not.toHaveProperty(key);
}

afterEach(() => vi.restoreAllMocks());

describe('the shared replies', () => {
  it('lists: every entry is read whole', () => {
    for (const list of shared.list) {
      const expected = { items: list.items.map((item) => ({ id: item.id, item })), more: list.more };
      expect(readList(list)).toEqual(expected);
      expect(readList(newer(list))).toEqual(expected);
    }
    const synthetic = shared.list.flatMap((list) => list.items.map((item) => item.synthetic));
    expect(new Set(synthetic)).toEqual(new Set([true, false]));
  });

  it('candidates, blind and revealed: every field is read and none is invented', () => {
    for (const reply of [...shared.blind, ...shared.revealed]) {
      expect(readCandidate(reply)).toEqual(reply);
      expect(readCandidate(newer(reply))).toEqual(reply);
    }
    expect(new Set(shared.blind.map((reply) => reply.synthetic))).toEqual(new Set([true, false]));
  });

  it('every kind of question is worded, with every page and relation filled in', () => {
    const codes = shared.list.flatMap((list) => list.items.map((item) => item.wording));
    expect(new Set(codes)).toEqual(new Set(Object.keys(CANDIDATE_QUESTION_WORDING)));
    const kinds = shared.blind.map((reply) => reply.question.kind);
    expect(new Set(kinds)).toEqual(new Set(Object.keys(CANDIDATE_KIND_WORDING)));
    for (const { item } of readList(shared.list[0])?.items ?? []) {
      expect(item).not.toBeNull();
      if (item) expect(askedText(item.wording, item.question, titlesOf(item.pages))).toMatch(/^[^{}]+\?$/);
    }
  });

  it('the blind reader keeps no revealed field', () => {
    for (const reply of shared.blind) {
      const leaking = { ...reply, ...revealedPart };
      const read = readCandidate(leaking);
      expectBlind(read);
      expect(read).toEqual(reply);
    }
    for (const reply of shared.revealed) {
      expectBlind(readCandidate({ ...reply, view: 'blind' }));
      expectBlind(readFreshBlind(reply));
    }
  });

  it('a kind from a newer server is not known', () => {
    const reply = { ...shared.blind[0], question: { ...shared.blind[0].question, kind: 'same-shape' } };
    expect(readCandidate(reply)).toBeNull();
    const [first] = shared.list[0].items;
    const list = { items: [{ ...first, question: reply.question }], more: false };
    expect(readList(list)).toEqual({ items: [{ id: first.id, item: null }], more: false });
  });

  it('has a passage in each state, and each one but a shown passage has a wording', () => {
    const states = shared.blind.flatMap((reply) => reply.passagesFor.map((p) => p.state.status));
    expect(new Set(states)).toEqual(new Set(['shown', ...Object.keys(CANDIDATE_PASSAGE_WORDING)]));
    const simplest = shared.revealed.flatMap((reply) => reply.findings.map((f) => f.finding.simplest.status));
    expect(new Set(simplest)).toEqual(new Set(['found', ...Object.keys(CANDIDATE_SIMPLEST_WORDING)]));
  });

  it('the three conflicts to a verdict', async () => {
    expect(Object.keys(shared.conflicts).sort()).toEqual(Object.keys(CANDIDATE_CONFLICT_WORDING).sort());
    const post = vi.spyOn(unifiedApiClient, 'post');
    const send = () => sendVerdict(shared.blind[0].id, { verdict: 'wrong', basis: shared.blind[0].basis });

    for (const conflict of ['already-given', 'nothing-to-revise'] as const) {
      post.mockRejectedValueOnce(refusedWith(409, shared.conflicts[conflict]));
      expect(await send()).toEqual({ ok: false, conflict });
    }

    const changed = shared.conflicts['basis-changed'];
    post.mockRejectedValueOnce(refusedWith(409, { ...changed, candidate: { ...changed.candidate, ...revealedPart } }));
    const answer = await send();
    expect(answer).toEqual({ ok: false, conflict: 'basis-changed', fresh: { view: 'blind', ...changed.candidate } });
    expectBlind('fresh' in answer ? answer.fresh : null);
  });

  it('every refusal, shown in the words of its code', async () => {
    expect(Object.keys(shared.refusals).sort()).toEqual(Object.keys(CANDIDATE_REFUSAL_WORDING).sort());
    const get = vi.spyOn(unifiedApiClient, 'get');
    for (const [code, body] of Object.entries(shared.refusals)) {
      const at = 'at' in body ? { line: body.at.line, column: body.at.column } : undefined;
      expect(readRefusal(body)).toEqual({ error: code, ...(at && { at }) });
      get.mockRejectedValueOnce(refusedWith(422, body));
      const answer = await fetchCandidate(shared.blind[0].id);
      const words = CANDIDATE_REFUSAL_WORDING[code as keyof typeof CANDIDATE_REFUSAL_WORDING];
      expect(answer).toMatchObject({ ok: false, why: { text: expect.stringContaining(words) } });
    }
  });

  it('the proposal draft', () => {
    expect(readDraft(shared.proposalDraft)).toEqual(shared.proposalDraft);
    expect(readDraft(newer(shared.proposalDraft))).toEqual(shared.proposalDraft);
  });
});
