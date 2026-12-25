/**
 * Lookup tables over one graph load: node by id, and the edges touching a node.
 *
 * Selection used to scan every node once per neighbour. Build this once when the
 * node or edge array changes and each lookup is a map read.
 */
import type { GraphData, Node as GraphNode } from '../managers/graphDataManager';

type GraphEdge = GraphData['edges'][number];

/** How the server came to hold an edge (ADR-2204 D2); null = not recorded. */
export type ConnectionProvenance = 'asserted' | 'inferred' | 'derived' | null;

/** One edge as seen from the selected node. */
export interface NodeConnection {
  /** The node at the other end. */
  id: string;
  label: string;
  /** The relation, or null when the edge carries none. */
  relation: string | null;
  direction: 'outgoing' | 'incoming';
  provenance: ConnectionProvenance;
}

export interface GraphIndex {
  nodeById: ReadonlyMap<string, GraphNode>;
  /** Edges touching a node, in delivery order; a self-loop appears once. */
  edgesByNode: ReadonlyMap<string, readonly GraphEdge[]>;
}

/** The label the server stores for an edge with no relation (edge.rs UNTYPED_EDGE_LABEL). */
const UNTYPED = 'default';

export function buildNodeById(nodes: readonly GraphNode[]): Map<string, GraphNode> {
  const out = new Map<string, GraphNode>();
  // The first of a duplicated id wins, as Array.find did.
  for (const n of nodes) {
    const id = String(n.id);
    if (!out.has(id)) out.set(id, n);
  }
  return out;
}

/** The page's vault identity; both spellings are on the wire (restClient.ts). Not every node has one. */
export function pageIdFrom(node: GraphNode | undefined): string | undefined {
  const n = node as { metadataId?: string; metadata_id?: string } | undefined;
  return n?.metadataId ?? n?.metadata_id;
}

/**
 * The number `page` has now, for something that was `id` when it was chosen: a new graph can give the
 * number to another page. Null when it has, and `page` is gone; `id` itself while neither is held.
 */
export function idOfPage(nodeById: ReadonlyMap<string, GraphNode>, id: string, page: string | undefined): string | null {
  const there = pageIdFrom(nodeById.get(id));
  if (page === undefined || there === page) return id;
  for (const [other, node] of nodeById) if (pageIdFrom(node) === page) return other;
  return there === undefined ? id : null;
}

export function buildEdgesByNode(edges: readonly GraphEdge[]): Map<string, GraphEdge[]> {
  const out = new Map<string, GraphEdge[]>();
  const add = (id: string, e: GraphEdge) => {
    const list = out.get(id);
    if (list) list.push(e); else out.set(id, [e]);
  };
  for (const e of edges) {
    const s = String(e.source);
    const t = String(e.target);
    add(s, e);
    if (t !== s) add(t, e);
  }
  return out;
}

function provenanceOf(edge: GraphEdge): ConnectionProvenance {
  // REST spreads the server's edge, so the field is present at runtime only.
  const p = (edge as { provenance?: unknown }).provenance;
  return p === 'asserted' || p === 'inferred' || p === 'derived' ? p : null;
}

/** Every edge of `nodeId`, seen from it. */
export function connectionsOf(index: GraphIndex, nodeId: string): NodeConnection[] {
  return (index.edgesByNode.get(nodeId) ?? []).map((e) => connectionFrom(index, nodeId, e));
}

/** One edge of `nodeId`, seen from it. */
export function connectionFrom(index: GraphIndex, nodeId: string, e: GraphEdge): NodeConnection {
  const outgoing = String(e.source) === nodeId;
  const id = String(outgoing ? e.target : e.source);
  const relation = e.edgeType || e.label;
  return {
    id,
    label: index.nodeById.get(id)?.label || id,
    relation: relation && relation !== UNTYPED ? relation : null,
    direction: outgoing ? 'outgoing' : 'incoming',
    provenance: provenanceOf(e),
  };
}

/** Ids of the distinct nodes joined to `nodeId`, itself excluded. */
export function neighbourIds(index: GraphIndex, nodeId: string): string[] {
  const out = new Set<string>();
  for (const e of index.edgesByNode.get(nodeId) ?? []) {
    const s = String(e.source);
    out.add(s === nodeId ? String(e.target) : s);
  }
  out.delete(nodeId);
  return [...out];
}
