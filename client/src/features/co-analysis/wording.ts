/**
 * The sentences of the Questions panel.
 *
 * Whatever the server has a code for is worded by the generated `CANDIDATE_*_WORDING` tables, so that
 * the desk and the headset say the same (ADR-2282, point 1); so is the label of synthetic data. This
 * file fills their braces, and has the panel's own sentences. None of them says that the feature
 * improves discovery (point 8).
 */
import {
  CANDIDATE_QUESTION_WORDING,
  CANDIDATE_SIMPLEST_WORDING,
  type CandidatePageTitle,
  type CandidateQuestion,
  type CandidateQuestionCode,
  type CandidateSimplestMethod,
} from '../../types/generated/candidates';

export const FEATURE = 'Questions';
/** ADR-2279, point 6. */
export const EXPERIMENT = 'Experiment. No method has passed its test yet.';
/** On the chip, while somebody shows the room a question. */
export const IN_ROOM = 'open in the room';
/** The switch for the dark layer under the mark. */
export const DIM = 'Dim the rest of the graph';
export const NOT_AVAILABLE_YET = 'Not available yet.';

export const NOT_KNOWN_HERE = 'The server sent something that this version of the page cannot show. Reload the page.';
export const NOT_SIGNED = 'The request was not signed, so the server did not take it. Approve it in your signer, then try again.';
export const TOO_OFTEN = 'That was too many requests in a short time. Wait a minute, then try again.';
export const UNREACHABLE = 'The server could not be reached.';
export const unexplained = (status: number): string => `The server could not do that (status ${status}).`;
export const bundleFault = (line: number, column: number): string => `Line ${line}, column ${column}.`;

/** The list has all questions, or those about the page selected in the graph (ADR-2282, point 9). The headset has the same words. */
export const ALL_QUESTIONS = 'All questions';
export const MORE_QUESTIONS = 'More questions';
export const NONE_ABOUT = 'No questions about this page.';
export const NONE_ABOUT_SO_FAR = 'None of the questions read so far is about this page.';
/** `more`: the server has questions that were not read yet, so there may be others. */
export const aboutText = (n: number, more: boolean): string => `About this page (${n}${more ? ' so far' : ''})`;
/** From a question back to a list of those about the page only. */
export const BACK_TO_ABOUT = 'Questions about this page';

export const GONE = 'That question is no longer available.';
export const ERASED = 'Your verdicts on all questions have been erased.';
export const VERDICT_STORED = 'Your verdict was stored. What was hidden is now shown below.';
export const REVISION_STORED = 'Your revision was stored beside your earlier verdicts.';
export const NOT_SURE_STORED = 'It is not known whether your verdict was stored. Read the question again to find out.';

/** Put the values into the braces of a wording. A brace that nothing fills stays as it is. */
function fill(wording: string, values: Readonly<Record<string, string | undefined>>): string {
  return wording.replace(/\{(\w+)\}/g, (brace, name: string) => values[name] ?? brace);
}

/** A sentence of the room wording with the name of a person in it. */
export const withWho = (wording: string, who: string): string => fill(wording, { who });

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

export function simplestText(simplest: CandidateSimplestMethod): string {
  return simplest.status === 'found'
    ? `${simplest.method.name} ${simplest.method.version}`
    : CANDIDATE_SIMPLEST_WORDING[simplest.status];
}
