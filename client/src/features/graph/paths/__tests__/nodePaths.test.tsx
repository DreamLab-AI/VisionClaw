/** Asking for distances and a path: the panel, the highlight and the drawn links. */
import React from 'react';
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import * as THREE from 'three';
import type { GraphData, Node as GraphNode } from '../../managers/graphDataManager';
import { HIGHLIGHT_FILTERED_OUT, HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_PATH, highlightLevel, HighlightMask } from '../../state/highlightMask';
import { ExploreStore } from '../../explore/exploreStore';
import { activeFilterSources, isFilteredOut } from '../../explore/filterRegistry';
import { useGraphSelection } from '../../hooks/useGraphSelection';
import { NodeDetailPanel } from '../../components/NodeDetailPanel';
import { placeSegment } from '../PathLine';
import { distanceColour, hopColour, UNREACHABLE_COLOUR, usePathStore } from '../pathStore';

// 1 - 2 - 3 - 4, with 5 hanging off 4 and 6 on its own.
const nodes = [1, 2, 3, 4, 5, 6].map((i) => ({ id: String(i), label: `N${i}`, metadata: {} })) as unknown as GraphNode[];
const edges = [[1, 2], [2, 3], [3, 4], [4, 5]].map(([source, target], i) => ({ id: `e${i}`, source, target, edgeType: 'uses' }));
const graph = { nodes, edges } as unknown as GraphData;
const index = new Map(nodes.map((n, i) => [n.id, i]));
const positions = { current: null };
const noCounts = new Map<string, number>();
const camera = new THREE.PerspectiveCamera();
let mask: HighlightMask;
let explore: ExploreStore;
let select: (id: string | null) => void;

const Harness: React.FC<{ data: GraphData }> = ({ data }) => {
  select = useGraphSelection({ graphData: data, nodeIdToIndexMap: index, nodePositionsRef: positions, connectionCountMap: noCounts, camera, mask, explore }).setSelectedNodeId;
  return <NodeDetailPanel embedded />;
};
const lit = (flag: number) => nodes.filter((n) => mask.bitsFor(n.id) & flag).map((n) => n.id);
const pick = (id: string | null) => act(() => select(id));
const openTools = () => {
  const tools = screen.getByRole('button', { name: /Distance, paths and pins/ });
  if (tools.getAttribute('aria-expanded') === 'false') fireEvent.click(tools);
};
const section = () => { openTools(); return within(screen.getByRole('region', { name: 'Distance and paths' })); };
const press = (name: string) => fireEvent.click(section().getByRole('button', { name }));

beforeEach(() => {
  usePathStore.setState({ distanceFrom: null, pathFrom: null, distances: null, path: null });
  mask = new HighlightMask(() => index);
  explore = new ExploreStore(mask);
});
afterEach(cleanup);

describe('path to another node', () => {
  it('lists the route, lights only its nodes, and clears', () => {
    render(<Harness data={graph} />);
    pick('1');
    press('Find a path from here');
    expect(section().getByRole('status')).toHaveTextContent('Now select another node');
    pick('4');
    expect(section().getByRole('heading', { name: '3 links from N1' })).toBeInTheDocument();
    expect(within(section().getByRole('list', { name: 'Path' })).getAllByRole('listitem').map((li) => li.textContent))
      .toEqual(['N1', '↓ usesN2', '↓ usesN3', '↓ usesN4']);
    expect(lit(HIGHLIGHT_PATH)).toEqual(['1', '2', '3', '4']);
    expect(nodes.map((n) => highlightLevel(mask.bitsFor(n.id)))).toEqual([2, 2, 2, 2, 0, 0]);
    expect(lit(HIGHLIGHT_FILTERED_OUT)).toEqual(['5', '6']);
    expect(activeFilterSources(mask)).toEqual([]);
    expect(isFilteredOut('5', mask)).toBe(false); // greyed, never hidden
    expect(lit(HIGHLIGHT_FOCUS_NEIGHBOUR)).toEqual([]); // not 5
    press('Clear path');
    expect(lit(HIGHLIGHT_PATH)).toEqual([]);
    expect(lit(HIGHLIGHT_FILTERED_OUT)).toEqual([]);
    expect(lit(HIGHLIGHT_FOCUS_NEIGHBOUR)).toEqual(['3', '5']);
  });

  it('says so when nothing joins them, and keeps the ordinary neighbours lit', () => {
    render(<Harness data={graph} />);
    pick('6');
    press('Find a path from here');
    pick('4');
    expect(section().getByRole('heading', { name: 'No links join N6 and N4' })).toBeInTheDocument();
    expect(lit(HIGHLIGHT_FOCUS_NEIGHBOUR)).toEqual(['3', '5']);
  });

  it('keeps the start while nothing is selected, but shows nothing', () => {
    render(<Harness data={graph} />);
    pick('1');
    press('Find a path from here');
    pick('3');
    pick(null);
    expect(usePathStore.getState().path).toBeNull();
    expect(mask.activeSources()).toEqual([]);
    pick('2');
    expect(section().getByRole('heading', { name: '1 link from N1' })).toBeInTheDocument();
  });

  it('forgets a start node that has left the graph', () => {
    const { rerender } = render(<Harness data={graph} />);
    pick('1');
    press('Find a path from here');
    press('Colour by distance from here');
    pick('3');
    rerender(<Harness data={{ nodes: nodes.slice(1), edges: graph.edges.slice(1) }} />);
    expect(usePathStore.getState()).toEqual({ distanceFrom: null, pathFrom: null, distances: null, path: null });
  });
});

