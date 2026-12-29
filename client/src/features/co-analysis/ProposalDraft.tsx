/** A draft for `vault propose`, to be copied. Nothing is sent anywhere (ADR-2281, point 11). */
import React, { useEffect, useRef, useState } from 'react';
import type { CandidateProposalDraft } from '../../types/generated/candidates';
import { Button, Section } from './controls';

const EMPTY_CHANGE = '(empty: you write it)';

const rowsOf = (draft: CandidateProposalDraft): [string, string][] => [
  ['Reference', draft.reference],
  ['Page', draft.page],
  ['Level', draft.level],
  ['Hypothesis', draft.hypothesis],
  ['Change', draft.change || EMPTY_CHANGE],
];

export const ProposalDraft: React.FC<{ draft: CandidateProposalDraft }> = ({ draft }) => {
  const [copied, setCopied] = useState<string>('');
  const warning = useRef<HTMLParagraphElement>(null);
  // It takes the place of the button that asked for it, so it takes the focus too.
  useEffect(() => warning.current?.focus(), []);
  const rows = rowsOf(draft);
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(rows.map(([name, value]) => `${name}: ${value}`).join('\n'));
      setCopied('Copied.');
    } catch {
      setCopied('It could not be copied. Select the text and copy it by hand.');
    }
  };
  return (
    <Section title="Draft proposal">
      <p ref={warning} tabIndex={-1} className="mb-1 text-xs focus:outline-none">
        <strong>Nothing has been written to the graph, and nothing has been proposed.</strong> This is only a
        start for <code>vault propose</code>: you write the change, and a signed decision on it is what
        changes the page.
      </p>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-xs">
        {rows.map(([name, value]) => (
          <React.Fragment key={name}>
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="select-text break-all">{value}</dd>
          </React.Fragment>
        ))}
      </dl>
      <div className="mt-2 flex items-center gap-2">
        <Button onClick={() => void copy()}>Copy the draft</Button>
        <span role="status" className="text-[11px]">{copied}</span>
      </div>
    </Section>
  );
};
