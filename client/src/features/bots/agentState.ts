/** An agent's state in words, and its colour, for every surface that names one. */
import type { AgentInfo } from '../../store/agentTargetStore';
import type { BotsAgent } from './types/BotsTypes';
import { agentMarkerColour } from './virtualAgents';

/** Still announced by the server, but without an action for a minute or more: waiting for its user, or gone. */
export const NO_WORD = 'no word';

/** It has said that it cannot go on without its user. */
export const BLOCKED = 'blocked';

/** States that count as doing something. */
export const isActiveState = (state: string): boolean => state === 'active' || state === 'busy' || state === 'working';

const FINISHED: ReadonlySet<string> = new Set(['done', 'completed', 'failed', 'error', 'stopped']);
export const isFinishedState = (state: string): boolean => FINISHED.has(state);

/** The roster's word for a status. The Management API's arrive as Rust variant names (`Running`, `Failed`). */
export function rosterStatus(raw: string | undefined): BotsAgent['status'] {
  const s = (raw || 'unknown').toLowerCase();
  return (s === 'running' ? 'active' : s) as BotsAgent['status'];
}

/**
 * A live `done` frame outranks the roster, which keeps an agent's last status after it has left; but the
 * server sends `done` for a failure too, so a roster word that already says how it ended is kept. Silence says
 * less than either: it is the state only of an agent whose producer gives none. That it is blocked is the agent's
 * own word, or already the roster's, and outranks all but its end; `error` is one, since no answer would free an agent that failed.
 */
export function agentState(info: AgentInfo | undefined, record: Pick<BotsAgent, 'status'> | undefined): string {
  const recorded = record && record.status !== 'unknown' ? record.status : undefined;
  if (recorded && isFinishedState(recorded)) return recorded;
  if (info?.state === 'done') return 'done';
  if (info?.blocked) return BLOCKED;
  if (recorded) return recorded;
  if (!info) return 'unknown';
  return info.quietS === undefined ? 'working' : NO_WORD;
}

/** The state as it is shown: silence says how long, in the headset's words (ADR-2266). */
export function agentStateText(info: AgentInfo | undefined, record: Pick<BotsAgent, 'status'> | undefined): string {
  const state = agentState(info, record);
  if (state !== NO_WORD) return state;
  const minutes = Math.floor((info?.quietS ?? 0) / 60);
  return `${NO_WORD} for ${minutes < 1 ? 'under a minute' : `${minutes} min`}`;
}

const STATE_COLOUR: Record<string, string> = {
  active: '#10b981',
  working: '#10b981',
  busy: '#f59e0b',
  done: '#38bdf8',
  completed: '#38bdf8',
  failed: '#ef4444',
  error: '#ef4444',
  initializing: '#3b82f6',
  terminating: '#a855f7',
  [NO_WORD]: '#9e99b8', // the headset's slate
  [BLOCKED]: '#ff5933', // and its amber-red
};

export const stateColour = (state: string): string => STATE_COLOUR[state] ?? '#6b7280';

/** States an agent is not at work in, which its marker and nameplate must therefore say. */
export const isWaitingState = (state: string): boolean => state === NO_WORD || state === BLOCKED;

/** The colour an agent is drawn in on the graph: its role's or type's, or that of the state it waits in. */
export function agentDrawColour(
  wireId: number,
  info: AgentInfo | undefined,
  record: Pick<BotsAgent, 'status' | 'type'> | undefined,
  typeColour?: (type: string) => string,
): string {
  const state = agentState(info, record);
  return isWaitingState(state) ? stateColour(state) : agentMarkerColour(wireId, record?.type, typeColour);
}
