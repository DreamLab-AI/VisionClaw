import { describe, it, expect, beforeEach } from 'vitest';
import * as THREE from 'three';
import {
  assignSlots, clusterColours, communityColours, countGroups, GroupColours, GROUP_NONE, GROUP_OTHER, GROUP_PALETTE,
} from '../groupColours';
import { NodeEncoding } from '../nodeEncoding';
import { createSchemeLegend } from '../../explore/columnEncoder';
import { buildNodeColumns } from '../../explore/tableSchema';
import { stableIdsOf, type CommunityLabelsResponse } from '../../utils/communityLabels';
import { VISION, apply, contrast, deltaE2000, lab, linear } from './colourScience';
import type { Node as GraphNode } from '../../managers/graphDataManager';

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
    // names are text: 9.5:1, and still the colour of their group
    const g = new GroupColours();
    g.setCounts(new Map(GROUP_PALETTE.map((_, i) => [i + 1, 1])));
    for (let id = 1; id <= 13; id++) expect(contrast(g.nameCss(id), '#000033')).toBeGreaterThanOrEqual(9.5);
    expect(g.nameCss(1)).toBe(GROUP_PALETTE[0]); // light enough as it is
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
