import { describe, it, expect, vi } from 'vitest';
import {
  HighlightMask,
  HIGHLIGHT_SELECTED,
  HIGHLIGHT_HOVERED,
  HIGHLIGHT_SEARCH_HIT,
  HIGHLIGHT_FILTERED_OUT,
  HIGHLIGHT_FOCUS_NEIGHBOUR,
  HIGHLIGHT_PATH,
  HIGHLIGHT_RECEDED,
  highlightLevel,
} from '../highlightMask';

const mapOf = (ids: string[]) => new Map(ids.map((id, i) => [id, i]));

function maskWith(ids: string[]) {
  let map: ReadonlyMap<string, number> = mapOf(ids);
  const mask = new HighlightMask(() => map);
  return { mask, setMap: (m: ReadonlyMap<string, number>) => { map = m; } };
}

describe('HighlightMask (ADR-2183)', () => {
  it('sizes from the index map and starts all-normal', () => {
    const { mask } = maskWith(['a', 'b', 'c']);
    expect(Array.from(mask.getMask())).toEqual([0, 0, 0]);
    expect(highlightLevel(mask.bitsFor('a'))).toBe(1);
  });

  it('D1/D2: two filter predicates and a selection combine into the expected mask', () => {
    const { mask } = maskWith(['a', 'b', 'c', 'd']);
    mask.setFilter('maturity', ['a', 'b', 'c']);          // include-set: d greyed
    mask.setFilter('timeline', ['b'], 'exclude');          // b greyed
    mask.setEmphasis('selection', HIGHLIGHT_SELECTED, ['c']);
    const m = mask.getMask();
    // while something is selected the rest also recedes
    expect(m[0]).toBe(HIGHLIGHT_RECEDED);
    expect(m[1]).toBe(HIGHLIGHT_FILTERED_OUT | HIGHLIGHT_RECEDED);
    expect(m[2]).toBe(HIGHLIGHT_SELECTED);
    expect(m[3]).toBe(HIGHLIGHT_FILTERED_OUT | HIGHLIGHT_RECEDED);
    expect(Array.from(m, highlightLevel)).toEqual([0, 0, 2, 0]);
    expect(mask.presentFlags).toBe(HIGHLIGHT_FILTERED_OUT | HIGHLIGHT_SELECTED | HIGHLIGHT_RECEDED);
    mask.clearSource('selection');
    expect(Array.from(mask.getMask())).toEqual([0, HIGHLIGHT_FILTERED_OUT, 0, HIGHLIGHT_FILTERED_OUT]);
  });

  it('writers do not clobber each other; clearing one source restores only its effect', () => {
    const { mask } = maskWith(['a', 'b']);
    mask.setFilter('w1', ['a']);
    mask.setFilter('w2', ['b']);
    expect(Array.from(mask.getMask())).toEqual([HIGHLIGHT_FILTERED_OUT, HIGHLIGHT_FILTERED_OUT]);
    mask.setFilter('w1', null);
    expect(Array.from(mask.getMask())).toEqual([HIGHLIGHT_FILTERED_OUT, 0]);
    mask.setEmphasis('hover', HIGHLIGHT_HOVERED, ['b']);
    mask.setEmphasis('search', HIGHLIGHT_SEARCH_HIT, ['b']);
    mask.setEmphasis('focus', HIGHLIGHT_FOCUS_NEIGHBOUR, ['a']);
    expect(mask.bitsFor('b')).toBe(HIGHLIGHT_HOVERED | HIGHLIGHT_SEARCH_HIT);
    expect(mask.bitsFor('a')).toBe(HIGHLIGHT_FILTERED_OUT | HIGHLIGHT_FOCUS_NEIGHBOUR);
    expect(highlightLevel(mask.bitsFor('a'))).toBe(0); // greyed neighbour stays greyed
    mask.clearAll();
    expect(Array.from(mask.getMask())).toEqual([0, 0]);
  });

  it('version is monotonic and bumps once per batch', () => {
    const { mask } = maskWith(['a', 'b']);
    mask.getMask();
    const listener = vi.fn();
    mask.subscribe(listener);
    const v0 = mask.version;
    mask.batch(() => {
      mask.setFilter('w1', ['a']);
      mask.setEmphasis('sel', HIGHLIGHT_SELECTED, ['a']);
    });
    expect(mask.version).toBe(v0 + 1);
    expect(listener).toHaveBeenCalledTimes(1);
    mask.setFilter('w1', null);
    expect(mask.version).toBe(v0 + 2);
  });

  it('a new index map (graph reload) recomposes sources by id', () => {
    const { mask, setMap } = maskWith(['a', 'b']);
    mask.setEmphasis('sel', HIGHLIGHT_SELECTED, ['b']);
    expect(Array.from(mask.getMask())).toEqual([HIGHLIGHT_RECEDED, HIGHLIGHT_SELECTED]);
    setMap(new Map([['b', 0], ['x', 1], ['a', 2]]));
    expect(Array.from(mask.getMask())).toEqual([HIGHLIGHT_SELECTED, HIGHLIGHT_RECEDED, HIGHLIGHT_RECEDED]);
    expect(mask.size).toBe(3);
  });

  it('D4: an id the server withheld has no slot and is ignored', () => {
    const { mask } = maskWith(['a']);
    mask.setEmphasis('search', HIGHLIGHT_SEARCH_HIT, ['private-node']);
    expect(mask.bitsFor('private-node')).toBe(0);
    expect(Array.from(mask.getMask())).toEqual([0]);
  });

  it('resize(n) forces the slot count', () => {
    const { mask } = maskWith(['a']);
    mask.getMask();
    mask.resize(4);
    expect(mask.size).toBe(4);
  });
});

