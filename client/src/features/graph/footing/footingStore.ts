/**
 * What the user asked about what a page rests on, and what they answered. It is this user's own
 * view: kept in memory until the session ends, never sent, never stored, never written to the graph.
 */
import { create } from 'zustand';
import type { Footing } from './footing';

export type Answer = 'matters' | 'handled' | 'not-needed' | 'cannot-tell';
export const ANSWERS: ReadonlyArray<readonly [Answer, string]> = [
  ['matters', 'Matters'], ['handled', 'Already handled'], ['not-needed', 'Not needed here'], ['cannot-tell', 'Cannot tell'],
];

/** What answers are kept under. Never the number, which a new load can give to another page. */
export const pageKey = (pageId: string | undefined, label: string): string => pageId ?? `name:${label}`;

/** A page as shown: `page` is its {@link pageKey}. */
export interface Named { id: string; page: string; label: string }
export interface NamedFooting { known: Named[]; suggested: Array<Named & { because: string[] }>; told: Footing['told'] }

interface Asked { label: string; reliance: string; answers: Record<string, { label: string; answer: Answer }> }

interface FootingState {
  /** The node asked about; the answer is shown for it alone. */
  askedFor: string | null;
  footing: NamedFooting | null;
  /** By page identity. */
  asked: Record<string, Asked>;
}
const EMPTY: FootingState = { askedFor: null, footing: null, asked: {} };
export const useFootingStore = create<FootingState>(() => EMPTY);

export const askFooting = (nodeId: string | null): void => useFootingStore.setState({ askedFor: nodeId, footing: null });
/** At the end of a session: the next person here learns nothing from the last. */
export const forgetFooting = (): void => useFootingStore.setState(EMPTY);

type Page = Pick<Named, 'page' | 'label'>;
function change(page: Page, edit: (a: Asked) => Asked): void {
  useFootingStore.setState(({ asked }) => ({
    asked: { ...asked, [page.page]: edit({ reliance: asked[page.page]?.reliance ?? '', answers: asked[page.page]?.answers ?? {}, label: page.label }) },
  }));
}

/** What the user relies on the page for, in their words. */
export const setReliance = (page: Page, reliance: string): void => change(page, (a) => ({ ...a, reliance }));

/** Give an answer; the same answer again takes it back. */
export const answerFooting = (page: Page, need: Page, answer: Answer): void => change(page, (a) => {
  const answers = { ...a.answers };
  if (answers[need.page]?.answer === answer) delete answers[need.page];
  else answers[need.page] = { label: need.label, answer };
  return { ...a, answers };
});

/** The checks to take away as text, and how all answers fell. */
export function checksText(asked: FootingState['asked']): string {
  const lines: string[] = [];
  const count: Record<Answer, number> = { matters: 0, handled: 0, 'not-needed': 0, 'cannot-tell': 0 };
  let pages = 0;
  for (const { label: page, reliance, answers } of Object.values(asked)) {
    const all = Object.values(answers);
    if (all.length === 0) continue;
    pages++;
    for (const { answer } of all) count[answer]++;
    const checks = all.filter((a) => a.answer === 'matters');
    if (checks.length === 0) continue;
    lines.push(reliance.trim() ? `${page}, relied on for: ${reliance.trim()}` : page, ...checks.map((c) => `- check ${c.label}`));
  }
  const total = ANSWERS.map(([key, words]) => `${words.toLowerCase()} ${count[key]}`).join(', ');
  return [...lines, `${pages} ${pages === 1 ? 'page' : 'pages'}: ${total}`].join('\n');
}
