/**
 * The questions as the signed-in person sees them (ADR-2281, ADR-2282).
 *
 * All of it is theirs alone: it is in memory only, and another person, or nobody, signed in empties
 * it. A reply that was asked for before that, or for a question that is no longer open, is dropped.
 *
 * Nothing here asks for more than what is on the screen. In particular no other question is fetched
 * ahead, but for one that somebody shows the room (`roomQuestions.ts`), and the list does not say which ones have been judged, because the server does not.
 */
import { create } from 'zustand';
import {
  CANDIDATE_CONFLICT_WORDING,
  type CandidateProposalDraft,
  type CandidateReply,
  type CandidateVerdict,
} from '../../types/generated/candidates';
import * as api from './candidateApi';
import type { Failure } from './candidateApi';
import type { ListEntry } from './readReply';
import {
  ERASED,
  GONE,
  NOT_SURE_STORED,
  REVISION_STORED,
  VERDICT_STORED,
} from './wording';

/** A failure with something to say. The answer of an unknown path has its own way: see `lost` and `absent`. */
export type Trouble = Exclude<Failure, { kind: 'not-found' }>;

export interface OpenQuestion {
  id: string;
  /** Null until the server has answered. */
  record: CandidateReply | null;
  /** Whether the person's next verdict is a revision. The record can be blind all the same: see `giveVerdict`. */
  judged: boolean;
  busy: boolean;
  /** What happened to the last verdict. */
  notice: string | null;
  trouble: Trouble | null;
  draft: CandidateProposalDraft | null;
}

interface Everything {
  /** Whether the server has the feature for this person. `unknown` shows as little as `absent`. */
  feature: 'unknown' | 'absent' | 'present';
  items: ListEntry[];
  more: boolean;
  /** The list is being read, or verdicts erased, or a run loaded. */
  busy: boolean;
  /** What happened, for the list. */
  notice: string | null;
  trouble: Trouble | null;
  open: OpenQuestion | null;
  /** Of the list, only the questions about the selected page are shown (`aboutPage.ts`). */
  about: boolean;
}

interface CandidateState extends Everything {
  person: string | null;
  /** The page selected in the graph, whoever is signed in. It is sent nowhere from here. */
  page: string | null;
  selectPage(page: string | null): void;
  /** Show only the questions about that page, or all. */
  showAbout(about: boolean): void;
  /** Somebody signed in, or nobody any more. Asks once whether there is anything for them. */
  signedInAs(person: string | null): Promise<void>;
  /** Read the list from its start. */
  readList(): Promise<void>;
  readMore(): Promise<void>;
  openQuestion(id: string): Promise<void>;
  closeQuestion(): void;
  /** Ask for the open question again: another person may have judged since. */
  readAgain(): Promise<void>;
  /** `room`: the shared room it is given in, if any. */
  giveVerdict(verdict: CandidateVerdict, room?: string): Promise<void>;
  draftProposal(): Promise<void>;
  eraseMine(): Promise<void>;
  /** Load a run (administrators). True if the server took it. */
  loadRun(bundle: string): Promise<boolean>;
}

const NOTHING: Everything = {
  feature: 'unknown',
  items: [],
  more: false,
  busy: false,
  notice: null,
  trouble: null,
  open: null,
  about: false,
};

/** The person's own latest verdict. The server lists each person's in the order they were given. */
export function latestOwn(record: CandidateReply | null): CandidateVerdict | null {
  if (record?.view !== 'revealed') return null;
  return record.verdicts.filter((v) => v.own).pop()?.verdict ?? null;
}

