/**
 * Drops what agents said about pages when the graph under it changes. A line and an intent name a page by its
 * number, and a sync can give that number to another page or make the page private; the words would then
 * stand under the wrong page, or outlive the right to read them.
 */
import { useEffect } from 'react';
import { webSocketService } from '../../store/websocketStore';
import { getActualNodeId } from '../../types/binaryProtocol';
import { graphDataManager, type GraphData } from '../graph/managers/graphDataManager';
import { pageOf } from '../graph/managers/dataManager/topology';
import { useAgentActivityStore } from './agentActivityStore';

export function useForgetPages(): void {
  useEffect(() => {
    const { forgetWords, forgetPages } = useAgentActivityStore.getState();
    /** Every number seen so far and its page, also of pages a filter has since hidden. */
    const pages = new Map<number, string>();

    const offGraph = graphDataManager.onGraphDataChange(({ nodes }: GraphData) => {
      // The graph is emptied for a moment before some loads: that says nothing about any page.
      if (nodes.length === 0) return;
      const now = new Map(nodes.map((n): [number, string] => [Number(n.id), pageOf(n)]).filter(([id]) => Number.isFinite(id)));
      const renumbered = [...now].some(([id, page]) => pages.has(id) && pages.get(id) !== page);
      if (renumbered) { forgetWords(); pages.clear(); }
      else forgetPages((id) => [id, getActualNodeId(id)].some((n) => pages.has(n)) && ![id, getActualNodeId(id)].some((n) => now.has(n)));
      for (const [id, page] of now) pages.set(id, page);
    });
    // The server's word that it changed the graph: a page this client never held may be the one that went.
    const offUpdated = webSocketService.on('graphUpdated', forgetWords);
    return () => { offGraph(); offUpdated(); };
  }, []);
}
