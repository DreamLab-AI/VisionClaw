/**
 * The questions, in the order the server gives them: all, or those about the page selected in the
 * graph (`aboutPage.ts`). No total, no score and no sign of which have been judged: the server says
 * none of that, and any of it would tell something.
 */
import React, { useEffect, useRef, useState } from 'react';
import { CANDIDATE_KIND_WORDING } from '../../types/generated/candidates';
import { useShownList } from './aboutPage';
import { useCandidateStore } from './candidateStore';
import { Button, SyntheticLabel, TroubleNote } from './controls';
import { LoadRun } from './LoadRun';
import { RoomQuestions } from './OpenInRoom';
import type { ListEntry } from './readReply';
import { ALL_QUESTIONS, askedText, MORE_QUESTIONS, NONE_ABOUT, NONE_ABOUT_SO_FAR, NOT_KNOWN_HERE, titlesOf } from './wording';

const Entry: React.FC<{ entry: ListEntry; buttonRef: (el: HTMLButtonElement | null) => void }> = ({ entry, buttonRef }) => {
  const { item } = entry;
  if (!item) return <li className="py-1 text-xs italic text-muted-foreground">{NOT_KNOWN_HERE}</li>;
  return (
    <li className="py-1">
      <Button
        ref={buttonRef}
        className="w-full text-left"
        onClick={() => void useCandidateStore.getState().openQuestion(item.id)}
      >
        <span className="block font-medium">{askedText(item.wording, item.question, titlesOf(item.pages))}</span>
        <span className="mt-0.5 flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
          {CANDIDATE_KIND_WORDING[item.question.kind]}
          {item.synthetic && <SyntheticLabel />}
        </span>
      </Button>
    </li>
  );
};

/** All questions, or those about the selected page: a choice of this person, in this panel only. */
const Which: React.FC<{ offer: string; narrowed: boolean; aboutRef: React.Ref<HTMLButtonElement> }> = ({ offer, narrowed, aboutRef }) => {
  const { showAbout } = useCandidateStore.getState();
  const look = (chosen: boolean): string | undefined => (chosen ? 'border-2 font-semibold' : undefined);
  return (
    <div role="group" aria-label="Which questions" className="mb-2 flex flex-wrap gap-2">
      <Button aria-pressed={!narrowed} className={look(!narrowed)} onClick={() => showAbout(false)}>{ALL_QUESTIONS}</Button>
      <Button ref={aboutRef} aria-pressed={narrowed} className={look(narrowed)} onClick={() => showAbout(true)}>{offer}</Button>
    </div>
  );
};

/** Erasing takes away verdicts on every question at once, so it is asked about first. */
const EraseMine: React.FC<{ busy: boolean }> = ({ busy }) => {
  const [asking, setAsking] = useState(false);
  const group = useRef<HTMLDivElement>(null);
  const start = useRef<HTMLButtonElement>(null);
  const wasAsking = useRef(false);
  useEffect(() => {
    if (asking) group.current?.focus();
    else if (wasAsking.current) start.current?.focus();
    wasAsking.current = asking;
  }, [asking]);
  if (!asking) return <Button ref={start} disabled={busy} onClick={() => setAsking(true)}>Erase my verdicts…</Button>;
  return (
    <div
      ref={group}
      role="group"
      tabIndex={-1}
      aria-label="Confirm erasing your verdicts"
      className="rounded border border-border p-2 text-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <p>
        Erase all your verdicts, on every question? This cannot be undone. Others who have judged a
        question are told that a verdict was removed, but not whose.
      </p>
      <div className="mt-2 flex gap-2">
        <Button
          disabled={busy}
          onClick={() => {
            setAsking(false);
            void useCandidateStore.getState().eraseMine();
          }}
        >
          Erase them
        </Button>
        <Button onClick={() => setAsking(false)}>Keep them</Button>
      </div>
    </div>
  );
};

interface Props {
  /** The question that was open last: its entry gets the focus back. */
  lastOpen: string | null;
}

export const QuestionList: React.FC<Props> = ({ lastOpen }) => {
  const known = useCandidateStore((s) => s.items);
  const { items, narrowed, offer } = useShownList();
  const more = useCandidateStore((s) => s.more);
  const busy = useCandidateStore((s) => s.busy);
  const notice = useCandidateStore((s) => s.notice);
  const trouble = useCandidateStore((s) => s.trouble);
  const { readList, readMore } = useCandidateStore.getState();
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const about = useRef<HTMLButtonElement>(null);
  const moreButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    // Another page may have been selected since, and the question not be about it.
    if (lastOpen) (buttons.current.get(lastOpen) ?? about.current)?.focus();
    // Only on coming back to the list.
  }, []);

  /**
   * The first of the new ones gets the focus: the button that asked for them may be gone. If none of
   * them is about the page, that button keeps it, or else the choice of questions gets it.
   */
  const showMore = async (): Promise<void> => {
    const had = known.length;
    await readMore();
    const added = useCandidateStore.getState().items.slice(had);
    if (added.length === 0) return;
    requestAnimationFrame(() => {
      const next = added.map((entry) => buttons.current.get(entry.id)).find((button) => button !== undefined);
      (next ?? moreButton.current ?? about.current)?.focus();
    });
  };

  return (
    <div aria-busy={busy}>
      <p role="status" className="text-xs">{notice ?? (busy ? 'Reading…' : '')}</p>
      {trouble && <TroubleNote trouble={trouble} busy={busy} retry="Try again" onRetry={() => void readList()} />}
      <RoomQuestions />
      {offer !== null && <Which offer={offer} narrowed={narrowed} aboutRef={about} />}
      {narrowed && items.length === 0 && <p role="status" className="text-xs">{more ? NONE_ABOUT_SO_FAR : NONE_ABOUT}</p>}
      {known.length === 0 && !busy && !trouble && <p className="text-xs">There are no questions to show.</p>}
      {items.length > 0 && (
        <ul aria-label="Questions">
          {items.map((entry) => (
            <Entry
              key={entry.id}
              entry={entry}
              buttonRef={(el) => {
                if (el) buttons.current.set(entry.id, el);
                else buttons.current.delete(entry.id);
              }}
            />
          ))}
        </ul>
      )}
      {more && <Button ref={moreButton} className="mt-1 w-full" disabled={busy} onClick={() => void showMore()}>{MORE_QUESTIONS}</Button>}
      <div className="mt-3 flex flex-col items-start gap-2 border-t border-border pt-3">
        {!trouble && <Button disabled={busy} onClick={() => void readList()}>Read the list again</Button>}
        <EraseMine busy={busy} />
        <LoadRun busy={busy} />
      </div>
    </div>
  );
};
