/** ADR-2243: which links count towards the density of the lines the user is reading. */
import { describe, it, expect, afterEach } from 'vitest';
import { litEdges } from '../OverviewLayer';
import type { OverviewEdgeData } from '../OverviewEdgeLines';
import { highlightMask, HIGHLIGHT_SELECTED } from '../../state/highlightMask';
import { sharedNodeIndexResolver } from '../../state/nodeIndex';
import { relationVisibility } from '../../state/relationVisibility';

const data: OverviewEdgeData = { count: 3, src: [0, 1, 2], tgt: [1, 2, 3], typeIdx: [0, 1, 0], types: ['a', 'b'] };
const lit = () => { const f = litEdges(data); return f ? [0, 1, 2].filter(f) : 'all'; };

describe('litEdges', () => {
  afterEach(() => { highlightMask.clearAll(); relationVisibility.restoreAll(); highlightMask.setIndexResolver(sharedNodeIndexResolver); });

  it('all, until something is greyed out', () => {
    const index = new Map(['0', '1', '2', '3'].map((id, i): [string, number] => [id, i]));
    highlightMask.setIndexResolver(() => index);
    expect(lit()).toBe('all');
    highlightMask.setFilter('f', ['0', '1', '2'], 'include');
    expect(lit()).toEqual([0, 1]);
    relationVisibility.toggle('b');
    expect(lit()).toEqual([0]);
    highlightMask.clearAll();
    expect(lit()).toEqual([0, 2]);
    relationVisibility.restoreAll();
    highlightMask.setEmphasis('s', HIGHLIGHT_SELECTED, ['3']);
    expect(lit()).toEqual([]);
  });
});
