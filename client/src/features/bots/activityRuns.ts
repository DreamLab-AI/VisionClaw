/**
 * The activity record as a person reads it: an agent that does the same thing to
 * the same node several times in a row is one line with a count, not a page of
 * identical lines that pushes everyone else's work out of sight. What other agents do in between does not
 * end a run; a pause does. Every panel shows these runs, so two of them never count differently.
 */
import type { AgentActionFeedEntry } from './agentFeedEntry';
import { useAgentActivityStore } from './agentActivityStore';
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

/** The same action again after a longer pause than this is another piece of work. */
export const RUN_PAUSE_MS = 5 * 60_000;

/** `entries` newest first, as the activity store keeps them. */
export function activityRuns(entries: readonly AgentActionFeedEntry[]): ActivityRun[] {
  const runs: ActivityRun[] = [];
  const open = new Map<number, ActivityRun>();
  for (const entry of entries) {
    const last = open.get(entry.sourceAgentId);
    if (last && sameAction(last.entry, entry) && last.since - entry.ts <= RUN_PAUSE_MS) {
      last.key = entry.id;
      last.count++;
      last.since = entry.ts;
    } else {
      const run = { key: entry.id, entry, count: 1, since: entry.ts };
      runs.push(run);
      open.set(entry.sourceAgentId, run);
    }
  }
  return runs;
}

/** What agents did to one graph node. Ids on the wire may carry type bits; graph ids do not. */
export function runsOnNode(runs: readonly ActivityRun[], nodeId: string): ActivityRun[] {
  return runs.filter(({ entry: { targetNodeId: id } }) => id !== 0
    && (String(id) === nodeId || String(getActualNodeId(id)) === nodeId));
}

let joined: { entries: readonly AgentActionFeedEntry[]; runs: ActivityRun[] } | null = null;

/** The runs of the whole record, joined once for every panel that shows some of them. */
export function useActivityRuns(): ActivityRun[] {
  const entries = useAgentActivityStore((s) => s.entries);
  if (joined?.entries !== entries) joined = { entries, runs: activityRuns(entries) };
  return joined.runs;
}
