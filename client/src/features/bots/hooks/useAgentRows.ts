/** `buildAgentRows` over the live stores. */
import { useEffect, useMemo, useState } from 'react';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { useGraphDoubt } from '../../../store/websocket/graphDoubt';
import { useBotsDataOptional } from '../contexts/BotsDataContext';
import { useAgentActivityStore } from '../agentActivityStore';
import { buildAgentRows, type AgentRow } from '../agentRows';
import type { BotsAgent } from '../types/BotsTypes';

/** The registry forgets the silent only when another frame arrives, so expiry is checked on a clock too. */
const EXPIRY_CHECK_MS = 5000;
/** Frames arrive far faster than a list can be read; the first is shown at once, the rest in steps. */
const REFRESH_MS = 250;

/** Several surfaces show the rows at once: one build serves them all while its inputs are the same. */
let built: { inputs: readonly unknown[]; rows: AgentRow[] } | null = null;

function currentRows(roster: readonly BotsAgent[] | undefined): AgentRow[] {
  const { targets, seenAt, agents } = useAgentTargetStore.getState();
  const { entries } = useAgentActivityStore.getState();
  const now = Date.now();
  // Between the server's word that its graph changed and the load of it, a number can be either graph's.
  const { changed } = useGraphDoubt.getState();
  const inputs = [roster, targets, seenAt, agents, entries, changed, Math.floor(now / 1000)];
  if (!built || inputs.some((v, i) => v !== built!.inputs[i])) {
    const rows = buildAgentRows(roster ?? [], { targets, seenAt, agents }, entries, now);
    built = { inputs, rows: changed ? rows.map((r) => ({ ...r, targetNodeId: undefined })) : rows };
  }
  return built.rows;
}

export function useAgentRows(): AgentRow[] {
  const roster = useBotsDataOptional()?.botsData?.agents;
  const [version, setVersion] = useState(0);

  useEffect(() => {
    const refresh = () => setVersion(v => v + 1);
    let pending: number | undefined;
    let last = -Infinity;
    const onChange = () => {
      if (pending !== undefined) return;
      const wait = last + REFRESH_MS - Date.now();
      if (wait <= 0) { last = Date.now(); refresh(); return; }
      pending = window.setTimeout(() => { pending = undefined; last = Date.now(); refresh(); }, wait);
    };
    const offs = [useAgentTargetStore.subscribe(onChange), useAgentActivityStore.subscribe((s, p) => {
      if (s.entries !== p.entries) onChange();
    }), useGraphDoubt.subscribe((s, p) => { if (s.changed !== p.changed) refresh(); })];
    const id = window.setInterval(refresh, EXPIRY_CHECK_MS);
    refresh(); // anything that arrived between the first render and here
    return () => { offs.forEach(off => off()); window.clearInterval(id); window.clearTimeout(pending); };
  }, []);

  // `version` only says that the stores, read inside, have moved on.
  const rows = useMemo(() => currentRows(roster), [roster, version]);

  const remember = useAgentActivityStore(s => s.remember);
  useEffect(() => remember(rows), [rows, remember]);
  return rows;
}
