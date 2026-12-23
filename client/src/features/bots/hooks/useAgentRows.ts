/** `buildAgentRows` over the live stores. */
import { useEffect, useMemo, useState } from 'react';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { useBotsDataOptional } from '../contexts/BotsDataContext';
import { useAgentActivityStore } from '../agentActivityStore';
import { buildAgentRows, type AgentRow } from '../agentRows';

/** The registry forgets the silent only when another frame arrives, so expiry is checked on a clock too. */
const EXPIRY_CHECK_MS = 5000;

export function useAgentRows(): AgentRow[] {
  const roster = useBotsDataOptional()?.botsData?.agents;
  const targets = useAgentTargetStore(s => s.targets);
  const seenAt = useAgentTargetStore(s => s.seenAt);
  const agents = useAgentTargetStore(s => s.agents);
  const activity = useAgentActivityStore(s => s.entries);
  const [tick, setTick] = useState(0);

  useEffect(() => {
    const id = window.setInterval(() => setTick(t => t + 1), EXPIRY_CHECK_MS);
    return () => window.clearInterval(id);
  }, []);

  const rows = useMemo(
    () => buildAgentRows(roster ?? [], { targets, seenAt, agents }, activity, Date.now()),
    // `tick` only forces the expiry to be re-read.
    [roster, targets, seenAt, agents, activity, tick],
  );

  const remember = useAgentActivityStore(s => s.remember);
  useEffect(() => remember(rows), [rows, remember]);
  return rows;
}
