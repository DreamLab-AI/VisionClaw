import { describe, it, expect, beforeEach } from 'vitest';
import * as THREE from 'three';
import {
  assignSlots, clusterColours, communityColours, countGroups, GroupColours, GROUP_NONE, GROUP_OTHER, GROUP_PALETTE,
} from '../groupColours';
import { NodeEncoding } from '../nodeEncoding';
import { createSchemeLegend } from '../../explore/columnEncoder';
import { buildNodeColumns } from '../../explore/tableSchema';
import { stableIdsOf, type CommunityLabelsResponse } from '../../utils/communityLabels';
import type { Node as GraphNode } from '../../managers/graphDataManager';

// --- Colour science for the palette check: Machado 2009 simulation, CIEDE2000 ---
type V3 = [number, number, number];
const VISION: Record<string, V3[]> = {
  normal: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
  protan: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
  deutan: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]],
};
/** Linear RGB (three converts from sRGB on set). */
const linear = (hex: string): V3 => new THREE.Color(hex).toArray() as V3;
const apply = (m: V3[], c: V3): V3 => m.map((r) => Math.min(1, Math.max(0, r[0] * c[0] + r[1] * c[1] + r[2] * c[2]))) as V3;
function lab([r, g, b]: V3): V3 {
  const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : (t * 24389 / 27 + 16) / 116);
  const x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
  const y = f(0.2126729 * r + 0.7151522 * g + 0.072175 * b);
  const z = f((0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
const rad = Math.PI / 180;
function deltaE2000(p: V3, q: V3): number {
  const [L1, a1, b1] = p, [L2, a2, b2] = q;
  const cb = (Math.hypot(a1, b1) + Math.hypot(a2, b2)) / 2;
  const g = 0.5 * (1 - Math.sqrt(cb ** 7 / (cb ** 7 + 25 ** 7)));
  const x1 = a1 * (1 + g), x2 = a2 * (1 + g);
  const c1 = Math.hypot(x1, b1), c2 = Math.hypot(x2, b2);
  const hue = (y: number, x: number) => ((Math.atan2(y, x) / rad) + 360) % 360;
  const h1 = hue(b1, x1), h2 = hue(b2, x2);
  let dh = h2 - h1;
  if (dh > 180) dh -= 360; else if (dh < -180) dh += 360;
  const dH = 2 * Math.sqrt(c1 * c2) * Math.sin((dh / 2) * rad);
  const Lm = (L1 + L2) / 2, Cm = (c1 + c2) / 2;
  const hm = (h1 + h2) / 2 + (Math.abs(h1 - h2) > 180 ? 180 : 0);
  const T = 1 - 0.17 * Math.cos((hm - 30) * rad) + 0.24 * Math.cos(2 * hm * rad)
    + 0.32 * Math.cos((3 * hm + 6) * rad) - 0.2 * Math.cos((4 * hm - 63) * rad);
  const sl = 1 + (0.015 * (Lm - 50) ** 2) / Math.sqrt(20 + (Lm - 50) ** 2);
  const sc = 1 + 0.045 * Cm, sh = 1 + 0.015 * Cm * T;
  const rt = -2 * Math.sqrt(Cm ** 7 / (Cm ** 7 + 25 ** 7)) * Math.sin(60 * Math.exp(-(((hm - 275) / 25) ** 2)) * rad);
  const u = (L2 - L1) / sl, v = (c2 - c1) / sc, w = dH / sh;
  return Math.sqrt(u * u + v * v + w * w + rt * v * w);
}
const luminance = (hex: string) => { const [r, g, b] = linear(hex); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
const contrast = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

describe('group palette', () => {
  it('CIEDE2000 matches a published reference pair (Sharma 2005, pair 1)', () => {
    expect(deltaE2000([50, 2.6772, -79.7751], [50, 0, -82.7485])).toBeCloseTo(2.0425, 3);
  });

  it.each(Object.keys(VISION))('every pair, and the grey, stays apart in %s vision', (vision) => {
    const colours = [...GROUP_PALETTE, GROUP_OTHER];
    const labs = colours.map((c) => lab(apply(VISION[vision], linear(c))));
    for (let i = 0; i < labs.length; i++) for (let j = i + 1; j < labs.length; j++) {
      expect(deltaE2000(labs[i], labs[j]), `${colours[i]} / ${colours[j]}`).toBeGreaterThanOrEqual(12);
    }
  });

  it('reads on the scene backdrop: at least 3:1 on #000033', () => {
    expect(GROUP_PALETTE.length).toBeGreaterThanOrEqual(10);
    expect(GROUP_PALETTE.length).toBeLessThanOrEqual(12);
    for (const c of [...GROUP_PALETTE, GROUP_OTHER, GROUP_NONE]) expect(contrast(c, '#000033'), c).toBeGreaterThanOrEqual(3);
    // names are text: 4.5:1
    const g = new GroupColours();
    g.setCounts(new Map(GROUP_PALETTE.map((_, i) => [i + 1, 1])));
    for (let id = 1; id <= 13; id++) expect(contrast(g.nameCss(id), '#000033')).toBeGreaterThanOrEqual(4.5);
  });
});

describe('group colour rule', () => {
  it('the largest groups take the palette in order; the rest share the grey', () => {
    const g = new GroupColours();
    g.setCounts(new Map(Array.from({ length: 20 }, (_, i) => [100 + i, 50 - i])));
    expect(Array.from({ length: 12 }, (_, i) => g.css(100 + i))).toEqual([...GROUP_PALETTE]);
    expect(g.css(112)).toBe(GROUP_OTHER);
    expect(g.isNamed(112)).toBe(false);
    expect(g.css(0)).toBe(GROUP_NONE);
  });

  it('a group keeps its colour while sizes shift, and across a new run that renumbers it', () => {
    const g = new GroupColours();
    g.setCounts(new Map([[1, 30], [2, 20]]));
    const [one, two] = [g.css(1), g.css(2)];
    const v = g.version;
    g.setStableIds(new Map([[1, 901], [2, 902]])); // names arrive: nothing repaints
    expect([g.css(1), g.css(2), g.version]).toEqual([one, two, v]);
    g.setCounts(new Map([[1, 20], [2, 30]]));
    expect([g.css(1), g.css(2), g.version]).toEqual([one, two, v]);
    // the next run calls community 901 "7" and 902 "1"
    g.setCounts(new Map([[7, 20], [1, 30]]));
    g.setStableIds(new Map([[7, 901], [1, 902]]));
    expect(g.css(1)).toBe(two);
  });

  it('assignSlots gives a newcomer the free slot', () => {
    const slots = assignSlots(new Map([[1, 9], [3, 8], [2, 7]]), String, new Map([['1', 0], ['2', 1]]));
    expect([slots.get(1), slots.get(2), slots.get(3)]).toEqual([0, 1, 2]);
  });
});

describe('one colour for nodes, hulls, names and legend', () => {
  beforeEach(() => { communityColours.clear(); clusterColours.clear(); });

  it('agree when stableId differs from community_id', () => {
    // 14 communities: wire ids 1..14, stable ids 1000 + 7·id; sizes fall with the id
    const nodes: GraphNode[] = [];
    const community: number[] = [];
    for (let c = 1; c <= 14; c++) for (let k = 0; k < 20 - c; k++) {
      community.push(c);
      nodes.push({ id: String(nodes.length + 1), label: 'n', metadata: {} } as unknown as GraphNode);
    }
    const analytics = new Float32Array(nodes.length * 5);
    community.forEach((c, i) => { analytics[i * 5 + 2] = c; });
    const indexMap = new Map(nodes.map((n, i) => [String(n.id), i]));
    const labels = {
      generation: 1,
      communities: Array.from({ length: 14 }, (_, i) => ({ communityId: i + 1, stableId: 1000 + 7 * (i + 1) })),
    } as unknown as CommunityLabelsResponse;
    communityColours.setCounts(countGroups(analytics, 5, 2));
    communityColours.setStableIds(stableIdsOf(labels));

    const enc = new NodeEncoding(() => indexMap);
    enc.encodeAll(nodes, { connectionCountMap: new Map(), colorScheme: 'community', analytics });
    const nodeColour = (c: number) => {
      const i = community.indexOf(c) * 3;
      return `#${new THREE.Color(enc.colors[i], enc.colors[i + 1], enc.colors[i + 2]).getHexString()}`;
    };
    const legend = createSchemeLegend(buildNodeColumns(nodes, { indexMap, analytics }), 'community')[0];
    if (legend.kind !== 'categorical') throw new Error('expected swatches');
    expect(legend.swatches).toHaveLength(12);
    for (const s of legend.swatches) {
      expect(nodeColour(Number(s.value))).toBe(s.color);
      expect(communityColours.css(Number(s.value))).toBe(s.color); // hulls and names ask this
    }
    // past the palette: the grey of the "Other" row, counted there
    expect(nodeColour(13)).toBe(legend.otherColor);
    expect(legend.other).toBe(7 + 6);
  });
});
