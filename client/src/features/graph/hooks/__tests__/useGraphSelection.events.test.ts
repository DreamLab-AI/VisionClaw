/**
 * The two selection events. `node-selected` opens the Node tab, so it may fire
 * only when the chosen node changes; a refetch reports itself as `node-updated`.
 */
import { describe, it, expect, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import * as THREE from 'three';
import type { GraphData, Node as GraphNode } from '../../managers/graphDataManager';
import { HighlightMask } from '../../state/highlightMask';
import { useGraphSelection } from '../useGraphSelection';
import { ExploreStore } from '../../explore/exploreStore';

const mk = (id: string, label: string, metadata: Record<string, string> = {}): GraphNode =>
  ({ id, label, position: { x: Number(id), y: 0, z: 0 }, metadata } as unknown as GraphNode);

const cleanups: Array<() => void> = [];
afterEach(() => { cleanups.splice(0).forEach((f) => f()); });

function record() {
  const seen: Array<{ type: string; detail: any }> = [];
  for (const type of ['visionclaw:node-selected', 'visionclaw:node-updated']) {
    const on = (e: Event) => seen.push({ type: type.slice('visionclaw:'.length), detail: (e as CustomEvent).detail });
    window.addEventListener(type, on);
    cleanups.push(() => window.removeEventListener(type, on));
  }
  return seen;
}

function setup(initial: GraphData) {
  const map = new Map<string, number>();
  const mask = new HighlightMask(() => map);
  const explore = new ExploreStore(mask);
  const camera = new THREE.PerspectiveCamera();
  const counts = new Map<string, number>();
  const ref = { current: null };
  return renderHook(({ graphData }) => useGraphSelection({
    graphData, nodeIdToIndexMap: map, nodePositionsRef: ref, connectionCountMap: counts, camera, mask, explore,
  }), { initialProps: { graphData: initial } });
}

const graph = (definition: string): GraphData => ({
  nodes: [mk('1', 'Robot arm', { definition }), mk('2', 'Robotics'), mk('3', 'Ledger')],
  edges: [
    { id: 'a', source: '1', target: '2', edgeType: 'subClassOf', provenance: 'asserted' },
    { id: 'b', source: '3', target: '1', edgeType: 'default' },
  ],
} as unknown as GraphData);

describe('useGraphSelection events', () => {
  it('announces a selection once, then reports new graph data as an update', () => {
    const seen = record();
    const hook = setup(graph('old'));
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    hook.rerender({ graphData: graph('new') });
    hook.rerender({ graphData: graph('newer') });
    expect(seen.map((s) => [s.type, s.detail?.metadata?.definition])).toEqual([
      ['node-selected', undefined], // the initial "nothing selected"
      ['node-selected', 'old'],
      ['node-updated', 'new'],
      ['node-updated', 'newer'],
    ]);
    act(() => { hook.result.current.setSelectedNodeId('2'); });
    expect(seen.at(-1)).toMatchObject({ type: 'node-selected', detail: { nodeId: '2' } });
  });

  it('does not repeat "nothing selected" on every graph load', () => {
    const seen = record();
    const hook = setup(graph('a'));
    hook.rerender({ graphData: graph('b') });
    expect(seen).toEqual([{ type: 'node-selected', detail: null }]);
  });

  it('describes each connection by relation, direction and provenance', () => {
    const seen = record();
    const hook = setup(graph('a'));
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    expect(seen.at(-1)!.detail.connections).toEqual([
      { id: '2', label: 'Robotics', relation: 'subClassOf', direction: 'outgoing', provenance: 'asserted' },
      { id: '3', label: 'Ledger', relation: null, direction: 'incoming', provenance: null },
    ]);
  });

  it('passes on the page identifier under either spelling', () => {
    const seen = record();
    const nodes = [{ ...mk('1', 'A'), metadataId: 'a-page' }, { ...mk('2', 'B'), metadata_id: 'b-page' }];
    const hook = setup({ nodes, edges: [] } as unknown as GraphData);
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    expect(seen.at(-1)!.detail.metadataId).toBe('a-page');
    act(() => { hook.result.current.setSelectedNodeId('2'); });
    expect(seen.at(-1)!.detail.metadataId).toBe('b-page');
  });

  it('choosing the selected node again announces it again, by search or by click', () => {
    const seen = record();
    const hook = setup(graph('a'));
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    const before = seen.length;
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { nodeId: '1' } })); });
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    expect(seen.slice(before).map((s) => [s.type, s.detail.nodeId])).toEqual([['node-selected', '1'], ['node-selected', '1']]);
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { nodeId: '2' } })); });
    expect(seen.slice(before + 2).map((s) => [s.type, s.detail.nodeId])).toEqual([['node-selected', '2']]);
  });

  it('times the selection of an 800-link node in a 10,000-node graph', () => {
    const nodes = Array.from({ length: 10_000 }, (_, i) => mk(String(i), `Node ${i}`));
    // Neighbours sit at the end of the list: the worst case for a linear search.
    const edges = Array.from({ length: 800 }, (_, i) => ({ id: `h${i}`, source: '0', target: String(9_999 - i) }))
      .concat(Array.from({ length: 30_000 }, (_, i) => ({ id: `r${i}`, source: String(1 + (i % 9_000)), target: String(1 + ((i * 7) % 9_000)) })));
    const seen = record();
    const hook = setup({ nodes, edges } as unknown as GraphData);
    const t0 = performance.now();
    act(() => { hook.result.current.setSelectedNodeId('0'); });
    const ms = performance.now() - t0;
    // Reported, not asserted: a wall-clock limit would fail on a busy machine.
    process.stdout.write(`[timing] select 800-link node: ${ms.toFixed(1)} ms\n`);
    expect(seen.at(-1)!.detail.connectionCount).toBe(800);
  });

  describe('when a new graph gives the page another number', () => {
    const page = (id: string, name: string) => ({ ...mk(id, name), metadataId: name }) as GraphNode;
    const pages = (...nodes: GraphNode[]): GraphData => ({ nodes, edges: [] } as unknown as GraphData);
    const before = pages(page('1', 'arm'), page('2', 'ledger'));

    it('keeps the page selected, as an update that names the old number, and leaves the camera', () => {
      const seen = record();
      const hook = setup(before);
      act(() => { hook.result.current.setSelectedNodeId('1'); });
      expect(hook.result.current.flyToTargetRef.current).not.toBeNull();
      hook.result.current.flyToTargetRef.current = null;
      seen.length = 0;
      hook.rerender({ graphData: pages(page('1', 'ledger'), page('5', 'arm')) });
      expect(hook.result.current.selectedNodeId).toBe('5');
      expect(seen.map((s) => [s.type, s.detail.nodeId, s.detail.previousNodeId, s.detail.label])).toEqual([['node-updated', '5', '1', 'arm']]);
      expect(hook.result.current.flyToTargetRef.current).toBeNull();
      act(() => { hook.result.current.setSelectedNodeId('1'); });
      expect(seen.at(-1)).toMatchObject({ type: 'node-selected', detail: { nodeId: '1', label: 'ledger' } });
    });

    it('selects nothing rather than the page that took the number', () => {
      const seen = record();
      const hook = setup(before);
      act(() => { hook.result.current.setSelectedNodeId('1'); });
      hook.rerender({ graphData: pages(page('1', 'ledger')) });
      expect(hook.result.current.selectedNodeId).toBeNull();
      expect(seen.at(-1)).toEqual({ type: 'node-selected', detail: null });
    });

    it('finds the page again after a graph without it', () => {
      const hook = setup(before);
      act(() => { hook.result.current.setSelectedNodeId('1'); });
      hook.rerender({ graphData: pages() });
      expect(hook.result.current.selectedNodeId).toBe('1');
      hook.rerender({ graphData: pages(page('1', 'ledger'), page('5', 'arm')) });
      expect(hook.result.current.selectedNodeId).toBe('5');
    });
  });
});
