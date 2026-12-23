import { describe, it, expect, afterEach } from 'vitest';
import { buildEdgePlan, createEdgeFrameBuffers, fillEdgeFrame, fillHighlightFrame, relationCounts, type EdgePlanInputs } from '../../hooks/edgeBufferPlan';
import { fillDimmed } from '../../overview/OverviewEdgeLines';
import { buildEdgeAdjacency, createTubeSelectScratch, selectTubeEdges } from '../../overview/tubeSelect';
import { relationVisibility } from '../relationVisibility';

// four nodes on a line, five edges of three types (one with none)
const ids = ['a', 'b', 'c', 'd'];
const edges = [
  { source: 'a', target: 'b', edgeType: 'hierarchical' },
  { source: 'b', target: 'c', edgeType: 'bridge' },
  { source: 'c', target: 'd', edgeType: 'Hierarchical' },
  { source: 'a', target: 'c' },
  { source: 'a', target: 'd', edgeType: 'hierarchical' },
];
const plan = buildEdgePlan({
  nodes: ids.map((id) => ({ id })), edges, nodeIdToIndexMap: new Map(ids.map((id, i) => [id, i])),
  connectionCountMap: new Map(), perNodeVisualModeMap: new Map(), hierarchyMap: new Map(),
  graphMode: 'knowledge_graph', visibleNodeIds: new Set(ids), graphTypeVisuals: undefined, nodeSize: 1,
} as unknown as EdgePlanInputs, () => 1);
const positions = Float32Array.from(ids.flatMap((_, i) => [i * 10, 0, 0]));
const HIERARCHICAL = [0, 2, 4];

describe('relation toggles', () => {
  afterEach(() => { for (const t of plan.types) if (relationVisibility.isDimmed(t)) relationVisibility.toggle(t); });

  it('lists the types on the graph with their counts', () => {
    expect(relationCounts(plan)).toEqual([
      { type: 'hierarchical', count: 3 }, { type: 'bridge', count: 1 }, { type: 'untyped', count: 1 },
    ]);
  });

  it('changes only the matching edges in the overview layer', () => {
    const data = { count: plan.count, src: plan.srcIdx, tgt: plan.tgtIdx, typeIdx: plan.typeIdx, types: plan.types };
    const out = new Float32Array(5);
    fillDimmed(data, 5, out);
    expect([...out]).toEqual([0, 0, 0, 0, 0]);
    relationVisibility.toggle('hierarchical');
    fillDimmed(data, 5, out);
    expect([...out]).toEqual([1, 0, 1, 0, 1]);
    fillDimmed({ ...data, pick: [4, 1] }, 2, out); // truncated draw set
    expect([out[0], out[1]]).toEqual([1, 0]);
    relationVisibility.toggle('hierarchical');
    fillDimmed(data, 5, out);
    expect([...out]).toEqual([0, 0, 0, 0, 0]);
  });

  it('changes only the matching tubes: same endpoints, darker colour, no subset slot, no highlight', () => {
    const before = createEdgeFrameBuffers(), after = createEdgeFrameBuffers();
    relationVisibility.toggle('hierarchical');
    const dimmed = relationVisibility.mask(plan.types);
    fillEdgeFrame(plan, positions, before);
    fillEdgeFrame(plan, positions, after, undefined, 0, dimmed);
    expect(after.points).toEqual(before.points);
    for (let e = 0; e < 5; e++) {
      const was = [...before.colors.subarray(e * 3, e * 3 + 3)], is = [...after.colors.subarray(e * 3, e * 3 + 3)];
      if (HIERARCHICAL.includes(e)) expect(Math.max(...is)).toBeLessThan(Math.max(...was) * 0.2);
      else expect(is).toEqual(was);
    }

    const out = { idx: new Int32Array(0), count: 0 };
    selectTubeEdges({
      plan, adjacency: buildEdgeAdjacency(plan, 4), positions, mask: new Uint8Array(4), emphasis: new Int32Array(0),
      emphasisCount: 0, camX: 0, camY: 0, camZ: 0, lod: { maxDistance: 1000, budget: 10 }, dimmed,
    }, out, createTubeSelectScratch());
    expect([...out.idx.subarray(0, out.count)]).toEqual([1, 3]);
    expect(fillHighlightFrame(plan, positions, 0, after, null, dimmed)).toBe(1); // a–c only
  });
});
