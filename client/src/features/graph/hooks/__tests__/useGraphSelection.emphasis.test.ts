/** ADR-2183: selection, neighbours and search hits emphasise through the highlight mask. */
import { describe, it, expect } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import * as THREE from 'three';
import type { GraphData, Node as GraphNode } from '../../managers/graphDataManager';
import {
  HighlightMask, HIGHLIGHT_SELECTED, HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_SEARCH_HIT,
} from '../../state/highlightMask';
import { useGraphSelection, searchHitIds } from '../useGraphSelection';
import { ExploreStore } from '../../explore/exploreStore';
import { heldCamera, holdView, trackCamera } from '../../state/heldView';

const mk = (id: string, label: string): GraphNode =>
  ({ id, label, position: { x: Number(id), y: 0, z: 0 }, metadata: {} } as unknown as GraphNode);

function setup() {
  const nodes = [mk('1', 'Robot arm'), mk('2', 'Robotics'), mk('3', 'Ledger'), mk('4', 'Arm robot')];
  const graphData = { nodes, edges: [{ id: 'e', source: '1', target: '3' }, { id: 'f', source: '4', target: '1' }] } as unknown as GraphData;
  const nodeIdToIndexMap = new Map(nodes.map((n, i) => [n.id, i]));
  const mask = new HighlightMask(() => nodeIdToIndexMap);
  const explore = new ExploreStore(mask);
  explore.setTable({ nodes, indexMap: nodeIdToIndexMap });
  const camera = new THREE.PerspectiveCamera();
  camera.position.set(0, 0, 100);
  const hook = renderHook(() => useGraphSelection({
    graphData, nodeIdToIndexMap, nodePositionsRef: { current: null }, connectionCountMap: new Map(), camera, mask, explore,
  }));
  const ids = (flag: number) => nodes.filter((n) => mask.bitsFor(n.id) & flag).map((n) => n.id);
  return { hook, mask, ids, explore };
}

describe('useGraphSelection → highlight mask', () => {
  it('selection emphasises the node and its neighbours; deselect clears both', () => {
    const { hook, ids, mask } = setup();
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    expect(ids(HIGHLIGHT_SELECTED)).toEqual(['1']);
    expect(ids(HIGHLIGHT_FOCUS_NEIGHBOUR)).toEqual(['3', '4']);
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-deselect')); });
    expect(mask.activeSources()).toEqual([]);
  });

  it('a selection narrows the explore widgets to it and its neighbours (ADR-2185 D3)', () => {
    const { hook, explore } = setup();
    act(() => { hook.result.current.setSelectedNodeId('1'); });
    expect(explore.graphSelectionSize()).toBe(3);
    expect(explore.crossfilter!.selectedIds()).toEqual(['1', '3', '4']);
    act(() => { hook.result.current.setSelectedNodeId(null); });
    expect(explore.graphSelectionSize()).toBe(0);
  });

  it('a search emphasises every label hit, not only the fly-to target, and deselect clears it', () => {
    const { hook, ids, mask } = setup();
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { query: 'robot' } })); });
    expect(ids(HIGHLIGHT_SEARCH_HIT)).toEqual(['1', '2', '4']);
    expect(hook.result.current.selectedNodeId).toBe('1');
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-deselect')); });
    expect(mask.activeSources()).toEqual([]);
  });

  it('searchHitIds matches substrings and all-words queries', () => {
    const nodes = [mk('1', 'Robot arm'), mk('2', 'Arm robot'), mk('3', 'Ledger')];
    expect(searchHitIds(nodes, 'arm robot')).toEqual(['1', '2']);
    expect(searchHitIds(nodes, '  ')).toEqual([]);
  });

  it('starts from a held selection once: a later mount does not bring it back', () => {
    const first = setup();
    act(() => { first.hook.result.current.setSelectedNodeId('1'); });
    const stop = trackCamera(() => ({ position: [1, 2, 3], target: [0, 0, 0] }));
    holdView();
    stop();
    first.hook.unmount();

    const rebuilt = setup();
    expect(rebuilt.hook.result.current.selectedNodeId).toBe('1');
    expect(heldCamera()).toBeNull();
    act(() => { rebuilt.hook.result.current.setSelectedNodeId(null); });
    rebuilt.hook.unmount();

    const later = setup();
    expect(later.hook.result.current.selectedNodeId).toBeNull();
    later.hook.unmount();
  });
});

