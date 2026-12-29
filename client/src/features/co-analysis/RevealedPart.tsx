/** What a person sees only after their own verdict: how the question was found, and what others said. */
import React from 'react';
import {
  CANDIDATE_NOVELTY_WORDING,
  CANDIDATE_VERDICT_WORDING,
  type CandidateFindingView,
  type CandidateRevealed,
  type CandidateVerdictView,
} from '../../types/generated/candidates';
import { shortNpub } from '../people-and-roles/roleModel';
import { Section } from './controls';
import { simplestText } from './wording';

const NONE_GIVEN = 'None given.';
const MS_PER_SECOND = 1000;
const when = new Intl.DateTimeFormat('en-GB', { dateStyle: 'medium', timeStyle: 'short' });

const Row: React.FC<{ name: string; children: React.ReactNode }> = ({ name, children }) => (
  <>
    <dt className="text-muted-foreground">{name}</dt>
    <dd className="min-w-0 break-words">{children}</dd>
  </>
);

const Finding: React.FC<{ view: CandidateFindingView }> = ({ view: { method, generation, finding } }) => {
  const { score, simplest, comparison, novelty } = finding;
  return (
    <li className="mb-2 rounded border border-border p-2">
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-xs">
        <Row name="Method">{method.name} {method.version}</Row>
        <Row name="Score">{score}</Row>
        <Row name="Simplest method that also finds it">{simplestText(simplest)}</Row>
        <Row name="Comparison">
          {comparison
            ? `Gain of ${comparison.gain} (interval ${comparison.low} to ${comparison.high}) in valid questions over ${comparison.against.name} ${comparison.against.version}, with ${comparison.reviewed} reviewed from each.`
            : NONE_GIVEN}
        </Row>
        <Row name="Novelty">{novelty ? CANDIDATE_NOVELTY_WORDING[novelty] : NONE_GIVEN}</Row>
        <Row name="Corpus generation">{generation}</Row>
      </dl>
    </li>
  );
};

const Given: React.FC<{ view: CandidateVerdictView }> = ({ view }) => (
  <li className="mb-1 text-xs">
    <strong title={view.author}>{view.own ? 'You' : shortNpub(view.author)}</strong>
    {': '}{CANDIDATE_VERDICT_WORDING[view.verdict]}
    <span className="block text-[11px] text-muted-foreground">
      {[
        view.revision ? 'Revision' : 'First verdict',
        when.format(view.givenAt * MS_PER_SECOND),
        view.inRoom && 'given in a shared room',
        view.stale && 'a page or passage has changed since',
      ].filter(Boolean).join(', ')}
    </span>
  </li>
);

export const RevealedPart: React.FC<{ record: CandidateRevealed }> = ({ record }) => (
  <>
    <Section title="How it was found">
      {record.findings.length === 0
        ? <p className="text-xs">{NONE_GIVEN}</p>
        : <ul>{record.findings.map((f, i) => <Finding key={i} view={f} />)}</ul>}
    </Section>
    <Section title="Verdicts">
      <ul>{record.verdicts.map((v) => <Given key={`${v.author}:${v.givenAt}:${v.verdict}:${v.revision}`} view={v} />)}</ul>
      {record.verdictRemoved && (
        <p className="text-[11px] text-muted-foreground">A verdict was removed at its author’s request.</p>
      )}
    </Section>
  </>
);
