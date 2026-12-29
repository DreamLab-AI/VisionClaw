/** The small parts that every view of the Questions panel uses. */
import React, { useEffect, useRef } from 'react';
import { cn } from '../../utils/classNameUtils';
import type { Trouble } from './candidateStore';
import { CANDIDATE_SYNTHETIC_LABEL } from '../../types/generated/candidates';
import { NOT_AVAILABLE_YET } from './wording';

const BUTTON =
  'rounded border border-border px-2 py-1 text-xs hover:bg-white/10 disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

export const Button: React.FC<React.ComponentProps<'button'>> = ({ className, ...rest }) => (
  <button type="button" className={cn(BUTTON, className)} {...rest} />
);

export const Section: React.FC<{ title: string; children: React.ReactNode }> = ({ title, children }) => (
  <section aria-label={title} className="mt-3">
    <h4 className="mb-1 text-xs font-semibold">{title}</h4>
    {children}
  </section>
);

export const SyntheticLabel: React.FC = () => (
  <span className="inline-block rounded border border-border px-1.5 py-0.5 text-[11px] font-medium">{CANDIDATE_SYNTHETIC_LABEL}</span>
);

/** What went wrong, and a way to ask again by hand. Nothing asks again by itself. */
export const TroubleNote: React.FC<{ trouble: Trouble; busy: boolean; retry: string; onRetry: () => void }> = ({
  trouble, busy, retry, onRetry,
}) => {
  const note = useRef<HTMLDivElement>(null);
  // The panel scrolls, and this can be out of sight.
  useEffect(() => note.current?.scrollIntoView?.({ block: 'nearest' }), [trouble]);
  return (
    <div ref={note} role="alert" className="my-2 rounded border border-border p-2 text-xs">
      <p>
        {trouble.kind === 'unavailable' && <strong>{NOT_AVAILABLE_YET} </strong>}
        {trouble.text}
      </p>
      <Button className="mt-2" disabled={busy} onClick={onRetry}>{retry}</Button>
    </div>
  );
};