describe('useGraphSelection → framing (ADR-2243)', () => {
  const W = 1280, H = 800;
  /** The legend and drawer as they stand once a node is selected. */
  const overlays = [{ left: 890, top: 0, right: W, bottom: H }, { left: 620, top: 460, right: 880, bottom: 690 }];

  function frameSetup(positions: [number, number, number][]) {
    const nodes = positions.map((_, i) => mk(String(i), `n${i}`));
    const edges = nodes.slice(1).map((n, i) => ({ id: `e${i}`, source: '0', target: n.id }));
    const graphData = { nodes, edges } as unknown as GraphData;
    const nodeIdToIndexMap = new Map(nodes.map((n, i) => [n.id, i]));
    const mask = new HighlightMask(() => nodeIdToIndexMap);
    const explore = new ExploreStore(mask);
    explore.setTable({ nodes, indexMap: nodeIdToIndexMap });
    const camera = new THREE.PerspectiveCamera(75, W / H, 0.1, 5000);
    camera.position.set(50, 200, 900);
    camera.lookAt(0, 0, 0);
    const canvas = document.createElement('canvas');
    Object.defineProperty(canvas, 'clientWidth', { value: W });
    Object.defineProperty(canvas, 'clientHeight', { value: H });
    const hook = renderHook(() => useGraphSelection({
      graphData, nodeIdToIndexMap, nodePositionsRef: { current: new Float32Array(positions.flat()) },
      connectionCountMap: new Map([['0', edges.length]]), camera, canvas, mask, explore,
    }));
    /** Screen position of node `i` once the flight has arrived. */
    const arrive = (i: number) => {
      const cam = camera.clone();
      cam.position.copy(hook.result.current.flyToTargetRef.current!);
      cam.lookAt(hook.result.current.flyToLookAtRef.current!);
      cam.updateMatrixWorld();
      const v = new THREE.Vector3(...positions[i]).project(cam);
      return { x: (v.x * 0.5 + 0.5) * W, y: (0.5 - v.y * 0.5) * H };
    };
    return { hook, mask, arrive, camera };
  }
  const show = (rects: typeof overlays) => {
    document.querySelectorAll('[data-scene-occluder]').forEach((e) => e.remove());
    for (const r of rects) {
      const el = document.createElement('div');
      el.setAttribute('data-scene-occluder', '');
      el.getBoundingClientRect = () => ({ ...r, width: r.right - r.left, height: r.bottom - r.top }) as DOMRect;
      document.body.append(el);
    }
  };
  const covered = (p: { x: number; y: number }) =>
    p.x < 0 || p.y < 0 || p.x > W || p.y > H || overlays.some((r) => p.x > r.left && p.x < r.right && p.y > r.top && p.y < r.bottom);
  const spread = (n: number): [number, number, number][] =>
    [[10, 20, 30], ...Array.from({ length: n }, (_, i) => [10 + 60 * Math.cos(i), 20 + 60 * Math.sin(i * 1.7), 30 + 40 * Math.sin(i)] as [number, number, number])];

  it.each([3, 347])('a node with %i links and its neighbours come clear of every panel', (n) => {
    show(overlays);
    const { hook, arrive } = frameSetup(spread(n));
    act(() => { hook.result.current.setSelectedNodeId('0'); });
    expect(covered(arrive(0))).toBe(false);
    // with room for its title and detail lines
    expect(arrive(0).x).toBeGreaterThan(120);
    expect(arrive(0).y).toBeGreaterThan(70);
    let hidden = 0;
    for (let i = 1; i <= n; i++) if (covered(arrive(i))) hidden++;
    expect(hidden).toBeLessThanOrEqual(n > 12 ? n * 0.1 : 0);
    show([]);
  });

  it('frames again when the drawer opens after the click, unless the user took the camera', () => {
    for (const taken of [false, true]) {
      show([]);
      const { hook } = frameSetup(spread(3));
      act(() => { hook.result.current.setSelectedNodeId('0'); });
      const first = hook.result.current.flyToTargetRef.current!;
      if (taken) hook.result.current.endFocus();
      show(overlays);
      const t = performance.now();
      for (let dt = 0; dt < 1500; dt += 50) hook.result.current.tickFocus(t + dt);
      expect(hook.result.current.flyToTargetRef.current === first).toBe(taken);
      hook.unmount();
    }
    show([]);
  });

  it('a filtered-out neighbour does not widen the framing', () => {
    const at = (filtered: boolean) => {
      const { hook, mask } = frameSetup([...spread(3), [900, 0, 0]]);
      if (filtered) mask.setFilter('f', ['0', '1', '2', '3'], 'include');
      act(() => { hook.result.current.setSelectedNodeId('0'); });
      return hook.result.current.flyToTargetRef.current!.distanceTo(new THREE.Vector3(10, 20, 30));
    };
    expect(at(true)).toBeLessThan(at(false) * 0.5);
  });
});
