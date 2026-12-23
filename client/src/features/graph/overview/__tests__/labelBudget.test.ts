import { describe, it, expect } from 'vitest';
import {
  selectLabels, rankByPriority, labelPriorities, createLabelSelection, CollisionGrid, glyphCapacityFor,
  TIER_SELECTION, TIER_OVERVIEW, TIER_DYNAMIC, type LabelBox, type LabelFrame,
} from '../labelBudget';
import { HIGHLIGHT_SELECTED, HIGHLIGHT_SEARCH_HIT, HIGHLIGHT_FILTERED_OUT, HIGHLIGHT_FOCUS_NEIGHBOUR } from '../../state/highlightMask';
import { DEFAULT_GRAPH_VIEW } from '../../../../api/settings/defaults';

function frame(n: number, opts: Partial<LabelFrame> & { priority: number[] }): LabelFrame {
  const priority = opts.priority;
  // spread on a grid so nothing collides unless a test puts nodes together
  const sx = opts.sx ?? Array.from({ length: n }, (_, i) => (i % 20) * 100 + 5);
  const sy = opts.sy ?? Array.from({ length: n }, (_, i) => Math.floor(i / 20) * 40 + 5);
  return {
    count: n, priority, order: rankByPriority(priority, n),
    bits: opts.bits ?? new Uint8Array(n), sx, sy,
    onScreen: opts.onScreen ?? new Uint8Array(n).fill(1),
    viewWidth: 2000, viewHeight: 2000, cellW: 100, cellH: 20,
  };
}

const run = (f: LabelFrame, b = { budget: 3, dynamicBudget: 2, selectedBudget: 2 }) => {
  const out = createLabelSelection(b.budget + b.dynamicBudget + b.selectedBudget + 2);
  selectLabels(f, b, new CollisionGrid(), new Uint8Array(f.count), out);
  return Array.from({ length: out.count }, (_, k) => [out.nodes[k], out.tiers[k]]);
};

