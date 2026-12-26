/**
 * React bindings for the explore lane (ADR-2184, ADR-2185).
 *
 *  - `useExploreTableSource()` keeps `exploreStore`'s table in step with the graph
 *    load (graphDataManager) and the live analytics; mounted by ExplorePanel and
 *    GraphLegend, ref-counted so several mounts share one subscription.
 *  - `useExploreState()` re-renders on any table or clause change.
 *  - `useActiveFilterCount()` counts the active explore-panel filters.
 *  - `useExploreEncoding()` installs the column encoder for
 *    `visualisation.graphView.explore.colorBy` / `sizeBy` and returns the legend.
 */
import { useEffect, useMemo, useSyncExternalStore } from 'react';
import { useSettingsStore } from '../../../store/settingsStore';
import { graphDataManager, type GraphData } from '../managers/graphDataManager';
import { nodeAnalyticsStore } from '../../analytics/store/nodeAnalyticsStore';
import { sharedNodeIndexResolver } from '../state/nodeIndex';
import { nodeEncoding as sharedEncoding, type NodeEncoding } from '../state/nodeEncoding';
import { exploreStore, type ExploreStore } from './exploreStore';
import { createColumnEncoding, createSchemeLegend, type LegendModel } from './columnEncoder';
import { isSchemeColorBy } from '../state/nodeEncoding';
import { clusterColours, communityColours } from '../state/groupColours';
import { createTableBuilder, type TableBuilder } from './tableBuilder';

/** How often the live analytics columns (centrality, community, …) are re-read while mounted. */
export const ANALYTICS_REFRESH_MS = 5000;

// --- table source (ref-counted) ---------------------------------------------------

interface SourceState {
  refs: number;
  unsubscribe: (() => void) | null;
  timer: ReturnType<typeof setInterval> | null;
  nodes: GraphData['nodes'] | null;
  indexMap: Map<string, number>;
  analytics: Float32Array | null;
  /** Links per render slot, counted as GraphManager's connectionCountMap counts them. */
  degree: Uint32Array;
}

const source: SourceState = {
  refs: 0, unsubscribe: null, timer: null, nodes: null, indexMap: new Map(), analytics: null, degree: new Uint32Array(0),
};

function sameFloats(a: Float32Array | null, b: Float32Array | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i] && !(Number.isNaN(a[i]) && Number.isNaN(b[i]))) return false;
  return true;
}

export function countLinks(edges: GraphData['edges'], indexMap: ReadonlyMap<string, number>): Uint32Array {
  const out = new Uint32Array(indexMap.size);
  for (const e of edges) {
    const s = indexMap.get(String(e.source));
    const t = indexMap.get(String(e.target));
    if (s !== undefined) out[s]++;
    if (t !== undefined) out[t]++;
  }
  return out;
}

let builder: TableBuilder | null = null;
let buildSeq = 0;

/**
 * Rebuild the table (in the worker when it can start). Builds may overlap; only
 * the latest one is adopted.
 */
function rebuild(store: ExploreStore): void {
  if (!source.nodes) return;
  const a = readAnalytics();
  // keep a private copy: the store may reuse its buffer
  source.analytics = a ? a.slice() : null;
  builder ??= createTableBuilder();
  const seq = ++buildSeq;
  const degree = source.degree;
  void builder.build({
    nodes: source.nodes,
    indexMap: source.indexMap,
    analytics: source.analytics,
    nodeFilter: useSettingsStore.getState().settings?.nodeFilter,
  }).then((built) => {
    if (seq === buildSeq) store.setColumns({ ...built.table, degree }, built.eligible);
  });
}

/**
 * Read analytics through the shared render index map so the store's one-slot
 * cache (keyed by map identity) stays warm for GemNodes and useNodeEncodingSync.
 * Reading with a private map evicts it and forces a whole-graph re-encode. The
 * shared map is built from the same `data.nodes` order; just after a new load it
 * can lag one render, so fall back to the private map while the sizes differ.
 */
function readAnalytics(): Float32Array | null {
  const shared = sharedNodeIndexResolver();
  const map = shared.size === source.indexMap.size ? shared : source.indexMap;
  return nodeAnalyticsStore.getIndexedBuffer(map);
}

/**
 * graphDataManager emits only on a new graph load (setGraphData, hash-deduplicated;
 * positions arrive on a separate channel), so every emission rebuilds the table.
 * The index map is the order of `data.nodes`, which is how GraphManager builds the
 * shared render index (state/nodeIndex.ts).
 */
