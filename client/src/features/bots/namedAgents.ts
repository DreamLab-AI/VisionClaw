/**
 * Which agents keep their name at any distance. A few names can be read from the overview, fifty cannot, so
 * past `NAMEPLATE_DENSITY_LIMIT` the places go to the selected agent, then the blocked, then those that acted last. An agent
 * at work keeps its place for two minutes after its last action, whoever acts meanwhile, so that names do not
 * come and go in a crowd where everyone acts every minute or two.
 */
import { useEffect, useMemo, useState } from 'react';
import { create } from 'zustand';
import { useAgentTargetStore, type AgentInfo } from '../../store/agentTargetStore';
import { agentState, BLOCKED, isActiveState, isFinishedState } from './agentState';
import { NAMEPLATE_DENSITY_LIMIT } from './nameplateTier';
import { useSelectedAgent } from './selectedAgentStore';
import type { BotsAgent } from './types/BotsTypes';

/** An action this recent earns a place. */
export const RECENT_ACTION_MS = 60_000;
/** One this recent keeps it, also for an agent the server has begun to call quiet. */
export const HOLD_MS = 120_000;
const RECHECK_MS = 1000;

export interface NamingInput {
  ids: readonly number[];
  agents: ReadonlyMap<number, AgentInfo>;
  actedAt: ReadonlyMap<number, number>;
  records: ReadonlyMap<number, Pick<BotsAgent, 'status'>>;
  selected?: number;
  now: number;
}

export function chooseNamedAgents(input: NamingInput, held: ReadonlySet<number>, limit = NAMEPLATE_DENSITY_LIMIT): Set<number> {
  const { ids, agents, actedAt, records, selected, now } = input;
  if (ids.length <= limit) return new Set(ids);
  const standing = (id: number): number => {
    if (id === selected) return 0;
    const state = agentState(agents.get(id), records.get(id));
    if (state === BLOCKED) return 1;
    if (isFinishedState(state)) return 5;
    const since = now - (actedAt.get(id) ?? -Infinity);
    if (held.has(id) && since < HOLD_MS) return 2;
    if (!isActiveState(state)) return 4;
    return since < RECENT_ACTION_MS ? 2 : 3;
  };
  const ranked = ids.map(id => ({ id, standing: standing(id), held: held.has(id), acted: actedAt.get(id) ?? 0 }));
  ranked.sort((a, b) => a.standing - b.standing || Number(b.held) - Number(a.held) || b.acted - a.acted || a.id - b.id);
  return new Set(ranked.slice(0, limit).map(r => r.id));
}

const sameSet = (a: ReadonlySet<number>, b: ReadonlySet<number>): boolean => a.size === b.size && [...a].every(id => b.has(id));

export function useNamedAgents(ids: readonly number[], records: ReadonlyMap<number, BotsAgent>): ReadonlySet<number> {
  const selected = useSelectedAgent(s => s.wireId);
  const [held, setHeld] = useState<ReadonlySet<number>>(() => new Set());
  const [now, setNow] = useState(() => Date.now());
  const crowded = ids.length > NAMEPLATE_DENSITY_LIMIT;
  useEffect(() => {
    if (!crowded) return undefined;
    const id = window.setInterval(() => setNow(Date.now()), RECHECK_MS);
    return () => window.clearInterval(id);
  }, [crowded]);
  const named = useMemo(() => {
    const { agents, actedAt } = useAgentTargetStore.getState();
    const next = chooseNamedAgents({ ids, agents, actedAt, records, selected, now }, held);
    return sameSet(next, held) ? held : next;
  }, [ids, records, selected, now, held]);
  useEffect(() => { setHeld(named); }, [named]);
  return named;
}

/** Agents drawn on the graph without a name at this moment; each nameplate reports its own. */
export const useNamelessAgents = create<{ ids: ReadonlySet<number> }>(() => ({ ids: new Set() }));

export function reportNameless(id: number, nameless: boolean): void {
  const { ids } = useNamelessAgents.getState();
  if (ids.has(id) === nameless) return;
  const next = new Set(ids);
  if (nameless) next.add(id); else next.delete(id);
  useNamelessAgents.setState({ ids: next });
}
