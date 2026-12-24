import { describe, expect, it } from 'vitest';
import { headMarks, nodeMarks, ringSize } from '../roomMarkLayout';
import type { Participant } from '../roomStore';

const did = (c: string) => `did:nostr:${c.repeat(64)}`;
const person = (c: string, over: Partial<Participant>): Participant =>
  ({ did: did(c), name: c, surface: 'desk', selected: null, held: [], ...over });

describe('marks in the graph', () => {
  it('marks each node somebody points at once, held before selected', () => {
    const marks = nodeMarks([person('a', { selected: 7, held: [7, 8] }), person('b', {})]);
    expect(marks.map((m) => [m.node, m.held])).toEqual([[7, true], [8, true]]);
  });

  it('puts people on the same node side by side', () => {
    const marks = nodeMarks([person('a', { selected: 7 }), person('b', { selected: 7 }), person('c', { selected: 8 })]);
    expect(marks.map((m) => [m.name, m.slot])).toEqual([['a', 0], ['b', 1], ['c', 0]]);
    expect(new Set(marks.map((m) => m.key)).size).toBe(3);
  });

  it('keeps a ring round its node, and visible from afar', () => {
    const far = ringSize(2, 1);
    expect(far.across).toBeGreaterThanOrEqual(24);
    expect(far.fine).toBe(false);
    for (const radius of [2, 9, 40]) {
      const near = ringSize(radius, 0.01);
      expect(near.across / 2).toBeGreaterThan(radius);
      expect(near.fine).toBe(true);
    }
  });

  it('shows the heads of other people in headsets only', () => {
    const at = new Map([[did('a'), [1, 2, 3] as const], [did('b'), [4, 5, 6] as const]]);
    const heads = new Map([...at].map(([k, v]) => [k, [...v] as [number, number, number]]));
    const people = [person('a', { surface: 'headset' }), person('b', { surface: 'headset' }), person('c', { surface: 'headset' }), person('a', {})];
    expect(headMarks(people, heads, did('b')).map((m) => m.key)).toEqual([did('a')]);
  });
});
