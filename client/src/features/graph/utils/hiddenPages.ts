/**
 * A page that is missing from the graph held here has either gone from the server's graph for this
 * person, or is hidden by a choice they made. Only the first is certain, and only without such a choice.
 */
import { useSettingsStore } from '../../../store/settingsStore';
import { restNodeFilterSnapshot } from '../../../store/websocket/filterSync';
import { graphInDoubt, useGraphDoubt } from '../../../store/websocket/graphDoubt';
import { graphDataManager, type GraphData } from '../managers/graphDataManager';

/** Whether the user's own choices can be why a page is not in the graph. `stub`: it was only linked to. */
export function maybeHidden(stub: boolean): boolean {
  return (graphDataManager.getGraphTypeFilter() ?? 'all') !== 'all'
    || restNodeFilterSnapshot() !== null
    || (stub && !useSettingsStore.getState().settings?.nodeFilter?.includeLinkedPages);
}

/**
 * Calls back with every graph that is known to be the server's: on each change outside a doubt, and
 * when a doubt is settled. An empty graph says nothing: it is emptied for a moment before some loads.
 */
export function onSettledGraph(listener: (graph: GraphData) => void): () => void {
  let held: GraphData | null = null;
  const tell = () => { if (held && held.nodes.length > 0 && !graphInDoubt()) listener(held); };
  const offGraph = graphDataManager.onGraphDataChange((graph) => { held = graph; tell(); });
  const offDoubt = useGraphDoubt.subscribe((s, p) => { if (p.inDoubt && !s.inDoubt) tell(); });
  return () => { offGraph(); offDoubt(); };
}
