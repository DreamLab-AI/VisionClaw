/** One question, open: what is asked, the evidence, the verdict and what it opens. */
import React, { useEffect, useRef } from 'react';
import { ArrowLeft } from 'lucide-react';
import { CANDIDATE_KIND_WORDING } from '../../types/generated/candidates';
import { latestOwn, useCandidateStore, type OpenQuestion } from './candidateStore';
import { Button, SyntheticLabel, TroubleNote } from './controls';
import { markQuestion } from './markStore';
import { OpenInRoom } from './OpenInRoom';
import { ProposalDraft } from './ProposalDraft';
import { QuestionEvidence } from './QuestionEvidence';
import { RevealedPart } from './RevealedPart';
import { VerdictControls } from './VerdictControls';
import { ALL_QUESTIONS, askedText, BACK_TO_ABOUT, titlesOf } from './wording';

export const QuestionView: React.FC<{ open: OpenQuestion }> = ({ open }) => {
  const { record, judged, busy, notice, trouble, draft } = open;
  const { closeQuestion, readAgain, giveVerdict, draftProposal } = useCandidateStore.getState();
  const narrowed = useCandidateStore((s) => s.about);
  const heading = useRef<HTMLHeadingElement>(null);
  const view = record?.view;
  const basis = record?.basis;

  // Another record is another thing to read, from its top.
  useEffect(() => {
    if (view) heading.current?.focus();
  }, [view, basis]);
  // What happened to a verdict is said under the heading, and the verdicts are at the other end.
  useEffect(() => {
    if (notice) heading.current?.focus();
  }, [notice]);

  // The mark is there while the question is on the screen, and no longer.
  const question = record?.question;
  const paths = record?.paths;
  useEffect(() => {
    markQuestion(question ? { ...question, paths } : null);
    return () => markQuestion(null);
  }, [question, paths]);

  const titleOf = titlesOf(record?.pages ?? []);
  return (
    <div aria-busy={busy}>
      <div className="mb-2 flex items-center justify-between">
        <Button onClick={closeQuestion} className="flex items-center gap-1">
          <ArrowLeft size={12} aria-hidden="true" /> {narrowed ? BACK_TO_ABOUT : ALL_QUESTIONS}
        </Button>
        {record && <Button disabled={busy} onClick={() => void readAgain()}>Read again</Button>}
      </div>
      {trouble && !record && (
        <TroubleNote trouble={trouble} busy={busy} retry="Try again" onRetry={() => void readAgain()} />
      )}
      {!record && busy && <p role="status" className="text-xs text-muted-foreground">Reading the question…</p>}
      {record && (
        <article>
          <p className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
            {CANDIDATE_KIND_WORDING[record.question.kind]}
            {record.synthetic && <SyntheticLabel />}
          </p>
          <h3 ref={heading} tabIndex={-1} className="mt-1 text-sm font-semibold focus:outline-none">
            {askedText(record.wording, record.question, titleOf)}
          </h3>
          {notice && <p role="alert" className="my-2 rounded border border-border p-2 text-xs">{notice}</p>}
          <OpenInRoom id={record.id} />
          <QuestionEvidence record={record} titleOf={titleOf} />
          {record.view === 'revealed' && <RevealedPart record={record} />}
          {latestOwn(record) === 'worth-pursuing' && !draft && (
            <Button className="mt-3" disabled={busy} onClick={() => void draftProposal()}>Draft a proposal</Button>
          )}
          {draft && <ProposalDraft draft={draft} />}
          {trouble && (
            <TroubleNote trouble={trouble} busy={busy} retry="Read the question again" onRetry={() => void readAgain()} />
          )}
          <VerdictControls
            // A choice made on other evidence, or before the first verdict, is not carried over.
            key={`${record.basis}:${judged}`}
            revision={judged}
            busy={busy}
            onGive={(verdict, room) => void giveVerdict(verdict, room)}
          />
        </article>
      )}
    </div>
  );
};
