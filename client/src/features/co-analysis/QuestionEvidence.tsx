/**
 * What everybody sees of a question, before and after their verdict: its pages, the recorded links
 * that led to it, the passages for and against side by side, and what is missing.
 */
import React from 'react';
import {
  CANDIDATE_COUNTER_WORDING,
  CANDIDATE_DISPROOF_WORDING,
  CANDIDATE_MISSING_WORDING,
  CANDIDATE_PASSAGE_WORDING,
  type CandidateBlind,
  type CandidatePassageView,
} from '../../types/generated/candidates';
import { markedPages } from './candidateMarkLayout';
import { Section } from './controls';
import { useMarkStore } from './markStore';
import { noteText } from './wording';

type TitleOf = (page: string) => string;

const Passage: React.FC<{ passage: CandidatePassageView; titleOf: TitleOf }> = ({ passage, titleOf }) => {
  const { reference, state } = passage;
  return (
    <li className="mb-2 rounded border border-border p-2">
      <p className="text-[11px] font-medium">
        {reference.page !== undefined ? titleOf(reference.page) : (
          <a href={reference.url} target="_blank" rel="noopener noreferrer" className="break-all underline">{reference.url}</a>
        )}
      </p>
      {state.status === 'shown'
        ? <blockquote className="mt-1 whitespace-pre-wrap break-words text-xs">{state.text}</blockquote>
        : <p className="mt-1 text-xs italic">{CANDIDATE_PASSAGE_WORDING[state.status]}</p>}
    </li>
  );
};

const Passages: React.FC<{ title: string; passages: readonly CandidatePassageView[]; titleOf: TitleOf }> = ({ title, passages, titleOf }) => (
  <Section title={title}>
    {passages.length === 0
      ? <p className="text-xs text-muted-foreground">None given.</p>
      : <ul>{passages.map((p, i) => <Passage key={i} passage={p} titleOf={titleOf} />)}</ul>}
  </Section>
);

/** The pages of the question, each with whether the graph shows it. */
const Pages: React.FC<{ record: CandidateBlind; titleOf: TitleOf }> = ({ record, titleOf }) => {
  const notInView = useMarkStore((s) => s.notInView);
  const failed = useMarkStore((s) => s.failed);
  return (
    <Section title="Pages">
      <ul className="text-xs">
        {markedPages(record.question).map((page) => (
          <li key={page}>
            {titleOf(page)}
            {notInView?.has(page) && <span className="text-muted-foreground"> (not in view)</span>}
          </li>
        ))}
      </ul>
      {failed && <p className="mt-1 text-[11px] text-muted-foreground">The mark in the graph cannot be drawn on this graphics card.</p>}
    </Section>
  );
};

const Lines: React.FC<{ title: string; lines: readonly string[] }> = ({ title, lines }) =>
  lines.length === 0 ? null : (
    <Section title={title}>
      <ul className="list-disc pl-4 text-xs">{lines.map((line, i) => <li key={i}>{line}</li>)}</ul>
    </Section>
  );

export const QuestionEvidence: React.FC<{ record: CandidateBlind; titleOf: TitleOf }> = ({ record, titleOf }) => (
  <>
    <Pages record={record} titleOf={titleOf} />
    <div className="grid gap-x-3 sm:grid-cols-2">
      <Passages title="Passages for" passages={record.passagesFor} titleOf={titleOf} />
      <Passages title="Passages against" passages={record.passagesAgainst} titleOf={titleOf} />
    </div>
    <Lines
      title="Other evidence against"
      lines={record.counter.map((n) => noteText(CANDIDATE_COUNTER_WORDING[n.code], n.pages, titleOf))}
    />
    <Lines
      title="Recorded links that led to the question"
      lines={record.paths.map((path) =>
        path.map((l) => `${titleOf(l.from)} “${l.relation}” ${titleOf(l.to)}`).join('; '))}
    />
    <Lines
      title="What would disprove it"
      lines={record.disproof.map((n) => noteText(CANDIDATE_DISPROOF_WORDING[n.code], n.pages, titleOf))}
    />
    <Lines title="What is missing" lines={record.missing.map((code) => CANDIDATE_MISSING_WORDING[code])} />
  </>
);
