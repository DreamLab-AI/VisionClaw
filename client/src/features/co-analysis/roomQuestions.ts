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
}

/**
 * The room has to leave a question open this long before it is fetched, so that somebody who opens
 * and closes many does not use up the requests that everybody here may make in a minute.
 */
const STANDS_STILL_MS = 400;

/** By identifier. `gone`: there is no such question for this person. `unanswered`: nobody knows. */
const useFetched = create<{ answers: ReadonlyMap<string, Asked | 'gone' | 'unanswered'> }>(() => ({ answers: new Map() }));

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
    return [{ id, who, asked: answer === 'unanswered' ? null : answer }];
  }), [participants, answers]);
}

/** Fetches them, and marks the pages of the first. Mount once. */
export function useRoomQuestions(): void {
  const present = useCandidateStore((s) => s.feature === 'present');
  const person = useCandidateStore((s) => s.person);
  const wanted = useRoomStore((s) => (present ? [...showing(s.participants).keys()].join(' ') : ''));

  useEffect(() => {
    const ids = wanted.split(' ').filter((id) => id !== '');
    let stopped = false;
    const fetchThem = async (): Promise<void> => {
      for (const id of ids) {
        if (stopped) return;
        if (useFetched.getState().answers.has(id)) continue;
        const answer = await api.fetchCandidate(id);
        if (stopped) return;
        let kept: Asked | 'gone' | 'unanswered' = 'unanswered';
        if (answer.ok) {
          const { question, paths, wording, pages, synthetic } = answer.value;
          kept = { question: { ...question, paths }, wording, pages, synthetic };
        } else if (answer.why.kind === 'not-found') kept = 'gone';
        useFetched.setState(({ answers }) => ({ answers: new Map(answers).set(id, kept) }));
      }
    };
    const start = setTimeout(() => void fetchThem(), STANDS_STILL_MS);
    // One that nobody shows any more is forgotten, so that it is asked for anew the next time.
    useFetched.setState(({ answers }) => ({ answers: new Map([...answers].filter(([id]) => ids.includes(id))) }));
    return () => { stopped = true; clearTimeout(start); };
  }, [wanted, person]);
  useEffect(() => () => useFetched.setState({ answers: new Map() }), [person]);

  const first = useQuestionsInRoom().find((q) => q.asked)?.asked?.question ?? null;
  useEffect(() => {
    markRoomQuestion(first);
    return () => markRoomQuestion(null);
  }, [first]);
}