export const useCandidateStore = create<CandidateState>((set, get) => {
  /** Rises when the person changes, so that what was asked for the last one is not shown to the next. */
  let stay = 0;
  /** Rises when another question is opened, or none, or the same one is asked for again. */
  let turn = 0;
  /** The same for the list. */
  let reading = 0;

  /** The server says that there is nothing here for this person. */
  const absent = (): void => {
    turn += 1;
    reading += 1;
    set({ ...NOTHING, feature: 'absent' });
  };

  const onOpen = (change: Partial<OpenQuestion>): void =>
    set(({ open }) => ({ open: open && { ...open, ...change } }));

  /** One question is not found: back to the list, which also tells whether it was the feature that went. */
  const lost = async (): Promise<void> => {
    const mine = stay;
    turn += 1;
    set({ open: null });
    await get().readList();
    if (mine === stay && get().feature === 'present') set({ notice: GONE });
  };

  /** Fetch the open question, and say `notice` with it. */
  const fetchOpen = async (notice: string | null): Promise<void> => {
    const { open } = get();
    if (!open) return;
    const mine = ++turn;
    onOpen({ busy: true, trouble: null, notice, draft: null });
    const answer = await api.fetchCandidate(open.id);
    if (mine !== turn) return;
    if (answer.ok) onOpen({ busy: false, record: answer.value, judged: answer.value.view === 'revealed' });
    else if (answer.why.kind === 'not-found') await lost();
    else onOpen({ busy: false, trouble: answer.why });
  };

  const readFrom = async (after: string | undefined): Promise<void> => {
    const mine = ++reading;
    set({ busy: true, trouble: null, notice: null });
    const answer = await api.fetchList(after);
    if (mine !== reading) return;
    if (answer.ok) {
      const { items, more } = answer.value;
      const kept = after === undefined ? [] : get().items;
      const known = new Set(kept.map((entry) => entry.id));
      set({
        feature: 'present',
        busy: false,
        items: [...kept, ...items.filter((entry) => !known.has(entry.id))],
        more,
      });
    } else if (answer.why.kind === 'not-found') {
      absent();
    } else if (get().feature === 'present' || answer.why.kind === 'unavailable') {
      // Only the candidate routes give this refusal, so the feature is there.
      set({ feature: 'present', busy: false, trouble: answer.why });
    } else if (answer.why.kind === 'refused' && answer.why.byGate) {
      absent();
    } else {
      set({ busy: false });
    }
  };

  return {
    ...NOTHING,
    person: null,
    page: null,

    // Without a page there is nothing to narrow the list to, and the next page begins with all of it.
    selectPage: (page) => {
      if (page !== get().page) set({ page, ...(page === null && { about: false }) });
    },

    showAbout: (about) => {
      if (get().page !== null) set({ about });
    },

    signedInAs: async (person) => {
      const { person: was, feature, busy } = get();
      // The same person again repeats only a question that got no answer.
      if (person === was && (person === null || busy || feature !== 'unknown')) return;
      stay += 1;
      turn += 1;
      reading += 1;
      set({ ...NOTHING, person });
      if (person !== null) await readFrom(undefined);
    },

    readList: () => readFrom(undefined),

    readMore: async () => {
      const { items, more, busy } = get();
      if (more && !busy && items.length > 0) await readFrom(items[items.length - 1].id);
    },

    openQuestion: async (id) => {
      set({
        notice: null,
        open: { id, record: null, judged: false, busy: true, notice: null, trouble: null, draft: null },
      });
      await fetchOpen(null);
    },

    closeQuestion: () => {
      turn += 1;
      set({ open: null });
    },

    readAgain: () => fetchOpen(null),

    giveVerdict: async (verdict, room) => {
      const { open } = get();
      if (!open?.record || open.busy) return;
      const mine = ++turn;
      onOpen({ busy: true, notice: null, trouble: null, draft: null });
      const answer = await api.sendVerdict(open.id, {
        verdict,
        basis: open.record.basis,
        ...(open.judged && { revision: true }),
        ...(room !== undefined && { room }),
      });
      if (mine !== turn) return;
      if (answer.ok) {
        const notice = open.judged ? REVISION_STORED : VERDICT_STORED;
        onOpen({ busy: false, record: answer.value, judged: true, notice });
      } else if ('conflict' in answer) {
        // The evidence is another one now. Someone who has judged gets the blind form too, and their
        // next verdict is still a revision. Nothing is sent again by itself.
        if (answer.conflict === 'basis-changed') {
          onOpen({ busy: false, record: answer.fresh, notice: CANDIDATE_CONFLICT_WORDING['basis-changed'] });
        } else {
          await fetchOpen(CANDIDATE_CONFLICT_WORDING[answer.conflict]);
        }
      } else if (answer.why.kind === 'not-found') {
        await lost();
      } else {
        const unsure = answer.why.kind === 'unreachable';
        onOpen({
          busy: false,
          trouble: unsure ? { ...answer.why, text: `${answer.why.text} ${NOT_SURE_STORED}` } : answer.why,
        });
      }
    },

    draftProposal: async () => {
      const { open } = get();
      if (!open || open.busy || latestOwn(open.record) !== 'worth-pursuing') return;
      const mine = ++turn;
      onOpen({ busy: true, notice: null, trouble: null });
      const answer = await api.fetchDraft(open.id);
      if (mine !== turn) return;
      if (answer.ok) onOpen({ busy: false, draft: answer.value });
      else if (answer.why.kind === 'not-found') await lost();
      else onOpen({ busy: false, trouble: answer.why });
    },

    eraseMine: async () => {
      const mine = stay;
      set({ busy: true, notice: null, trouble: null });
      const answer = await api.eraseMyVerdicts();
      if (mine !== stay) return;
      if (answer.ok) {
        // What a verdict had revealed goes with the verdict.
        turn += 1;
        set({ busy: false, open: null, notice: ERASED });
      } else if (answer.why.kind === 'not-found') absent();
      else set({ busy: false, trouble: answer.why });
    },

    loadRun: async (bundle) => {
      const mine = stay;
      set({ busy: true, notice: null, trouble: null });
      const answer = await api.sendRun(bundle);
      if (mine !== stay) return false;
      if (answer.ok) {
        await readFrom(undefined);
        return true;
      }
      if (answer.why.kind === 'not-found') absent();
      else set({ busy: false, trouble: answer.why });
      return false;
    },
  };
});
