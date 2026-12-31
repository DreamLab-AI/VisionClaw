/**
 * "Questions": what the graph may be missing, one question at a time (ADR-2282).
 *
 * The chip and its panel are there only if the server has the feature for the person signed in. For
 * everybody else this draws nothing and says nothing.
 */
import React, { useEffect, useId, useRef } from 'react';
import { CircleQuestionMark } from 'lucide-react';
import { CornerPanel, useCornerPanel } from '../control-center/primitives/CornerPanel';
import { useSelectedPage } from './aboutPage';
import { useCandidateStore } from './candidateStore';
import { setDimming, useDimming } from './dimming';
import { QuestionList } from './QuestionList';
import { QuestionView } from './QuestionView';
import { useQuestionsInRoom, useRoomQuestions } from './roomQuestions';
import { useCandidateSession } from './useCandidates';
import { DIM, EXPERIMENT, FEATURE, IN_ROOM } from './wording';

/** Wide enough for the passages for and against to stand side by side, where the window allows. */
const PANEL_WIDTH = { '--cc-corner-panel-width': 'min(34rem, calc(100vw - 2 * var(--cc-edge)))' } as React.CSSProperties;

const DimSwitch: React.FC = () => (
  <label className="mb-2 flex items-center gap-1.5 text-[11px]">
    <input type="checkbox" checked={useDimming()} onChange={(e) => setDimming(e.target.checked)} />
    {DIM}
  </label>
);

export const CandidatePanel: React.FC = () => {
  useCandidateSession();
  useRoomQuestions();
  useSelectedPage();
  const inRoom = useQuestionsInRoom().length > 0;
  const present = useCandidateStore((s) => s.feature === 'present');
  const question = useCandidateStore((s) => s.open);
  const { cornerId, open, setOpen, toggle } = useCornerPanel('left', 'co-analysis');
  const panelId = useId();
  const lastOpen = useRef<string | null>(null);
  if (question) lastOpen.current = question.id;

  // Without the feature there is no panel, so its place is free.
  useEffect(() => {
    if (present) return;
    lastOpen.current = null;
    setOpen(false);
  }, [present, setOpen]);

  if (!present) return null;
  return (
    <div className="relative" data-corner-item={cornerId}>
      <button
        type="button"
        data-testid="questions-chip"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={toggle}
        className="cc-glass flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <CircleQuestionMark size={13} aria-hidden="true" />
        {FEATURE}
        {inRoom && (
          <span data-testid="questions-in-room" className="rounded-full border border-current px-1.5 text-[10px]">{IN_ROOM}</span>
        )}
      </button>
      {open && (
        <CornerPanel side="left" id={panelId} aria-label={FEATURE} data-testid="questions-panel" style={PANEL_WIDTH}>
          <h2 className="cc-title">{FEATURE}</h2>
          <p className="mb-2 text-[11px] text-muted-foreground">{EXPERIMENT}</p>
          {question && <DimSwitch />}
          {question ? <QuestionView open={question} /> : <QuestionList lastOpen={lastOpen.current} />}
        </CornerPanel>
      )}
    </div>
  );
};

CandidatePanel.displayName = 'CandidatePanel';
