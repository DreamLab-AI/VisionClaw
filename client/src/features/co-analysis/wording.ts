/**
 * The sentences of the Questions panel.
 *
 * Whatever the server has a code for is worded by the generated `CANDIDATE_*_WORDING` tables, so that
 * the desk and the headset say the same (ADR-2282, point 1). This file fills their braces, and has
 * the words for what has no table: the states of a passage, the outcomes of a verdict, and the
 * panel's own labels. None of them says that the feature improves discovery (point 8).
 */
import {
  CANDIDATE_QUESTION_WORDING,
  type CandidatePageTitle,
  type CandidatePassageState,
  type CandidateQuestion,
  type CandidateQuestionCode,
  type CandidateSimplestMethod,
} from '../../types/generated/candidates';

export const FEATURE = 'Questions';
/** ADR-2279, point 6. */
export const EXPERIMENT = 'Experiment. No method has passed its test yet.';
/** ADR-2279, point 7. */
export const SYNTHETIC = 'Synthetic data: made-up test data';
export const NOT_AVAILABLE_YET = 'Not available yet.';

export const NOT_KNOWN_HERE = 'The server sent something that this version of the page cannot show. Reload the page.';
export const NOT_SIGNED = 'The request was not signed, so the server did not take it. Approve it in your signer, then try again.';
export const UNREACHABLE = 'The server could not be reached.';
export const unexplained = (status: number): string => `The server could not do that (status ${status}).`;
export const bundleFault = (line: number, column: number): string => `Line ${line}, column ${column}.`;

export const GONE = 'That question is no longer available.';
export const ERASED = 'Your verdicts on all questions have been erased.';
export const VERDICT_STORED = 'Your verdict was stored. What was hidden is now shown below.';
export const REVISION_STORED = 'Your revision was stored beside your earlier verdicts.';
export const EVIDENCE_CHANGED =
  'The evidence for this question has changed since you opened it, so your verdict was not stored. This is the question as it is now. Read it again before you give a verdict.';
export const ALREADY_GIVEN =
  'You have already given your first verdict on this question, perhaps in another window or in a headset. It was kept, and the one you have just chosen was not stored.';
export const NOTHING_TO_REVISE =
  'You have no verdict on this question any more, so there was nothing to revise. Nothing was stored.';
export const NOT_SURE_STORED = 'It is not known whether your verdict was stored. Read the question again to find out.';

/** Put the values into the braces of a wording. A brace that nothing fills stays as it is. */
function fill(wording: string, values: Readonly<Record<string, string | undefined>>): string {
  return wording.replace(/\{(\w+)\}/g, (brace, name: string) => values[name] ?? brace);
}

/** The title of each page; a page without one goes by its name. */
export function titlesOf(pages: readonly CandidatePageTitle[]): (page: string) => string {
  const titles = new Map(pages.map((p) => [p.page, p.title]));
  return (page) => titles.get(page) || page;
}

export function askedText(
  wording: CandidateQuestionCode,
  question: CandidateQuestion,
  titleOf: (page: string) => string,
): string {
  const { pages, claim } = question;
  const about = claim?.form === 'relation' ? claim : undefined;
  const title = (page: string | undefined) => (page === undefined ? undefined : titleOf(page));
  const middle = pages.length > 2 ? title(pages[1]) : undefined;
  return fill(CANDIDATE_QUESTION_WORDING[wording], {
    first: title(pages[0]),
    step: middle,
    middle,
    other: title(pages[pages.length - 1]),
    relation: (question.relation ?? about?.relation)?.name,
    subject: title(about?.subject),
    object: title(about?.object),
  });
}

/** A note against a candidate, or what would disprove it, with its pages in it. */
export function noteText(wording: string, pages: readonly string[], titleOf: (page: string) => string): string {
  return fill(wording, { pages: pages.map(titleOf).join(', ') });
}

export const PASSAGE_NOT_SHOWN: Record<Exclude<CandidatePassageState['status'], 'shown'>, string> = {
  'page-changed': 'This page has changed since the run, so the passage is not shown.',
  'copy-with-run': 'The run read a copy of this web page. The server has no copy, so the passage is not shown.',
  'not-checked': 'This web address was not checked.',
};

export function simplestText(simplest: CandidateSimplestMethod): string {
  switch (simplest.status) {
    case 'found':
      return `${simplest.method.name} ${simplest.method.version}`;
    case 'none-finds-it':
      return 'No simpler method finds it.';
    case 'not-checked':
      return 'Not checked.';
  }
}
