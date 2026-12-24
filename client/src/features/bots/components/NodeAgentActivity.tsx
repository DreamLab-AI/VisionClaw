/** What agents did to the node being inspected, newest first. Draws nothing when none did. */
import React, { useMemo } from 'react';
import { AGENT_ACTIVITY_LIMIT, useAgentActivityStore } from '../agentActivityStore';
import { runsOnNode, useActivityRuns } from '../activityRuns';
import { clockTime } from '../../../utils/clockTime';
import { agentActionVerb } from '../agentFeedEntry';
import { useAgentName } from '../hooks/useAgentName';
import { isVirtualAgentId } from '../virtualAgents';
import { DemoBadge } from './DemoBadge';

/** Lines shown: the whole record is in the Agents panel. */
export const NODE_ACTIVITY_LIMIT = 5;

export const NodeAgentActivity: React.FC<{ nodeId: string; headingStyle?: React.CSSProperties }> = ({ nodeId, headingStyle }) => {
  const all = useActivityRuns();
  const runs = useMemo(() => runsOnNode(all, nodeId), [all, nodeId]);
  const full = useAgentActivityStore((s) => s.entries.length >= AGENT_ACTIVITY_LIMIT);
  const agentName = useAgentName();
  if (runs.length === 0) return null;
  const more = runs.length - NODE_ACTIVITY_LIMIT;
  return (
    <section aria-label="Agent activity on this node" className="mb-3.5 text-xs">
      <h3 style={headingStyle}>Agents on this node</h3>
      <ul className="space-y-1">
        {runs.slice(0, NODE_ACTIVITY_LIMIT).map(({ key, entry, count }) => {
          const at = new Date(entry.ts);
          return (
            <li key={key} data-testid="node-activity-row">
              <span className="font-medium">{agentName(entry.sourceAgentId)}</span>
              {isVirtualAgentId(entry.sourceAgentId) && <> <DemoBadge /></>}
              {' '}{agentActionVerb(entry.actionType)} it{count > 1 && ` ${count} times`}{count > 1 ? ', last at' : ' at'}{' '}
              <time dateTime={at.toISOString()}>{clockTime(entry.ts)}</time>
              {entry.intent && <span className="text-muted-foreground"> · {entry.intent}</span>}
            </li>
          );
        })}
      </ul>
      {more > 0 && <p className="mt-1 text-muted-foreground">{more} older in the Agents panel.</p>}
      {full && <p className="mt-1 text-muted-foreground">Among the last {AGENT_ACTIVITY_LIMIT} actions of all agents; older ones are not kept.</p>}
    </section>
  );
};
