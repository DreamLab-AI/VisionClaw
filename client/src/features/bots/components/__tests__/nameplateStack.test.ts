/** The stack as the nameplates use it: reported one frame, read the next, clear of the reserved block. */
import { afterEach, describe, expect, it } from 'vitest';
import {
  reserveFocusLabel, reserveLabel, reserveLabelsBegin, reserveLabelsEnd, tickNameplateStack, NAMEPLATE_GAP_PX,
} from '../../nameplateTier';

afterEach(() => reserveFocusLabel(null));

describe('tickNameplateStack', () => {
  it('raises a plate over the block reserved for the selected node', () => {
    reserveFocusLabel({ left: 0, right: 200, top: 100, bottom: 200 });
    const box = { id: 1, x: 100, y: 180, width: 60 };
    tickNameplateStack(1001, 1, box);
    expect(tickNameplateStack(1002, 1, box)).toBe(180 - (100 + NAMEPLATE_GAP_PX));
    reserveFocusLabel(null);
    tickNameplateStack(1003, 1, box);
    expect(tickNameplateStack(1004, 1, box)).toBe(0);
  });

  const label = (...boxes: [number, number, number, number][]) => {
    reserveLabelsBegin();
    for (const b of boxes) reserveLabel(...b);
    reserveLabelsEnd();
  };

  it('raises a plate over a label, holds it between two layouts, and stays put when it would have to go far', () => {
    const box = { id: 9, x: 100, y: 180, width: 60 };
    let f = 2000;
    const next = () => tickNameplateStack(++f, 9, box);
    next();
    label([50, 150, 150, 170]);
    const lift = next();
    expect(lift).toBe(180 - NAMEPLATE_GAP_PX - 150 + 0.5);
    box.y = 230; // the camera moved; the labels are laid out again only later
    next();
    expect(next()).toBe(lift);
    label([50, 150, 150, 170]);
    expect(next()).toBe(0);
    label([50, 40, 150, 230]);
    expect(next()).toBe(0);
    label();
  });

  it('does not come down again for a label that only just makes room', () => {
    const box = { id: 9, x: 100, y: 180, width: 60 };
    let f = 3000;
    const next = () => tickNameplateStack(++f, 9, box);
    next();
    label([50, 150, 150, 170]);
    const lift = next();
    label([50, 150, 150, 154]); // clear of the plate's own place, by 2 px
    expect(next()).toBe(lift);
    label([50, 150, 150, 151]);
    expect(next()).toBe(0);
    label([50, 150, 150, 154]); // and it does not go up for one that is clear
    expect(next()).toBe(0);
    label();
    expect(next()).toBe(0);
  });

  it('ends for any place of plate and label', () => {
    let f = 4000;
    for (let i = 0; i < 2000; i++) {
      const y = 100 + i * 0.137;
      reserveLabelsBegin();
      reserveLabel(50, y - 30.1, 150, y - 9.7);
      reserveLabelsEnd();
      const box = { id: 9, x: 100, y, width: 60 };
      tickNameplateStack(++f, 9, box);
      tickNameplateStack(++f, 9, box);
    }
    label();
  });
});
