/**
 * The activity record as a person reads it: an agent that does the same thing to
 * the same node several times in a row is one line with a count, not a page of
 * identical lines that pushes everyone else's work out of sight.
 */
import type { AgentActionFeedEntry } from './agentFeedEntry';
import { getActualNodeId } from '../../types/binaryProtocol';

export interface ActivityRun {
  /** The oldest entry's id: stable while the run grows. */
  key: string;
  /** The newest entry of the run. */
  entry: AgentActionFeedEntry;
  count: number;
  /** When the run began. */
  since: number;
}

const sameAction = (a: AgentActionFeedEntry, b: AgentActionFeedEntry): boolean =>
  a.sourceAgentId === b.sourceAgentId && a.actionType === b.actionType && a.targetNodeId === b.targetNodeId
  && a.intent === b.intent && a.verification === b.verification;

/** `entries` newest first, as the activity store keeps them. */
export function activityRuns(entries: readonly AgentActionFeedEntry[]): ActivityRun[] {
  const runs: ActivityRun[] = [];
  for (const entry of entries) {
    const last = runs[runs.length - 1];
    if (last && sameAction(last.entry, entry)) {
      last.key = entry.id;
      last.count++;
      last.since = entry.ts;
    } else {
      runs.push({ key: entry.id, entry, count: 1, since: entry.ts });
    }
  }
  return runs;
}

/** What agents did to one graph node. Ids on the wire may carry type bits; graph ids do not. */
export function activityOnNode(entries: readonly AgentActionFeedEntry[], nodeId: string): AgentActionFeedEntry[] {
  return entries.filter((e) => e.targetNodeId !== 0
    && (String(e.targetNodeId) === nodeId || String(getActualNodeId(e.targetNodeId)) === nodeId));
}
