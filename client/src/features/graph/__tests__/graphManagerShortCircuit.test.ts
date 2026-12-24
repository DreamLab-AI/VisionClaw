/** What counts as a new graph on the way to the scene (ADR-03 D5/D6). */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';

const manager = vi.hoisted(() => ({ deliver: (_: unknown) => {} }));
vi.mock('../managers/graphDataManager', () => ({
  graphDataManager: { onGraphDataChange: (h: (g: unknown) => void) => { manager.deliver = h; return () => {}; } },
}));

import { useGraphDataSubscription } from '../hooks/useGraphDataSubscription';
import { setDataAndNotify, topologyHash } from '../managers/dataManager/topology';
import type { GraphData } from '../managers/graphWorkerProxy';

const graph = (pages: string[], links: Array<[number, number]> = [], x = 1): GraphData => ({
  nodes: pages.map((metadataId, i) => ({ id: String(i), metadataId, label: metadataId, position: { x, y: 0, z: 0 } })),
  edges: links.map(([source, target]) => ({ id: `${source}-${target}`, source: String(source), target: String(target) })),
});
const base = () => graph(['a', 'b', 'c'], [[0, 1]]);
const changes: Array<[string, GraphData]> = [
  ['a page swapped for another', graph(['a', 'new', 'c'], [[0, 1]])],
  ['every page on another number', graph(['b', 'c', 'd'], [[0, 1]])],
  ['a page with another name', { ...base(), nodes: base().nodes.map((n, i) => (i === 1 ? { ...n, label: 'renamed' } : n)) }],
  ['a link that goes elsewhere', graph(['a', 'b', 'c'], [[0, 2]])],
  ['a page more', graph(['a', 'b', 'c', 'd'], [[0, 1]])],
];

describe('a graph read again', () => {
  const drawn = vi.fn();
  beforeEach(() => {
    drawn.mockReset();
    renderHook(() => useGraphDataSubscription({ onGraphData: drawn, onEdgePoints: vi.fn(), onNodesAtOrigin: vi.fn(), settings: { current: {} } }));
    act(() => manager.deliver(base()));
    drawn.mockReset();
  });

  it('is not drawn again when only positions differ', () => {
    act(() => manager.deliver(graph(['a', 'b', 'c'], [[0, 1]], 9)));
    expect(drawn).not.toHaveBeenCalled();
  });

  it.each(changes)('is drawn again: %s', (_, after) => {
    act(() => manager.deliver(after));
    expect(drawn).toHaveBeenCalledTimes(1);
  });

  it.each(changes)('reaches the listeners: %s', async (_, after) => {
    const heard = vi.fn();
    setDataAndNotify(after, topologyHash(base()), new Set([heard]), vi.fn());
    await Promise.resolve();
    expect(heard).toHaveBeenCalledTimes(1);
  });
});
