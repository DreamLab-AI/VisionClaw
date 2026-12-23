/**
 * How far apart two nodes are, counted in links, over the graph this user was sent.
 *
 * Links are followed in either direction. An edge's `weight` is not used: it is how
 * strongly two nodes are joined, so adding weights up would put close nodes far apart.
 * Pure TS, no React.
 */
import { connectionFrom, type GraphIndex, type NodeConnection } from '../utils/graphIndex';

type GraphEdge = NonNullable<ReturnType<GraphIndex['edgesByNode']['get']>>[number];

const farEnd = (e: GraphEdge, id: string): string => {
  const s = String(e.source);
  return s === id ? String(e.target) : s;
};

/** Links from `source` to every node it reaches (itself 0); null when it is not in the graph. */
export function linkDistances(index: GraphIndex, source: string): Map<string, number> | null {
  if (!index.nodeById.has(source)) return null;
  const hops = new Map([[source, 0]]);
  // A Map visits entries added while it is walked, so it is its own queue.
  for (const [id, h] of hops) {
    for (const e of index.edgesByNode.get(id) ?? []) {
      const next = farEnd(e, id);
      if (!hops.has(next) && index.nodeById.has(next)) hops.set(next, h + 1);
    }
  }
  return hops;
}

/**
 * A shortest path as the links walked, empty when both ends are one node, or null when
 * nothing joins them.
 *
 * Of the equally short paths it takes the one through the least-linked nodes: a path
 * through a page that links to everything says little about why two nodes are related.
 */
export function shortestPath(index: GraphIndex, from: string, to: string): NodeConnection[] | null {
  if (!index.nodeById.has(from) || !index.nodeById.has(to)) return null;
  const links = (id: string) => index.edgesByNode.get(id) ?? [];
  const seen = new Map<string, { hops: number; cost: number; prev: string | null }>([[from, { hops: 0, cost: 0, prev: null }]]);
  // Nodes leave the queue in order of hops, so a node's cost is final before it is walked from.
  for (const [id, at] of seen) {
    const end = seen.get(to);
    if (end && at.hops >= end.hops) break;
    const cost = at.cost + (id === from ? 0 : Math.log(links(id).length));
    for (const e of links(id)) {
      const next = farEnd(e, id);
      if (!index.nodeById.has(next)) continue;
      const known = seen.get(next);
      if (!known) seen.set(next, { hops: at.hops + 1, cost, prev: id });
      else if (known.hops === at.hops + 1 && cost < known.cost) { known.cost = cost; known.prev = id; }
    }
  }
  if (!seen.has(to)) return null;
  const path: NodeConnection[] = [];
  for (let id = to, prev = seen.get(to)!.prev; prev !== null; id = prev, prev = seen.get(id)!.prev) {
    path.unshift(bestLink(index, prev, id));
  }
  return path;
}

const PROVENANCE_RANK = { asserted: 0, inferred: 1, derived: 2 } as const;

/** Of the links joining two neighbours, the one that says most: named first, then authored. */
function bestLink(index: GraphIndex, from: string, to: string): NodeConnection {
  const rank = (c: NodeConnection) => (c.relation ? 0 : 4) + (c.provenance ? PROVENANCE_RANK[c.provenance] : 3);
  return (index.edgesByNode.get(from) ?? [])
    .filter((e) => farEnd(e, from) === to)
    .map((e) => connectionFrom(index, from, e))
    .reduce((a, b) => (rank(b) < rank(a) ? b : a));
}
