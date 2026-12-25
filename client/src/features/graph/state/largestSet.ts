/**
 * The largest set of the graph on screen (`nodeScaling.largestSetOf`), published by GraphManager
 * for the settings panel, which shows the node size that acts.
 */
import { useSyncExternalStore } from 'react';
import type { GraphVisualMode } from '../hooks/useGraphVisualState';

let current: GraphVisualMode | null = null;
const listeners = new Set<() => void>();

export function publishLargestSet(mode: GraphVisualMode | null): void {
  if (mode === current) return;
  current = mode;
  for (const l of listeners) l();
}

export const largestSet = (): GraphVisualMode | null => current;

export function useLargestSet(): GraphVisualMode | null {
  return useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l); }; }, largestSet);
}
