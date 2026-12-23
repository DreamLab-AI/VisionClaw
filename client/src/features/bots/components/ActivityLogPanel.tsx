import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useAgentActivityStore } from '../agentActivityStore';
import { agentActionVerb, type AgentActionFeedEntry } from '../agentFeedEntry';
import { nameplateText } from '../agentNames';
import { useAgentRows } from '../hooks/useAgentRows';
import { useNodeLabels } from '../hooks/useNodeLabels';
import { isVirtualAgentId } from '../virtualAgents';
import { AgentActionType } from '@/services/binaryProtocol/frameTypes';
import { focusNodeById } from '@/features/visualisation/cameraFocus';
import { getActualNodeId } from '@/types/binaryProtocol';
import { DemoBadge } from './DemoBadge';

interface ActivityLogPanelProps {
  className?: string;
  /** Show only this agent's actions. */
  filter?: { wireId: number; name: string };
  onShowAll?: () => void;
}

// An accent per kind of action; the verb says the same in words.
const ACTION_ACCENT: Record<AgentActionType, string> = {
  [AgentActionType.Query]: 'border-l-sky-400',
  [AgentActionType.Update]: 'border-l-amber-400',
  [AgentActionType.Create]: 'border-l-emerald-400',
  [AgentActionType.Delete]: 'border-l-red-400',
  [AgentActionType.Link]: 'border-l-violet-400',
  [AgentActionType.Transform]: 'border-l-teal-400',
};

interface ActivityLineProps {
  entry: AgentActionFeedEntry;
  name: string;
  /** The target's label; undefined when it is not loaded. */
  label: string | undefined;
}

/** Memoised: an arriving action adds one line, it does not redraw the two hundred below it. */
const ActivityLine = React.memo<ActivityLineProps>(({ entry, name, label }) => {
  const verb = agentActionVerb(entry.actionType);
  const target = entry.targetNodeId;
  const targetText = target ? label ?? `node #${getActualNodeId(target)} (not loaded)` : '';
  const demo = isVirtualAgentId(entry.sourceAgentId);
  const at = new Date(entry.ts);
  const time = at.toLocaleTimeString();
  const body = (
    <>
      <span className="flex items-center gap-1.5">
        <span className="truncate font-medium">{name}</span>
        {demo && <DemoBadge />}
        <time className="ml-auto flex-shrink-0 text-muted-foreground" dateTime={at.toISOString()}>{time}</time>
      </span>
      <span className="block break-words">
        {verb} <span className={label ? 'text-primary' : 'text-muted-foreground'}>{targetText}</span>
        {entry.intent && <span className="text-muted-foreground"> · {entry.intent}</span>}
        {entry.verification && <span className="ml-1 rounded bg-emerald-500/15 px-1 text-emerald-300">verified: {entry.verification}</span>}
      </span>
    </>
  );
  const box = `block w-full rounded border-l-2 bg-white/5 px-1.5 py-1 text-left text-[11px] ${ACTION_ACCENT[entry.actionType] ?? 'border-l-sky-400'}`;
  // The label replaces the button's content for a screen reader, so it carries everything the line shows.
  const spoken = [
    `${name} ${verb} ${label}`, demo && 'demo agent', entry.intent, entry.verification && `verified: ${entry.verification}`, time,
  ].filter(Boolean).join(', ');
  return (
    <li data-testid="activity-row">
      {label !== undefined ? (
        <button
          type="button"
          title={`Fly to ${label}`}
          aria-label={`${spoken}: fly camera to node`}
          onClick={() => focusNodeById(target)}
          className={`${box} hover:bg-white/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring`}
        >
          {body}
        </button>
      ) : (
        <div className={box}>{body}</div>
      )}
    </li>
  );
});
ActivityLine.displayName = 'ActivityLine';

export const ActivityLogPanel: React.FC<ActivityLogPanelProps> = ({ className, filter, onShowAll }) => {
  const all = useAgentActivityStore(s => s.entries);
  const names = useAgentActivityStore(s => s.names);
  const clear = useAgentActivityStore(s => s.clear);
  const rows = useAgentRows();
  const nodeLabel = useNodeLabels();
  const [autoScroll, setAutoScroll] = useState(true);
  const listRef = useRef<HTMLUListElement>(null);

  const entries = filter ? all.filter(e => e.sourceAgentId === filter.wireId) : all;
  const listed = useMemo(() => new Map(rows.map(r => [r.wireId, r.name])), [rows]);
  const agentName = (id: number) => listed.get(id) ?? names.get(id) ?? nameplateText(id, undefined, undefined);

  // Newest is at the top.
  useEffect(() => {
    if (autoScroll && listRef.current) listRef.current.scrollTop = 0;
  }, [all, autoScroll]);

  return (
    <section className={className} aria-label="Agent activity" data-testid="agent-activity">
      <div className="mb-1 flex items-center justify-between gap-2">
        <h3 className="text-sm font-semibold">Activity</h3>
        <div className="flex items-center gap-2 text-[10px] text-muted-foreground">
          <label className="flex items-center gap-1">
            <input type="checkbox" checked={autoScroll} onChange={(e) => setAutoScroll(e.target.checked)} />
            Follow newest
          </label>
          <button
            type="button"
            aria-label="Clear activity"
            onClick={clear}
            disabled={all.length === 0}
            className="rounded px-1.5 py-0.5 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
          >
            Clear
          </button>
        </div>
      </div>

      {filter && (
        <div className="mb-1 flex items-center justify-between gap-2 text-[11px]">
          <span className="truncate">Only {filter.name}</span>
          <button
            type="button"
            onClick={onShowAll}
            className="flex-shrink-0 rounded text-primary hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            Show all agents
          </button>
        </div>
      )}

      {entries.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          {filter ? `No activity received from ${filter.name}.` : 'No agent activity received yet.'}
        </p>
      ) : (
        // Focusable so that the list scrolls by keyboard when no line is a button.
        <ul ref={listRef} tabIndex={0} aria-label="Agent actions, newest first" className="max-h-48 space-y-1 overflow-y-auto focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring">
          {entries.map(e => (
            <ActivityLine
              key={e.id}
              entry={e}
              name={agentName(e.sourceAgentId)}
              label={e.targetNodeId ? nodeLabel(e.targetNodeId) : undefined}
            />
          ))}
        </ul>
      )}
    </section>
  );
};
