import { describe, it, expect } from 'vitest';
import { buildNodeColumns, type NodeColumns } from '../tableSchema';
import { cellText, sortRows, type Sort } from '../resultRows';
import { countLinks } from '../useExplore';
import { node } from './fixtures';

const NODES = [
  node(1, 'beta', { domain: 'robotics', maturity: 'mature' }),
  node(2, 'Alpha', { domain: 'ai', maturity: 'draft', public: 'true', last_commit: '2026-01-10T00:00:00Z' }),
  node(3, 'gamma 10', { maturity: 'growing' }),
  node(4, 'gamma 9', { domain: 'ai' }),
];
const index = new Map(NODES.map((n, i) => [String(n.id), i]));
const table: NodeColumns = { ...buildNodeColumns(NODES, { indexMap: index }), degree: new Uint32Array([1, 5, 5, 0]) };
const ids = (sort: Sort) => sortRows(table, [0, 1, 2, 3], sort).map((r) => cellText(table, 'id', r));

describe('result rows', () => {
  it('sorts names without regard to case, and numbers in them by value', () => {
    expect(ids({ key: 'label', descending: false })).toEqual(['2', '1', '4', '3']);
    expect(ids({ key: 'label', descending: true })).toEqual(['3', '4', '1', '2']);
  });
  it('sorts by links, ties by name', () => {
    expect(ids({ key: 'links', descending: true })).toEqual(['2', '3', '1', '4']);
  });
  it('sorts maturity by tier and puts missing values last in both directions', () => {
    expect(ids({ key: 'maturity', descending: false })).toEqual(['2', '3', '1', '4']);
    expect(ids({ key: 'maturity', descending: true })).toEqual(['1', '3', '2', '4']);
    expect(ids({ key: 'domain', descending: true })).toEqual(['1', '2', '4', '3']);
  });
  it('writes each column type as text, and a missing value as nothing', () => {
    expect(cellText(table, 'public', 1)).toBe('true');
    expect(cellText(table, 'public', 0)).toBe('');
    expect(cellText(table, 'last_commit', 1)).toBe('2026-01-10T00:00:00.000Z');
    expect(cellText(table, 'domain', 2)).toBe('');
    expect(cellText(table, 'quality_score', 0)).toBe('');
    expect(cellText(table, 'nope', 0)).toBe('');
  });
  it('counts links at both ends and skips nodes that were not delivered', () => {
    const edges = [{ id: 'a', source: '1', target: '2' }, { id: 'b', source: '2', target: '99' }];
    expect(Array.from(countLinks(edges, index))).toEqual([1, 2, 0, 0]);
  });
});
