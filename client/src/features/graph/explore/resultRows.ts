/** The rows of the Explore results table: cell text and sort order (inspect-2). */
import type { NodeColumns } from './tableSchema';

export type SortKey = 'label' | 'type' | 'domain' | 'maturity' | 'links';
export interface Sort { key: SortKey; descending: boolean }

/** Names run A to Z first; link counts run from the best connected down. */
export const defaultDirection = (key: SortKey): Sort => ({ key, descending: key === 'links' });

/** A cell as text, '' when the column is absent or the value is missing. */
export function cellText(table: NodeColumns, column: string, row: number): string {
  const c = table.columns[column];
  if (!c) return '';
  switch (c.type) {
    case 'text': return c.values[row] ?? '';
    case 'categorical': return c.codes[row] >= 0 ? c.dictionary[c.codes[row]] : '';
    case 'boolean': return c.values[row] < 0 ? '' : c.values[row] === 1 ? 'true' : 'false';
    case 'temporal': return Number.isNaN(c.values[row]) ? '' : new Date(c.values[row]).toISOString();
    default: return Number.isNaN(c.values[row]) ? '' : String(c.values[row]);
  }
}

const collator = new Intl.Collator('en-GB', { sensitivity: 'base', numeric: true });

/** `rows` in sort order. Missing values go last either way; ties run by name, then by row. */
export function sortRows(table: NodeColumns, rows: readonly number[], { key, descending }: Sort): number[] {
  const sign = descending ? -1 : 1;
  const label = new Map(rows.map((r) => [r, cellText(table, 'label', r)]));
  const byLabel = (a: number, b: number) => collator.compare(label.get(a)!, label.get(b)!) || a - b;
  const out = [...rows];
  if (key === 'label') return out.sort((a, b) => sign * collator.compare(label.get(a)!, label.get(b)!) || a - b);
  if (key === 'links') return out.sort((a, b) => sign * ((table.degree?.[a] ?? 0) - (table.degree?.[b] ?? 0)) || byLabel(a, b));
  // A declared order (maturity tiers) is the dictionary's order; other categories sort by name.
  const c = table.columns[key];
  if (c?.type !== 'categorical') return out.sort(byLabel);
  const rank = c.def.order
    ? c.dictionary.map((_, k) => k)
    : c.dictionary.map((v, k) => ({ v, k })).sort((x, y) => collator.compare(x.v, y.v))
      .reduce<number[]>((acc, { k }, at) => { acc[k] = at; return acc; }, []);
  return out.sort((a, b) => {
    const ka = c.codes[a];
    const kb = c.codes[b];
    if (ka < 0 || kb < 0) return ka === kb ? byLabel(a, b) : ka < 0 ? 1 : -1;
    return sign * (rank[ka] - rank[kb]) || byLabel(a, b);
  });
}