describe('a selection makes the rest recede', () => {
  const ids = ['a', 'b', 'c', 'd'];
  const make = () => new HighlightMask(() => new Map(ids.map((id, i) => [id, i])));
  const levels = (m: HighlightMask) => ids.map((id) => highlightLevel(m.bitsFor(id)));

  it('greys every node that is not selected, a neighbour, hovered or a search hit, and only while something is selected', () => {
    const m = make();
    m.setEmphasis('n', HIGHLIGHT_FOCUS_NEIGHBOUR, ['b']);
    expect(levels(m)).toEqual([1, 2, 1, 1]);
    m.setEmphasis('s', HIGHLIGHT_SELECTED, ['a']);
    expect(levels(m)).toEqual([2, 2, 0, 0]);
    m.setEmphasis('h', HIGHLIGHT_HOVERED, ['c']);
    expect(levels(m)).toEqual([2, 2, 2, 0]);
    m.clearSource('s');
    expect(levels(m)).toEqual([1, 2, 2, 1]);
  });

  it('is not a filter: a receding node never counts as filtered out', () => {
    const m = make();
    m.setEmphasis('s', HIGHLIGHT_SELECTED, ['a']);
    expect(m.bitsFor('d') & HIGHLIGHT_FILTERED_OUT).toBe(0);
    m.setFilter('f', ['a', 'c'], 'include');
    m.setEmphasis('n', HIGHLIGHT_FOCUS_NEIGHBOUR, ['b']);
    expect(levels(m)).toEqual([2, 0, 0, 0]); // a filtered-out neighbour stays grey
  });

  it('a selected id that is not on the graph greys nothing', () => {
    const m = make();
    m.setEmphasis('s', HIGHLIGHT_SELECTED, ['gone']);
    expect(levels(m)).toEqual([1, 1, 1, 1]);
  });

  it('leaves a shown path lit while everything else recedes, and no two flags share a bit', () => {
    const m = make();
    m.setEmphasis('s', HIGHLIGHT_SELECTED, ['a']);
    m.setEmphasis('p', HIGHLIGHT_PATH, ['a', 'c']);
    expect(levels(m)).toEqual([2, 0, 2, 0]);
    const flags = [HIGHLIGHT_SELECTED, HIGHLIGHT_HOVERED, HIGHLIGHT_SEARCH_HIT, HIGHLIGHT_FILTERED_OUT, HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_PATH, HIGHLIGHT_RECEDED];
    expect(new Set(flags).size).toBe(flags.length);
  });
});
