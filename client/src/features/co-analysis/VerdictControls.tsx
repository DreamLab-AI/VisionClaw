/**
 * The four verdicts. The first one cannot be taken back and opens what was hidden, so it is asked
 * about once more before it is sent; a revision is not (ADR-2282, point 6).
 */
import React, { useEffect, useId, useRef, useState } from 'react';
import { CANDIDATE_VERDICT_WORDING, type CandidateVerdict } from '../../types/generated/candidates';
import { useRoomStore } from '../room-presence/roomStore';
import { Button } from './controls';

const VERDICTS = Object.keys(CANDIDATE_VERDICT_WORDING) as CandidateVerdict[];

interface Props {
  /** Whether this will stand beside an earlier verdict. */
  revision: boolean;
  busy: boolean;
  onGive: (verdict: CandidateVerdict, room?: string) => void;
}

export const VerdictControls: React.FC<Props> = ({ revision, busy, onGive }) => {
  const [chosen, setChosen] = useState<CandidateVerdict | null>(null);
  const room = useRoomStore((s) => (s.status === 'in' ? s.room : undefined));
  const headingId = useId();
  const confirm = useRef<HTMLDivElement>(null);
  const buttons = useRef(new Map<CandidateVerdict, HTMLButtonElement>());

  // The question comes to the reader. Its button does not get the focus, so that a key held down
  // for too long does not answer it.
  useEffect(() => {
    if (chosen) confirm.current?.focus();
  }, [chosen]);

  const notYet = (): void => {
    if (chosen) buttons.current.get(chosen)?.focus();
    setChosen(null);
  };

  return (
    <section aria-labelledby={headingId} className="mt-3 border-t border-border pt-3">
      <h4 id={headingId} className="text-xs font-semibold">{revision ? 'Revise your verdict' : 'Your verdict'}</h4>
      <p className="mb-2 text-[11px] text-muted-foreground">
        {revision
          ? 'A revision is added beside your earlier verdicts, which stay as they are.'
          : 'How the question was found, and what others said, is shown after your own verdict.'}
        {' '}A verdict changes nothing in the graph.
        {room !== undefined && ' You are in a shared room, so it is recorded as given in a room.'}
      </p>
      <div className="flex flex-wrap gap-2">
        {VERDICTS.map((verdict) => (
          <Button
            key={verdict}
            ref={(el: HTMLButtonElement | null) => {
              if (el) buttons.current.set(verdict, el);
              else buttons.current.delete(verdict);
            }}
            disabled={busy}
            aria-pressed={revision ? undefined : chosen === verdict}
            className={chosen === verdict ? 'border-2 font-semibold' : undefined}
            onClick={() => (revision ? onGive(verdict, room) : setChosen(verdict))}
          >
            {CANDIDATE_VERDICT_WORDING[verdict]}
          </Button>
        ))}
      </div>
      {chosen && (
        <div
          ref={confirm}
          role="group"
          tabIndex={-1}
          aria-label="Confirm your first verdict"
          className="mt-2 rounded border border-border p-2 text-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <p>
            Give “{CANDIDATE_VERDICT_WORDING[chosen]}” as your first verdict? It cannot be changed, only
            followed by a revision, and it opens what is hidden now.
          </p>
          <div className="mt-2 flex gap-2">
            <Button disabled={busy} onClick={() => onGive(chosen, room)}>Give this verdict</Button>
            <Button disabled={busy} onClick={notYet}>Not yet</Button>
          </div>
        </div>
      )}
    </section>
  );
};
