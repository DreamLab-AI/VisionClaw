/**
 * The Agent Ops list: every agent with a live signal (the registry the markers are drawn from) together with
 * every roster record (`/bots/data`), joined by wire id. Pure; the live stores are read in `useAgentRows`.
 */
import { nameplateText } from './agentNames';
import type { AgentActionFeedEntry } from './agentFeedEntry';
import { agentState, agentStateText, BLOCKED, isFinishedState, NO_WORD } from './agentState';
import { agentWireId, isVirtualAgentId, livePresence } from './virtualAgents';
import type { MarkerRegistry } from './agentMarkerPass';
import type { AgentInfo } from '../../store/agentTargetStore';
import type { BotsAgent } from './types/BotsTypes';

export interface AgentRow {
  /** Stable for the life of the agent. */
  key: string;
  /** Flagged wire id; absent for a roster record that carries none. */
  wireId?: number;
  rosterId?: string;
  record?: BotsAgent;
  name: string;
  state: string;
  /** The state as it is shown: with how long, when there is no word from the agent. */
  stateText: string;
  /** Heard from within the presence window, so it has a marker on the graph. */
  live: boolean;
  /** One of the server's reserved demo ids (0xD001-0xD0FF). */
  demo: boolean;
  intent?: string;
  targetNodeId?: number;
}

export { isActiveState } from './agentState';

export function buildAgentRows(
  roster: readonly BotsAgent[],
  registry: Omit<MarkerRegistry, 'agents'> & { agents: ReadonlyMap<number, AgentInfo> },
  activity: readonly AgentActionFeedEntry[],
  now: number,
): AgentRow[] {
  // Newest first, so the first line seen for an agent is its latest.
  const latest = new Map<number, AgentActionFeedEntry>();
  for (const e of activity) if (!latest.has(e.sourceAgentId)) latest.set(e.sourceAgentId, e);

  const records = new Map<number, BotsAgent>();
  const unjoined: BotsAgent[] = [];
  for (const a of roster) {
    if (a.wireId === undefined) unjoined.push(a);
    else records.set(agentWireId(a.wireId), a);
  }

  const row = (wireId: number | undefined, record: BotsAgent | undefined): AgentRow => {
    const live = wireId !== undefined && livePresence(wireId, registry.seenAt, now);
    const info = live ? registry.agents.get(wireId) : undefined;
    const state = agentState(info, record);
    // The polled record can be older than the graph, so the stream's word is the only one for a live agent.
    const targetNodeId = (live ? registry.targets.get(wireId) : record?.targetNodeId) || undefined;

    // An intent belongs to the action that declared it: not to a finished or silent agent, nor once it has moved on.
    const last = live ? latest.get(wireId) : undefined;
    const moved = !!last?.targetNodeId && targetNodeId !== undefined && last.targetNodeId !== targetNodeId;
    const intent = isFinishedState(state) || state === NO_WORD ? undefined
      : (moved ? undefined : last?.intent) ?? record?.declaredIntent ?? record?.currentTask;

    return {
      key: wireId !== undefined ? `wire:${wireId}` : `roster:${record!.id}`,
      wireId,
      rosterId: record?.id,
      record,
      name: wireId !== undefined ? nameplateText(wireId, info?.name, record) : record!.name || record!.id,
      state,
      stateText: agentStateText(info, record),
      live,
      demo: wireId !== undefined && isVirtualAgentId(wireId),
      intent,
      targetNodeId,
    };
  };

  const ids = new Set(records.keys());
  for (const id of registry.seenAt.keys()) if (livePresence(id, registry.seenAt, now)) ids.add(id);

  return [...ids].map(id => row(id, records.get(id)))
    .concat(unjoined.map(a => row(undefined, a)))
    // Whoever needs its user comes first.
    .sort((a, b) => Number(b.state === BLOCKED) - Number(a.state === BLOCKED) || Number(b.live) - Number(a.live) || a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
}
