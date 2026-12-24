import { createLogger } from '../../../../utils/loggerConfig';
import { debugState } from '../../../../utils/clientDebugState';
import { stringToU32 } from '../../../../types/idMapping';
import { startTransition } from 'react';
import type { GraphData, Node } from '../graphWorkerProxy';

const logger = createLogger('GraphDataManager.topology');

export type GraphDataChangeListener = (data: GraphData) => void;

/** The name the server knows the node's page by, for a message about it; not every node has one. */
export function pageNameOf(node: Node): string | undefined {
  const n = node as { metadataId?: string; metadata_id?: string };
  return n.metadataId ?? n.metadata_id;
}

/** The page a node stands for. Its id is only its number in this graph and can go to another page. */
export const pageOf = (node: Node): string => pageNameOf(node) ?? String(node.id);

/**
 * Topology hash: collapses REST/WebSocket/retry duplicate deliveries (ADR-03 D5). It covers which
 * page has which number, how it is called and what links to what, so a rename or one page swapped
 * for another is a change even when every count stays the same. Positions are not part of it.
 */
export function topologyHash(g: GraphData): string {
  const nodes = g.nodes || [];
  const edges = g.edges || [];
  let h = 0x811c9dc5; // FNV-1a over the text, with a separator after each part
  const add = (part: unknown) => {
    const text = String(part ?? '');
    for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
    h = Math.imul(h ^ 0x1f, 0x01000193);
  };
  for (const node of nodes) {
    add(node.id);
    add(pageOf(node));
    add(node.label);
  }
  for (const edge of edges) {
    add(edge.source);
    add(edge.target);
  }
  return `${nodes.length}-${edges.length}-${(h >>> 0).toString(16)}`;
}

/**
 * Build/rebuild both nodeIdMap (string→number) and reverseNodeIdMap (number→string)
 * from a validated node list.
 */
export function buildNodeIdMaps(
  nodes: Node[],
  nodeIdMap: Map<string, number>,
  reverseNodeIdMap: Map<number, string>,
): void {
  nodeIdMap.clear();
  reverseNodeIdMap.clear();

  for (const node of nodes) {
    const numericId = parseInt(node.id, 10);
    if (!isNaN(numericId) && numericId >= 0 && numericId <= 0xFFFFFFFF) {
      nodeIdMap.set(node.id, numericId);
      reverseNodeIdMap.set(numericId, node.id);
    } else {
      let mappedId = stringToU32(node.id);
      while (reverseNodeIdMap.has(mappedId) && reverseNodeIdMap.get(mappedId) !== node.id) {
        mappedId = (mappedId + 1) >>> 0;
      }
      nodeIdMap.set(node.id, mappedId);
      reverseNodeIdMap.set(mappedId, node.id);
    }
  }
}

/**
 * Insert or update a single node's entry in both maps.
 * Used by addNode without a full rebuild.
 */
export function upsertNodeIdEntry(
  node: Node,
  nodeIdMap: Map<string, number>,
  reverseNodeIdMap: Map<number, string>,
): void {
  const numericId = parseInt(node.id, 10);
  if (!isNaN(numericId)) {
    nodeIdMap.set(node.id, numericId);
    reverseNodeIdMap.set(numericId, node.id);
  } else {
    let mappedId = stringToU32(node.id);
    while (reverseNodeIdMap.has(mappedId) && reverseNodeIdMap.get(mappedId) !== node.id) {
      mappedId = (mappedId + 1) >>> 0;
    }
    nodeIdMap.set(node.id, mappedId);
    reverseNodeIdMap.set(mappedId, node.id);
  }
}

/**
 * ADR-03 D5 single delivery path.
 *
 * If the incoming topology hash matches the cached hash the call is a no-op.
 * Otherwise updates `lastGraphData` + `lastGraphDataHash` and fires all
 * subscribers via `queueMicrotask` (one notification per genuine change).
 *
 * Returns the new hash (or the existing hash when the call was a no-op) so
 * callers can update their state record.
 */
export function setDataAndNotify(
  incoming: GraphData,
  cachedHash: string | null,
  listeners: Set<GraphDataChangeListener>,
  onUpdate: (data: GraphData, hash: string) => void,
): void {
  const hash = topologyHash(incoming);
  if (hash === cachedHash) {
    return; // dedup short-circuit
  }

  onUpdate(incoming, hash);

  const snapshot = incoming;
  queueMicrotask(() => {
    listeners.forEach(listener => {
      try {
        startTransition(() => {
          listener(snapshot);
        });
      } catch (error) {
        logger.error('Error in graph data listener:', error);
      }
    });
  });
}

/** Deliver cached snapshot to a newly registered listener (deferred). */
export function replayToListener(
  listener: GraphDataChangeListener,
  lastGraphData: GraphData | null,
): void {
  if (!lastGraphData) return;
  const snapshot = lastGraphData;
  queueMicrotask(() => {
    try {
      listener(snapshot);
    } catch (error) {
      logger.error('Error in initial graph data listener:', error);
    }
  });
}
