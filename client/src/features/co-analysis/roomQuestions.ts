/**
 * The questions that others show the room (ADR-2282, point 7).
 *
 * The room gives an identifier and no more. What it asks is fetched here from the ordinary route,
 * signed by the person who is signed in, so what they may see is decided for them alone. Of the
 * answer only what a person without a verdict would be given is kept, and only what names the
 * question or places its mark. If the answer is that there is no such question, nothing shows that one was named.
 */
import { useEffect, useMemo } from 'react';
import { create } from 'zustand';
import type { CandidatePageTitle, CandidateQuestionCode } from '../../types/generated/candidates';
import { personName } from '../room-presence/personLook';
import { useRoomStore, type Participant } from '../room-presence/roomStore';
import * as api from './candidateApi';
import type { MarkedQuestion } from './candidateMarkLayout';
import { useCandidateStore } from './candidateStore';
import { markRoomQuestion } from './markStore';

/** What is asked. */
export interface Asked {
  question: MarkedQuestion;
  wording: CandidateQuestionCode;
  pages: CandidatePageTitle[];
  synthetic: boolean;
}

export interface QuestionInRoom {
  id: string;
  /** Those who show it, by name. */
  who: string[];
  /** Null if the server gave no answer: then the panel says who shows one, and opening it asks again. */
  asked: Asked | null;
  /** It was not asked for, because the room has used up `ROOM_FETCHES`. Opening it reads it. */
  unread: boolean;
}

/**
 * The room has to leave a question open this long before it is fetched, so that somebody who opens
 * and closes many does not use up the requests that everybody here may make in a minute.
 */
const STANDS_STILL_MS = 400;
/**
 * How many questions the room, all of it together, can make this client fetch in `ROOM_FETCH_SPAN_MS`.
 * The server lets a person make 120 requests a minute from all their devices, so a desk and a headset
 * that both use this up leave two thirds of them for what the person does. What they do is not counted here.
 */
export const ROOM_FETCHES = 20;
const ROOM_FETCH_SPAN_MS = 60_000;
/** How long an answer is kept after nobody shows the question any more: one that comes back costs nothing. */
const KEPT_MS = 60_000;

/** `gone`: there is no such question for this person. `unanswered`: nobody knows. `unread`: not asked for yet. */
type Answer = Asked | 'gone' | 'unanswered' | 'unread';

const useFetched = create<{ answers: ReadonlyMap<string, Answer> }>(() => ({ answers: new Map() }));
/** Since when nobody shows it, for each answer that is kept all the same. */
const left = new Map<string, number>();
/** What the room showed when that was last looked at. */
let shownNow: readonly string[] = [];
/** On their way. */
const asking = new Set<string>();
/** When this person's client fetched something because of the room. Signing in again does not empty it. */
let spent: { person: string | null; at: number[] } = { person: null, at: [] };

/** How long until the room may cause another request: 0 if it may now. */
function untilNext(person: string | null, now: number): number {
  if (spent.person !== person) spent = { person, at: [] };
  spent.at = spent.at.filter((at) => now - at < ROOM_FETCH_SPAN_MS);
  return spent.at.length < ROOM_FETCHES ? 0 : spent.at[0] + ROOM_FETCH_SPAN_MS - now;
}

const learn = (id: string, answer: Answer): void =>
  useFetched.setState(({ answers }) => ({ answers: new Map(answers).set(id, answer) }));

function forgetAll(): void {
  left.clear();
  asking.clear();
  useFetched.setState({ answers: new Map() });
}

/** Forgets what nobody has shown for `KEPT_MS`, and what was never read. `ids` are shown now. */
function tidy(ids: readonly string[], now: number): void {
  shownNow = ids;
  const { answers } = useFetched.getState();
  const kept = new Map(answers);
  for (const [id, answer] of answers) {
    const since = left.get(id);
    if ((since !== undefined && now - since >= KEPT_MS) || (answer === 'unread' && !ids.includes(id))) kept.delete(id);
    if (ids.includes(id) || !kept.has(id)) left.delete(id);
    else if (since === undefined) left.set(id, now);
  }
  if (kept.size !== answers.size) useFetched.setState({ answers: kept });
}

/** Who shows which question, in the order of the room. */
function showing(participants: readonly Participant[]): Map<string, string[]> {
  const shown = new Map<string, string[]>();
  for (const { candidate, name, did, surface } of participants) {
    if (candidate === null) continue;
    const who = shown.get(candidate) ?? [];
    const called = personName(name, did, surface);
    if (!who.includes(called)) shown.set(candidate, [...who, called]);
  }
  return shown;
}

export function useQuestionsInRoom(): QuestionInRoom[] {
  const participants = useRoomStore((s) => s.participants);
  const answers = useFetched((s) => s.answers);
  return useMemo(() => [...showing(participants)].flatMap(([id, who]) => {
    const answer = answers.get(id);
    if (answer === undefined || answer === 'gone') return [];
    return [{ id, who, asked: typeof answer === 'string' ? null : answer, unread: answer === 'unread' }];
  }), [participants, answers]);
}

/** Fetch what the room shows as `id`, for `person`. */
async function fetchOne(id: string, person: string | null): Promise<void> {
  spent.at.push(performance.now());
  asking.add(id);
  const answer = await api.fetchCandidate(id);
  // Somebody else is signed in now, or the same person again.
  if (!asking.delete(id) || useCandidateStore.getState().person !== person) return;
  // Taken back while it was asked for. It may come back.
  if (!shownNow.includes(id)) left.set(id, performance.now());
  if (answer.ok) {
    const { question, paths, wording, pages, synthetic } = answer.value;
    learn(id, { question: { ...question, paths }, wording, pages, synthetic });
  } else learn(id, answer.why.kind === 'not-found' ? 'gone' : 'unanswered');
}

/** Fetches them, and marks the pages of the first. Mount once. */
export function useRoomQuestions(): void {
  const present = useCandidateStore((s) => s.feature === 'present');
  const person = useCandidateStore((s) => s.person);
  const wanted = useRoomStore((s) => (present ? [...showing(s.participants).keys()].join(' ') : ''));

  useEffect(() => {
    const ids = wanted.split(' ').filter((id) => id !== '');
    let stopped = false;
    let next: ReturnType<typeof setTimeout> | undefined;
    const fetchThem = async (): Promise<void> => {
      let wait = 0;
      for (const id of ids) {
        if (stopped) return;
        if ((useFetched.getState().answers.get(id) ?? 'unread') !== 'unread' || asking.has(id)) continue;
        const more = untilNext(person, performance.now());
        if (more === 0) await fetchOne(id, person);
        else learn(id, 'unread');
        wait = Math.max(wait, more);
      }
      if (wait > 0 && !stopped) next = setTimeout(() => void fetchThem(), wait);
    };
    tidy(ids, performance.now());
    next = setTimeout(() => void fetchThem(), STANDS_STILL_MS);
    return () => { stopped = true; clearTimeout(next); };
  }, [wanted, person]);
  useEffect(() => forgetAll, [person]);

  const first = useQuestionsInRoom().find((q) => q.asked)?.asked?.question ?? null;
  useEffect(() => {
    markRoomQuestion(first);
    return () => markRoomQuestion(null);
  }, [first]);
}
