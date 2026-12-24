/**
 * Drops what agents said about pages when the graph under it changes. A line, an intent and an agent's work
 * node name a page by its number, and a sync can give that number to another page or make the page private;
 * the words would then stand under the wrong page, or outlive the right to read them.
 */
import { useEffect } from 'react';
import { useAgentTargetStore } from '../../store/agentTargetStore';
import { useSettingsStore } from '../../store/settingsStore';
import { restNodeFilterSnapshot } from '../../store/websocket/filterSync';
import { graphInDoubt, useGraphDoubt } from '../../store/websocket/graphDoubt';
import { webSocketService } from '../../store/websocketStore';
import { getActualNodeId } from '../../types/binaryProtocol';
import { graphDataManager, type GraphData } from '../graph/managers/graphDataManager';
import { isLinkedPageStub } from '../graph/managers/dataManager/nodeUtils';
import { pageOf } from '../graph/managers/dataManager/topology';
import { useAgentActivityStore } from './agentActivityStore';

interface Held { page: string; stub: boolean }

/** Whether the user's own choices can be why this page is not in the graph. */
function maybeHidden({ stub }: Held): boolean {
  return (graphDataManager.getGraphTypeFilter() ?? 'all') !== 'all'
    || restNodeFilterSnapshot() !== null
    || (stub && !useSettingsStore.getState().settings?.nodeFilter?.includeLinkedPages);
}

export function useForgetPages(): void {
  useEffect(() => {
    const { forgetWords, forgetPages } = useAgentActivityStore.getState();
    const { forgetTargets } = useAgentTargetStore.getState();
    /** Every number seen so far and its page, also of pages a filter has since hidden. */
    const pages = new Map<number, Held>();
    let now = new Map<number, Held>();

    const forgetGone = () => {
      if (now.size === 0) return;
      const gone = (id: number) => {
        const held = pages.get(id) ?? pages.get(getActualNodeId(id));
        return held !== undefined && !now.has(id) && !now.has(getActualNodeId(id)) && !maybeHidden(held);
      };
      forgetPages(gone);
      forgetTargets(gone);
    };

    const offGraph = graphDataManager.onGraphDataChange(({ nodes }: GraphData) => {
      // The graph is emptied for a moment before some loads: that says nothing about any page.
      if (nodes.length === 0) return;
      now = new Map(nodes.map((n): [number, Held] => [Number(n.id), { page: pageOf(n), stub: isLinkedPageStub(n) }])
        .filter(([id]) => Number.isFinite(id)));
      const renumbered = [...now].some(([id, { page }]) => pages.has(id) && pages.get(id)!.page !== page);
      if (renumbered) { forgetWords(); forgetTargets(); pages.clear(); }
      // A connection starts with a part of the graph: what is missing is known once the doubt is settled.
      else if (!graphInDoubt()) forgetGone();
      for (const [id, held] of now) pages.set(id, held);
    });
    const offDoubt = useGraphDoubt.subscribe((s, p) => { if (p.inDoubt && !s.inDoubt) forgetGone(); });
    // The server's word that it changed the graph: a page this client never held may be the one that went.
    const offUpdated = webSocketService.on('graphUpdated', forgetWords);
    return () => { offGraph(); offDoubt(); offUpdated(); };
  }, []);
}