describe('colour by distance', () => {
  it('counts nodes at each distance, follows the selection, and ends with it', () => {
    render(<Harness data={graph} />);
    pick('1');
    press('Colour by distance from here');
    expect(within(section().getByRole('list', { name: 'Nodes at each distance' })).getAllByRole('listitem').map((li) => li.textContent))
      .toEqual(['1 link1', '2 links1', '3 links1', '4 links1', 'Not joined1']);
    pick('3');
    expect(section().getByText('This node is 2 links away.')).toBeInTheDocument();
    pick('6');
    expect(section().getByText('No links join it to this node.')).toBeInTheDocument();
    pick(null);
    expect(usePathStore.getState().distances).toBeNull();
    pick('3');
    press('Clear distances');
    expect(section().queryByText(/Distance from/)).toBeNull();
  });

  it('paints near brighter than far, and grey where no link leads', () => {
    const d = { hops: new Map([['a', 0], ['b', 1], ['c', 4]]), counts: [1, 1, 1, 1, 1] };
    const light = (id: string) => { const c = distanceColour(d, id, new THREE.Color()); return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; };
    expect(light('b')).toBeGreaterThan(light('c'));
    expect(distanceColour(d, 'zz', new THREE.Color()).equals(new THREE.Color(UNREACHABLE_COLOUR))).toBe(true);
    expect(Number.isFinite(hopColour(1, 1, new THREE.Color()).r)).toBe(true);
  });
});

describe('path line', () => {
  const positions = Float32Array.from([0, 0, 0, 10, 0, 0]);
  it('spans the two nodes, keeps its width on screen, and hides without positions', () => {
    const m = new THREE.Object3D();
    const cam = new THREE.PerspectiveCamera();
    cam.position.set(5, 0, 100);
    placeSegment(m, positions, 0, 1, cam);
    m.updateMatrix();
    expect(new THREE.Vector3(0, 0.5, 0).applyMatrix4(m.matrix).distanceTo(new THREE.Vector3(10, 0, 0))).toBeCloseTo(0);
    const near = m.scale.x;
    cam.position.z = 200;
    placeSegment(m, positions, 0, 1, cam);
    expect(m.scale.x / near).toBeCloseTo(2);
    placeSegment(m, positions, 0, 7, cam);
    expect(m.visible).toBe(false);
    placeSegment(m, positions, undefined, 1, cam);
    expect(m.visible).toBe(false);
  });
});

describe('a new graph that renumbers the pages', () => {
  const pages = (...names: string[]) => ({ nodes: names.map((name, i) => ({ id: String(i + 1), label: name, metadataId: name, metadata: {} })), edges: [] }) as unknown as GraphData;

  it('keeps the start of a path and of the distances, and the node in the panel', () => {
    const view = render(<Harness data={pages('a', 'b', 'c')} />);
    pick('3');
    press('Find a path from here');
    press('Colour by distance from here');
    view.rerender(<Harness data={pages('c', 'b')} />);
    expect(usePathStore.getState()).toMatchObject({ pathFrom: '1', distanceFrom: '1' });
    expect(section().getByRole('status')).toHaveTextContent('Now select another node');
    view.rerender(<Harness data={pages('b')} />);
    expect(usePathStore.getState()).toMatchObject({ pathFrom: null, distanceFrom: null });
  });
});
