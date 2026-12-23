import { describe, it, expect } from 'vitest';
import { followGroups } from '../followGroups';
import { buildNodeColumns, type NodeColumns } from '../tableSchema';
import { node } from './fixtures';

/** A table of nodes 1..n (or `ids`) with the given community per node; 0 = unassigned. */
function table(communities: number[], ids = communities.map((_, i) => i + 1)): NodeColumns {
  const analytics = new Float32Array(communities.length * 5);
  communities.forEach((c, i) => { analytics[i * 5 + 2] = c; });
  return buildNodeColumns(ids.map((id) => node(id, `n${id}`, { domain: 'd' })), {
    indexMap: new Map(ids.map((id, i) => [String(id), i])), analytics,
  });
}

describe('followGroups', () => {
  const before = table([5, 5, 5, 5, 9, 9, 9, 0]);

  it('follows a group whose id now names another group', () => {
    expect(followGroups(before, table([9, 9, 9, 9, 5, 5, 5, 0]), 'community', ['5'])).toEqual(['9']);
    // both picked and swapped: the same two groups, so nothing to change
    expect(followGroups(before, table([9, 9, 9, 9, 5, 5, 5, 0]), 'community', ['5', '9'])).toEqual(['5', '9']);
  });

  it('keeps the same array while the groups keep their ids, small changes included', () => {
    const picked = ['5'];
    expect(followGroups(before, table([5, 5, 5, 0, 9, 9, 9, 5]), 'community', picked)).toBe(picked);
  });

  it('drops a group that no longer exists, even though its id does', () => {
    expect(followGroups(before, table([1, 2, 3, 4, 5, 5, 5, 5]), 'community', ['5'])).toEqual([]);
  });

  it('matches on node ids, not rows, and ignores nodes only one table has', () => {
    const next = table([5, 5, 5, 7, 7, 7, 7, 7, 7, 7], [5, 6, 7, 4, 3, 2, 1, 100, 101, 102]);
    expect(followGroups(before, next, 'community', ['5'])).toEqual(['7']);
  });

  it('leaves columns alone whose values mean the same thing in every run', () => {
    const picked = ['d'];
    expect(followGroups(before, table([1, 1, 1, 1, 1, 1, 1, 1]), 'domain', picked)).toBe(picked);
  });
});
