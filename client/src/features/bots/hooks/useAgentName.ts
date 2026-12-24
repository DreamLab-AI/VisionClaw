/** The name an agent is listed under, now or when it was last here. */
import { useCallback, useMemo } from 'react';
import { useAgentActivityStore } from '../agentActivityStore';
import { nameplateText } from '../agentNames';
import { useAgentRows } from './useAgentRows';

export function useAgentName(): (wireId: number) => string {
  const names = useAgentActivityStore((s) => s.names);
  const rows = useAgentRows();
  const listed = useMemo(() => new Map(rows.map((r) => [r.wireId, r.name])), [rows]);
  return useCallback((id: number) => listed.get(id) ?? names.get(id) ?? nameplateText(id, undefined, undefined), [listed, names]);
}
