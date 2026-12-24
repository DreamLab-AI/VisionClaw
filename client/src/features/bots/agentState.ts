/** An agent's state in words, and its colour, for every surface that names one. */
import type { AgentInfo } from '../../store/agentTargetStore';
import type { BotsAgent } from './types/BotsTypes';

/** States that count as doing something. */
export const isActiveState = (state: string): boolean => state === 'active' || state === 'busy' || state === 'working';

const FINISHED: ReadonlySet<string> = new Set(['done', 'completed', 'failed', 'stopped']);
export const isFinishedState = (state: string): boolean => FINISHED.has(state);

/** The roster's word for a status. The Management API's arrive as Rust variant names (`Running`, `Failed`). */
export function rosterStatus(raw: string | undefined): BotsAgent['status'] {
  const s = (raw || 'unknown').toLowerCase();
  return (s === 'running' ? 'active' : s) as BotsAgent['status'];
}

/**
 * A live `done` frame outranks the roster, which keeps an agent's last status after it has left; but the
 * server sends `done` for a failure too, so a roster word that already says how it ended is kept.
 */
export function agentState(info: AgentInfo | undefined, record: Pick<BotsAgent, 'status'> | undefined): string {
  const recorded = record && record.status !== 'unknown' ? record.status : undefined;
  if (recorded && isFinishedState(recorded)) return recorded;
  if (info?.state === 'done') return 'done';
  return recorded ?? (info ? 'working' : 'unknown');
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
};

export const stateColour = (state: string): string => STATE_COLOUR[state] ?? '#6b7280';
