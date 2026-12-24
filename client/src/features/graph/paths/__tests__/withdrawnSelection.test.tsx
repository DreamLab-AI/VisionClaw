/** A page that leaves the graph while it is selected must leave the panel too. */
import React from 'react';
import { afterEach, expect, it } from 'vitest';
import { act, cleanup, render, screen } from '@testing-library/react';
import * as THREE from 'three';
import { RightDrawer } from '../../../control-center/drawer/RightDrawer';
import { doubtMark, raiseDoubt, settleDoubt } from '../../../../store/websocket/graphDoubt';
import { graphDataManager, type GraphData } from '../../managers/graphDataManager';
import { HIGHLIGHT_SEARCH_HIT, HighlightMask } from '../../state/highlightMask';
import { ExploreStore } from '../../explore/exploreStore';
import { useGraphSelection } from '../../hooks/useGraphSelection';
import { NodeDetailPanel } from '../../components/NodeDetailPanel';

const pages = (...names: string[]) => ({
  nodes: names.map((name, i) => ({ id: String(i + 1), label: name, metadataId: name, metadata: {} })), edges: [],
}) as unknown as GraphData;
const positions = { current: null };
const noCounts = new Map<string, number>();
const camera = new THREE.PerspectiveCamera();
const mask = new HighlightMask(() => new Map());
const explore = new ExploreStore(mask);
let select: (id: string | null) => void;

const Harness: React.FC<{ data: GraphData }> = ({ data }) => {
  select = useGraphSelection({ graphData: data, nodeIdToIndexMap: new Map(), nodePositionsRef: positions, connectionCountMap: noCounts, camera, mask, explore }).setSelectedNodeId;
  return <NodeDetailPanel embedded />;
};
afterEach(cleanup);

it('takes a withdrawn page off the panel when its number is left free', () => {
  const view = render(<Harness data={pages('a', 'b', 'private')} />);
  const announced: unknown[] = [];
  const listen = (e: Event) => announced.push((e as CustomEvent).detail);
  window.addEventListener('visionclaw:node-selected', listen);
  act(() => select('3'));
  view.rerender(<Harness data={pages('a', 'b')} />);
  window.removeEventListener('visionclaw:node-selected', listen);
  // null is what makes the drawer drop the Node tab and its title.
  expect(announced.at(-1)).toBeNull();
});

/** What a page's panel and the drawer's tab can still say of it. */
const drawer = (data: GraphData) => {
  const Both: React.FC<{ data: GraphData }> = ({ data: graph }) => { select = useGraphSelection({ graphData: graph, nodeIdToIndexMap: new Map(), nodePositionsRef: positions, connectionCountMap: noCounts, camera, mask, explore }).setSelectedNodeId; return <RightDrawer />; };
  const view = render(<Both data={data} />);
  return (next: GraphData) => view.rerender(<Both data={next} />);
};

it('leaves no word of a withdrawn page in the drawer, its tab or what is read out', () => {
  const show = drawer(pages('a', 'b', 'private'));
  act(() => select('3'));
  expect(document.body.textContent).toContain('private');
  show(pages('a', 'b'));
  expect(document.body.innerHTML).not.toContain('private');
});

it('leaves no word of a page that the user has closed', () => {
  drawer(pages('a', 'b', 'private'));
  act(() => select('3'));
  act(() => select(null));
  expect(document.body.innerHTML).not.toContain('private');
});

it('names no page that a population hides, and brings it back with it', () => {
  const show = drawer(pages('a', 'b', 'private'));
  act(() => select('3'));
  graphDataManager.setGraphTypeFilter('knowledge');
  show(pages('a', 'b'));
  expect(document.body.innerHTML).not.toContain('private');
  expect(screen.getByTestId('node-detail-panel')).toHaveTextContent('not in the graph shown');
  graphDataManager.setGraphTypeFilter(null);
  show(pages('b', 'a', 'x', 'private'));
  expect(screen.getByTestId('node-detail-panel')).toHaveTextContent('private');
  expect(screen.getByTestId('drawer-tab-node')).toHaveAttribute('title', 'private');
});

it('waits for the whole graph before it lets a page go', () => {
  const show = drawer(pages('a', 'b', 'private'));
  act(() => select('3'));
  act(() => raiseDoubt());
  show(pages('a', 'b'));
  expect(document.body.textContent).toContain('private');
  act(() => settleDoubt(doubtMark()));
  expect(document.body.innerHTML).not.toContain('private');
});

it('marks the hits of a search anew in a new graph', () => {
  const at = new Map([['1', 0], ['2', 1], ['3', 2]]);
  const own = new HighlightMask(() => at);
  const store = new ExploreStore(own);
  const Search: React.FC<{ data: GraphData }> = ({ data }) => { useGraphSelection({ graphData: data, nodeIdToIndexMap: at, nodePositionsRef: positions, connectionCountMap: noCounts, camera, mask: own, explore: store }); return null; };
  const hits = () => [...at.keys()].filter((id) => own.bitsFor(id) & HIGHLIGHT_SEARCH_HIT);
  const view = render(<Search data={pages('gate', 'b', 'gate two')} />);
  act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { query: 'gate' } })); });
  expect(hits()).toEqual(['1', '3']);
  view.rerender(<Search data={pages('b', 'gate two')} />);
  expect(hits()).toEqual(['2']);
});
