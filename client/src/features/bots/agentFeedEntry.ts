/**
 * One line of the agent activity record, and its wording. Pure (no store, no socket) so that the binary
 * dispatch, the activity store and every panel share it.
 */
import { AgentActionType, type AgentActionEvent } from '../../services/binaryProtocol/frameTypes';
import { parseActionPayload } from '../../services/binaryProtocol/agentActionPayload';

// Human verb per action type. Exported so every panel rendering the feed reads
// the same wording from one place.
export const AGENT_ACTION_VERBS: Record<AgentActionType, string> = {
  [AgentActionType.Query]: 'queried',
  [AgentActionType.Update]: 'updated',
  [AgentActionType.Create]: 'created',
  [AgentActionType.Delete]: 'deleted',
  [AgentActionType.Link]: 'linked',
  [AgentActionType.Transform]: 'transformed',
};

export function agentActionVerb(actionType: AgentActionType): string {
  return AGENT_ACTION_VERBS[actionType] ?? AgentActionType[actionType]?.toLowerCase() ?? `action#${actionType}`;
}

export interface AgentActionFeedEntry {
  /** Stable React key / dedupe id. */
  id: string;
  /** Wall-clock ms the event arrived: the wire clock is epoch ms modulo u32::MAX, not a time of day. */
  ts: number;
  sourceAgentId: number;
  actionType: AgentActionType;
  /** Enum name, e.g. 'Query'. */
  actionTypeName: string;
  targetNodeId: number;
  /** Animation duration hint; omitted when the producer sends 0. */
  durationMs?: number;
  /** Declared intent text, when the optional payload carries it. */
  intent?: string;
  /** Post-action verification note, when the optional payload carries it. */
  verification?: string;
}

export function toFeedEntry(event: AgentActionEvent, seq: number, now: number = Date.now()): AgentActionFeedEntry {
  const { intent, verification } = parseActionPayload(event.payload);
  return {
    id: `${event.sourceAgentId}-${event.timestamp}-${seq}`,
    ts: now,
    sourceAgentId: event.sourceAgentId,
    actionType: event.actionType,
    actionTypeName: AgentActionType[event.actionType] ?? `Action#${event.actionType}`,
    targetNodeId: event.targetNodeId,
    durationMs: event.durationMs > 0 ? event.durationMs : undefined,
    intent,
    verification,
  };
}
