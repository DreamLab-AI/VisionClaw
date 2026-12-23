/**
 * Keeps a filter on detected groups (communities, clusters) pointing at the same
 * nodes. Each detection run numbers its groups afresh and reuses the numbers, so
 * an id picked before a run may name another group after it.
 */
import { NODE_TABLE_COLUMN, type NodeColumns } from './tableSchema';

/** Overlap (Jaccard) at which two groups are one: the server's rule for `stableId` (ADR-2206). */
const SAME_GROUP = 0.5;

/** Group value per node id, over the delivered rows. */
function membership(table: NodeColumns, column: string): Map<string, string | null> {
  const out = new Map<string, string | null>();
  const id = table.columns.id;
  const c = table.columns[column];
  if (id?.type !== 'text' || c?.type !== 'categorical') return out;
  for (let i = 0; i < table.rowCount; i++) {
    const n = id.values[i];
    if (table.present[i] && n !== null) out.set(n, c.codes[i] < 0 ? null : c.dictionary[c.codes[i]]);
  }
  return out;
}

/**
 * The values of `column` in `next` that hold the groups `values` held in `prev`,
 * judged on the nodes both tables have. A group with no match is dropped. Returns
 * `values` itself when nothing changed, and for columns that no run renumbers.
 */
export function followGroups(prev: NodeColumns, next: NodeColumns, column: string, values: readonly string[]): readonly string[] {
  if (NODE_TABLE_COLUMN[column]?.nullId === undefined) return values;
  const was = membership(prev, column);
  const is = membership(next, column);
  const picked = new Map(values.map((v) => [v, { size: 0, overlap: new Map<string, number>() }]));
  const sizes = new Map<string, number>();
  for (const [node, from] of was) {
    const to = is.get(node);
    if (to === undefined) continue;
    if (to !== null) sizes.set(to, (sizes.get(to) ?? 0) + 1);
    const p = from === null ? undefined : picked.get(from);
    if (!p) continue;
    p.size++;
    if (to !== null) p.overlap.set(to, (p.overlap.get(to) ?? 0) + 1);
  }
  const out = new Set<string>();
  for (const { size, overlap } of picked.values()) {
    let best: string | null = null;
    let bestShare = 0;
    for (const [to, n] of overlap) {
      const share = n / (size + sizes.get(to)! - n);
      if (share >= SAME_GROUP && share > bestShare) { best = to; bestShare = share; }
    }
    if (best !== null) out.add(best);
  }
  return out.size === values.length && values.every((v) => out.has(v)) ? values : [...out];
}
