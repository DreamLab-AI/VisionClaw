import { describe, it, expect } from 'vitest';
import { planHalo } from '../haloPlan';
import { HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_HOVERED, HIGHLIGHT_SELECTED } from '../../state/highlightMask';

const pop = (...ids: number[]) => ({ renderIndex: Int32Array.from(ids), count: ids.length });
const sprites = pop(0, 1, 2);
const ontology = pop(3, 4);
const plan = (bits: Record<number, number>, glow = true) => {
  const mask = new Uint8Array(5);
  let present = 0;
  for (const [i, b] of Object.entries(bits)) { mask[Number(i)] = b; present |= b; }
  return planHalo(sprites, [ontology], mask, present, glow);
};

describe('planHalo', () => {
  it('is empty while nothing is emphasised', () => expect(plan({})).toEqual([]));

  it('glows the selected node and its neighbours', () => {
    expect(plan({ 0: HIGHLIGHT_SELECTED, 2: HIGHLIGHT_FOCUS_NEIGHBOUR })).toEqual([{ index: 0, sprite: 0 }, { index: 2, sprite: 2 }]);
  });

  it('keeps the ring, and only the ring, with the glow switched off', () => {
    expect(plan({ 0: HIGHLIGHT_SELECTED, 1: HIGHLIGHT_HOVERED, 2: HIGHLIGHT_FOCUS_NEIGHBOUR }, false))
      .toEqual([{ index: 0, sprite: -1 }, { index: 1, sprite: -1 }]);
  });

  it('rings a selected or hovered node that is drawn as a gem', () => {
    expect(plan({ 1: HIGHLIGHT_FOCUS_NEIGHBOUR, 3: HIGHLIGHT_SELECTED, 4: HIGHLIGHT_HOVERED }))
      .toEqual([{ index: 1, sprite: 1 }, { index: 3, sprite: -1 }, { index: 4, sprite: -1 }]);
  });

  it('rings nothing that no population draws', () => {
    const mask = Uint8Array.from([0, 0, 0, HIGHLIGHT_SELECTED, 0]);
    expect(planHalo(sprites, [], mask, HIGHLIGHT_SELECTED, true)).toEqual([]);
  });
});