function onGraphData(data: GraphData, store: ExploreStore): void {
  source.nodes = data.nodes;
  source.indexMap = new Map(data.nodes.map((n, i) => [String(n.id), i]));
  source.degree = countLinks(data.edges, source.indexMap);
  rebuild(store);
}

function acquireSource(store: ExploreStore): () => void {
  if (source.refs++ === 0) {
    source.unsubscribe = graphDataManager.onGraphDataChange((d) => onGraphData(d, store));
    source.timer = setInterval(() => {
      // Compare contents, not identity: the shared buffer is reused across ticks.
      const a = source.nodes ? readAnalytics() : null;
      if (!sameFloats(a, source.analytics)) rebuild(store);
    }, ANALYTICS_REFRESH_MS);
  }
  return () => {
    if (--source.refs > 0) return;
    source.unsubscribe?.();
    if (source.timer) clearInterval(source.timer);
    source.unsubscribe = null;
    source.timer = null;
    builder?.dispose();
    builder = null;
    source.nodes = null; // the next mount starts from the graph held then
  };
}

/** Keep the explore table fed from the graph load while the caller is mounted. */
export function useExploreTableSource(store: ExploreStore = exploreStore): void {
  const includeLinkedPages = useSettingsStore((s) => s.settings?.nodeFilter?.includeLinkedPages ?? false);
  useEffect(() => acquireSource(store), [store]);
  // The population scope decides which rows count; rebuild when it changes.
  useEffect(() => { rebuild(store); }, [includeLinkedPages, store]);
}

// --- state hooks -----------------------------------------------------------------

export function useExploreState(store: ExploreStore = exploreStore) {
  const version = useSyncExternalStore(
    (cb) => store.subscribe(cb),
    () => store.version,
    () => store.version,
  );
  return { version, table: store.table, crossfilter: store.crossfilter, store };
}

/** Number of active explore-panel filters (one per widget with a clause). */
export function useActiveFilterCount(store: ExploreStore = exploreStore): number {
  return useSyncExternalStore(
    (cb) => store.subscribe(cb),
    () => store.activeCount(),
    () => store.activeCount(),
  );
}

/** How many nodes pass while an explore-panel filter is on (the panel's own count); null without one. */
export function useMatchCount(store: ExploreStore = exploreStore): number | null {
  const active = useActiveFilterCount(store) > 0;
  const version = useSyncExternalStore((cb) => store.subscribe(cb), () => store.litVersion, () => store.litVersion);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => (active ? store.litCount() : null), [active, version, store]);
}

// --- encoding --------------------------------------------------------------------

function useGroupColourVersion(): number {
  return useSyncExternalStore(
    (cb) => {
      const offs = [communityColours.subscribe(cb), clusterColours.subscribe(cb)];
      return () => offs.forEach((off) => off());
    },
    () => communityColours.version + clusterColours.version,
  );
}

/**
 * Install the column encoder for the colorBy / sizeBy settings and return the
 * legend. Restores the default encoder on unmount or when both are default.
 *
 * `nodeEncoding.setEncoder` takes effect on the renderer's next `encodeAll`.
 */
export function useExploreEncoding(
  store: ExploreStore = exploreStore,
  encoding: NodeEncoding = sharedEncoding,
): LegendModel {
  const colorBy = useSettingsStore((s) => String(s.settings?.visualisation?.graphView?.explore?.colorBy ?? 'scheme'));
  const sizeBy = useSettingsStore((s) => s.settings?.visualisation?.graphView?.explore?.sizeBy ?? 'none');
  const colorScheme = useSettingsStore((s) => String(s.settings?.visualisation?.graphs?.knowledge?.nodes?.colorScheme ?? 'type'));
  const { table } = useExploreState(store);
  // Community and cluster colours can change under the same table.
  const groups = useGroupColourVersion();
  const result = useMemo(() => createColumnEncoding(table, colorBy, sizeBy), [table, colorBy, sizeBy, groups]);
  // colorBy 'scheme': the legend describes today's look under nodes.colorScheme.
  const legend = useMemo<LegendModel>(() => (isSchemeColorBy(colorBy)
    ? { entries: [...createSchemeLegend(table, colorScheme), ...result.legend.entries] }
    : result.legend), [colorBy, colorScheme, table, result, groups]);
  useEffect(() => {
    encoding.setEncoder(result.encoder);
    return () => { encoding.setEncoder(null); };
  }, [result, encoding]);
  return legend;
}
