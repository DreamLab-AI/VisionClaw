import { describe, it, expect } from 'vitest';
import { processFrameUpdates } from '../binary-processor';
import { HeldPositions } from '../held-positions';
import type { PositionRecord } from '../../../../../types/binaryProtocol';

// Hard rule (ADR-2139): every position is absolute. Applying one REPLACES a node's
// target position; it never adds to it, so replaying the same frame is idempotent.
function harness(nodeCount: number) {
  const ids = Array.from({ length: nodeCount }, (_, i) => i);
  return {
    targetPositions: new Float32Array(nodeCount * 3),
    reverseNodeIdMap: new Map(ids.map((i) => [i, `n${i}`])),
    nodeIndexMap: new Map(ids.map((i) => [`n${i}`, i])),
    pinnedNodeIds: new Set<number>(),
    heldPositions: new HeldPositions(),
  };
}

const update = (nodeId: number, x: number, y: number, z: number): PositionRecord => ({
  nodeId, x, y, z,
  vx: 0, vy: 0, vz: 0, ssspDistance: 0, ssspParent: -1,
  clusterId: 0, anomalyScore: 0, communityId: 0, centrality: 0,
});

describe('processFrameUpdates (full snapshots only)', () => {
  it('replaces target positions instead of accumulating them', () => {
    const h = harness(2);
    const frame = [update(0, 10, 20, 30), update(1, -5, 0, 5)];
    const run = () => processFrameUpdates({ records: frame, ...h });
    run();
    expect(Array.from(h.targetPositions)).toEqual([10, 20, 30, -5, 0, 5]);
    run(); // the same snapshot again: a delta decoder would now hold 20, 40, 60, ...
    expect(Array.from(h.targetPositions)).toEqual([10, 20, 30, -5, 0, 5]);
  });

  it('a later snapshot overwrites an earlier one completely', () => {
    const h = harness(1);
    processFrameUpdates({ records: [update(0, 1, 2, 3)], ...h });
    processFrameUpdates({ records: [update(0, 100, 200, 300)], ...h });
    expect(Array.from(h.targetPositions)).toEqual([100, 200, 300]);
  });

  it('leaves pinned nodes where the user put them', () => {
    const h = harness(1);
    h.pinnedNodeIds.add(0);
    h.targetPositions.set([7, 8, 9]);
    processFrameUpdates({ records: [update(0, 1, 1, 1)], ...h });
    expect(Array.from(h.targetPositions)).toEqual([7, 8, 9]);
  });

  it('counts records it cannot place and holds their last position', () => {
    const h = harness(1);
    expect(processFrameUpdates({ records: [update(0, 1, 1, 1), update(9, 2, 2, 2)], ...h })).toBe(1);
    expect(processFrameUpdates({ records: [update(9, 3, 4, 5)], ...h })).toBe(1);
    expect(h.heldPositions.take(9)).toEqual([3, 4, 5]);
    expect(h.heldPositions.take(9)).toBeUndefined();
  });

  it('a pinned node is known: it is neither counted nor held', () => {
    const h = harness(1);
    h.pinnedNodeIds.add(0);
    expect(processFrameUpdates({ records: [update(0, 1, 1, 1)], ...h })).toBe(0);
    expect(h.heldPositions.size).toBe(0);
  });
});

describe('HeldPositions', () => {
  it('drops the position held longest once it is full', () => {
    const held = new HeldPositions(2);
    held.hold(1, 0, 0, 0);
    held.hold(2, 0, 0, 0);
    held.hold(1, 5, 0, 0); // refreshed, so 2 is now the oldest
    held.hold(3, 0, 0, 0);
    expect(held.size).toBe(2);
    expect(held.take(2)).toBeUndefined();
    expect(held.take(1)).toEqual([5, 0, 0]);
  });
});