describe('label budget (ADR-2186)', () => {
  it('defaults are the three tiers 40 / 40 / 100', () => {
    expect(DEFAULT_GRAPH_VIEW.labels).toMatchObject({ budget: 40, dynamicBudget: 40, selectedBudget: 100 });
    expect(glyphCapacityFor(DEFAULT_GRAPH_VIEW.labels)).toBeLessThan(32768);
  });

  it('ranks by priority, not position, and respects the budgets', () => {
    const p = Array.from({ length: 10 }, (_, i) => i); // node 9 most important
    const sel = run(frame(10, { priority: p }));
    expect(sel).toEqual([[9, TIER_OVERVIEW], [8, TIER_OVERVIEW], [7, TIER_OVERVIEW], [6, TIER_DYNAMIC], [5, TIER_DYNAMIC]]);
  });

  it('overview tier is global: off-screen top nodes leave room for the dynamic tier', () => {
    const p = Array.from({ length: 10 }, (_, i) => i);
    const onScreen = new Uint8Array(10).fill(1); onScreen[9] = 0; onScreen[8] = 0;
    const sel = run(frame(10, { priority: p, onScreen }));
    expect(sel).toEqual([[7, TIER_OVERVIEW], [6, TIER_DYNAMIC], [5, TIER_DYNAMIC]]);
  });

  it('selected nodes and search hits are always labelled; greyed nodes never are', () => {
    const p = Array.from({ length: 10 }, (_, i) => i);
    const bits = new Uint8Array(10);
    bits[0] = HIGHLIGHT_SELECTED;
    bits[1] = HIGHLIGHT_SEARCH_HIT;
    bits[9] = HIGHLIGHT_FILTERED_OUT;
    bits[8] = HIGHLIGHT_SEARCH_HIT | HIGHLIGHT_FILTERED_OUT; // greyed search hit: no label
    const sel = run(frame(10, { priority: p, bits }));
    expect(sel.slice(0, 2)).toEqual([[0, TIER_SELECTION], [1, TIER_SELECTION]]);
    const ids = sel.map(([i]) => i);
    expect(ids).not.toContain(9);
    expect(ids).not.toContain(8);
    expect(ids.slice(2, 5)).toEqual([7, 6, 5]);
  });

  it('a greyed but selected node is still labelled (selection wins)', () => {
    const bits = new Uint8Array(3); bits[0] = HIGHLIGHT_SELECTED | HIGHLIGHT_FILTERED_OUT;
    expect(run(frame(3, { priority: [0, 1, 2], bits }))[0]).toEqual([0, TIER_SELECTION]);
  });

  it('focus neighbours fill the selection tier by priority, within selectedBudget', () => {
    const bits = new Uint8Array(6).fill(HIGHLIGHT_FOCUS_NEIGHBOUR);
    const sel = run(frame(6, { priority: [0, 1, 2, 3, 4, 5], bits }), { budget: 0, dynamicBudget: 0, selectedBudget: 2 });
    expect(sel).toEqual([[5, TIER_SELECTION], [4, TIER_SELECTION]]);
  });

  describe('labels that could not be read (ADR-2243)', () => {
    const box = (i: number, out: LabelBox) => { const x = [30, 500, 900][i]; out.x0 = x - 50; out.x1 = x + 50; out.y0 = 90; out.y1 = 110; };
    const make = (extra: Partial<LabelFrame>) => frame(3, { priority: [3, 2, 1], sx: [30, 500, 900], sy: [100, 100, 100], ...extra });

    it('a label cut by the edge of the view gives its place to the next', () => {
      const f = { ...make({}), boxOf: box };
      expect(run(f, { budget: 2, dynamicBudget: 1, selectedBudget: 0 }).map(([i]) => i)).toEqual([1, 2]);
    });

    it('no neighbour is labelled across the ring of the selected node', () => {
      const bits = new Uint8Array([HIGHLIGHT_SELECTED, HIGHLIGHT_FOCUS_NEIGHBOUR]);
      // the selected node's own label is far above it; the neighbour's falls on the node
      const boxOf = (i: number, out: LabelBox) => { out.x0 = 480; out.x1 = 520; out.y0 = i ? 495 : 300; out.y1 = out.y0 + 10; };
      const f = { ...frame(2, { priority: [1, 2], bits, sx: [500, 500], sy: [500, 510] }), boxOf };
      expect(run(f).map(([i]) => i)).toEqual([0, 1]);
      expect(run({ ...f, focalPx: 20 }).map(([i]) => i)).toEqual([0]);
    });

    it('nothing is labelled under a panel, except the selected node', () => {
      const covered = [{ x0: 400, y0: 0, x1: 600, y1: 400 }, { x0: -900, y0: 0, x1: -10, y1: 2000 }];
      const f = { ...make({}), boxOf: box, covered };
      expect(run(f).map(([i]) => i)).toEqual([2]);
      const bits = new Uint8Array(3); bits[1] = HIGHLIGHT_SELECTED;
      expect(run({ ...f, bits })[0]).toEqual([1, TIER_SELECTION]);
    });
  });

  it('removes screen-space collisions: the lower-priority label in a taken cell is skipped', () => {
    const sx = [10, 12, 500];
    const sy = [10, 11, 10];
    const sel = run(frame(3, { priority: [5, 4, 1], sx, sy }), { budget: 3, dynamicBudget: 0, selectedBudget: 0 });
    expect(sel.map(([i]) => i)).toEqual([0, 2]);
  });

  it('priority is centrality when present, else degree', () => {
    const out = new Float32Array(3);
    const ri = [0, 1, 2];
    const deg = (i: number) => [3, 1, 2][i];
    expect(labelPriorities(ri, 3, deg, null, out)).toBe('degree');
    expect(Array.from(out)).toEqual([3, 1, 2]);
    const analytics = new Float32Array(15);
    analytics[1 * 5 + 3] = 0.5;
    expect(labelPriorities(ri, 3, deg, analytics, out)).toBe('centrality');
    expect(Array.from(out)).toEqual([0, 0.5, 0]);
  });

  it('no two non-forced labels have intersecting boxes, whatever their width', () => {
    const n = 400;
    let seed = 7;
    const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    const sx = Array.from({ length: n }, () => rnd() * 1600);
    const sy = Array.from({ length: n }, () => rnd() * 900);
    const half = Array.from({ length: n }, () => 10 + rnd() * 90);
    const boxOf = (i: number, out: LabelBox) => {
      out.x0 = sx[i] - half[i]; out.x1 = sx[i] + half[i]; out.y0 = sy[i] - 16; out.y1 = sy[i];
    };
    const bits = new Uint8Array(n);
    for (let i = 0; i < 40; i++) bits[i * 3] = HIGHLIGHT_SEARCH_HIT; // hits are not forced
    bits[1] = HIGHLIGHT_SELECTED;
    const f = { ...frame(n, { priority: Array.from({ length: n }, rnd), sx, sy, bits }), boxOf, cellW: 13, cellH: 6.5 };
    const sel = run(f, { budget: 60, dynamicBudget: 60, selectedBudget: 60 });
    expect(sel.length).toBeGreaterThan(40);
    const boxes = sel.map(([i]) => { const b = { x0: 0, y0: 0, x1: 0, y1: 0 }; boxOf(i, b); return b; });
    for (let a = 0; a < boxes.length; a++) for (let b = a + 1; b < boxes.length; b++) {
      const p = boxes[a], q = boxes[b];
      expect(p.x0 < q.x1 && q.x0 < p.x1 && p.y0 < q.y1 && q.y0 < p.y1, `labels ${sel[a][0]} and ${sel[b][0]}`).toBe(false);
    }
  });

  it('community names come before node titles, and move a line rather than overlap or vanish', () => {
    const at = [[300, 300], [310, 305], [900, 300]];
    const nameBox = (j: number, shift: number, out: LabelBox) => {
      out.x0 = at[j][0] - 60; out.x1 = at[j][0] + 60; out.y1 = at[j][1] - shift * 13; out.y0 = out.y1 - 18;
    };
    const f: LabelFrame = {
      ...frame(3, { priority: [3, 2, 1], sx: [300, 900, 1500], sy: [295, 296, 300] }), cellW: 13, cellH: 6.5,
      boxOf: (i, out) => { out.x0 = [260, 860, 1460][i]; out.x1 = out.x0 + 80; out.y1 = 296; out.y0 = 282; },
      names: { count: 3, boxOf: nameBox },
    };
    const out = createLabelSelection(8);
    selectLabels(f, { budget: 3, dynamicBudget: 0, selectedBudget: 0 }, new CollisionGrid(), new Uint8Array(3), out);
    expect(Array.from(out.names.subarray(0, out.nameCount))).toEqual([0, 1, 2]);
    expect(out.nameShiftEm[0]).toBe(0);
    expect(out.nameShiftEm[1]).not.toBe(0);
    // titles under a name give way
    expect(Array.from(out.nodes.subarray(0, out.count))).toEqual([2]);
  });
});
