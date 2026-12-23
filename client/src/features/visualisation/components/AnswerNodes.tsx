import React, { useSyncExternalStore } from 'react';
import { exploreStore } from '../../graph/explore/exploreStore';
import { CAMERA_FOCUS_EVENT, type CameraFocusDetail } from '../cameraFocus';
import type { InsightAnswer } from './insightAnalysis';

/** The Explore filter an answer sets. Explore's own "Clear filters" removes it too. */
export const ANSWER_FILTER = 'ask-answer';

const subscribeExplore = (onChange: () => void) => exploreStore.subscribe(onChange);

const focusNode = (nodeId: string) =>
  window.dispatchEvent(new CustomEvent<CameraFocusDetail>(CAMERA_FOCUS_EVENT, { detail: { nodeId } }));

const LINK = 'underline underline-offset-2 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring rounded-sm';

/** The concepts an answer names, each a link to its node, and a filter for all of them. */
export const AnswerNodes: React.FC<{ answer: InsightAnswer }> = ({ answer }) => {
  const ids = useSyncExternalStore(subscribeExplore, () => {
    const clause = exploreStore.getClause(ANSWER_FILTER);
    return clause?.kind === 'ids' ? clause.ids : null;
  });
  const filtering = ids !== null && ids.size === answer.ids.length && answer.ids.every((id) => ids.has(id));
  const more = answer.ids.length - answer.nodes.length;

  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-1 text-[12px] text-muted-foreground">
      {answer.nodes.map((n) => (
        <button key={n.id} type="button" className={LINK} onClick={() => focusNode(n.id)}>{n.label}</button>
      ))}
      {more > 0 && <span>and {more} more</span>}
      <button
        type="button"
        className={LINK}
        aria-pressed={filtering}
        onClick={() =>
          exploreStore.setClause(ANSWER_FILTER, filtering ? null : { kind: 'ids', ids: new Set(answer.ids), mode: 'include' })}
      >
        {filtering ? 'Show every concept again' : `Show only ${answer.ids.length === 1 ? 'this one' : `these ${answer.ids.length}`}`}
      </button>
    </div>
  );
};
