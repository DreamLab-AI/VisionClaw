/**
 * ADR-2206 — keeps the server's community labels fresh for the hulls and the legend.
 *
 * Fetches when the partition signature a caller holds changes (at most once per
 * `MIN_INTERVAL_MS`) and on a slow heartbeat. A response is never cancelled by a
 * re-render: ordering is `acceptLabels`' job (an older generation loses), so a
 * slow first compute still lands.
 *
 * All callers share one response and one fetch schedule. Their signatures may
 * differ (the hulls count the nodes in view, the legend the whole table): a
 * fetch started after a caller's signature changed serves that caller too.
 */
import { useEffect, useSyncExternalStore } from 'react';
import { communityColours } from '../state/groupColours';
import { acceptLabels, fetchCommunityLabels, stableIdsOf, type CommunityLabelsResponse } from './communityLabels';

export const MIN_INTERVAL_MS = 5_000;
export const HEARTBEAT_MS = 60_000;

const shared = {
  labels: null as CommunityLabelsResponse | null,
  lastFetchAt: -Infinity,
  /** Fetches started since the first caller mounted. */
  fetches: 0,
  /** Bumps when the last caller leaves, so a late response lands nowhere. */
  session: 0,
  listeners: new Set<() => void>(),
};

function refetch(): void {
  shared.lastFetchAt = Date.now();
  shared.fetches++;
  const { session } = shared;
  void fetchCommunityLabels().then((r) => {
    if (session !== shared.session) return;
    const next = acceptLabels(shared.labels, r);
    if (next === shared.labels) return;
    shared.labels = next;
    communityColours.setStableIds(stableIdsOf(next));
    for (const l of shared.listeners) l();
  });
}

function subscribe(listener: () => void): () => void {
  shared.listeners.add(listener);
  return () => {
    shared.listeners.delete(listener);
    if (shared.listeners.size > 0) return;
    shared.labels = null;
    shared.lastFetchAt = -Infinity;
    shared.fetches = 0;
    shared.session++;
  };
}

export function useCommunityLabels(enabled: boolean, signature: string): CommunityLabelsResponse | null {
  const labels = useSyncExternalStore(subscribe, () => shared.labels, () => null);

  useEffect(() => {
    if (!enabled || !signature) return;
    const seen = shared.fetches;
    const wait = Math.max(0, shared.lastFetchAt + MIN_INTERVAL_MS - Date.now());
    const t = setTimeout(() => { if (shared.fetches === seen) refetch(); }, wait);
    return () => clearTimeout(t);
  }, [enabled, signature]);

  const hasPartition = signature !== '';
  useEffect(() => {
    if (!enabled || !hasPartition) return;
    const i = setInterval(() => {
      if (Date.now() - shared.lastFetchAt >= MIN_INTERVAL_MS) refetch();
    }, HEARTBEAT_MS);
    return () => clearInterval(i);
  }, [enabled, hasPartition]);

  return labels;
}
