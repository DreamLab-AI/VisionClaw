/**
 * Explore → Node → Explore with the real panels and the real selection hook: the
 * path an analyst takes with the keyboard.
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, act, cleanup, waitFor, within } from '@testing-library/react';
import * as THREE from 'three';
import type { GraphData } from '../../../graph/managers/graphDataManager';
import { node } from '../../../graph/explore/__tests__/fixtures';

const h = vi.hoisted(() => ({ emit: null as null | ((d: unknown) => void) }));
vi.mock('../../../graph/managers/graphDataManager', () => ({
  graphDataManager: { nodeIdMap: new Map(), onGraphDataChange: (l: (d: unknown) => void) => { h.emit = l; return () => { h.emit = null; }; } },
}));
vi.mock('../../../visualisation/memoryCloud/MemoryExplorerPanel', () => ({ default: () => null }));

import { RightDrawer } from '../RightDrawer';
import { useControlCenterUI } from '../../state/useControlCenterUI';
import { useGraphSelection } from '../../../graph/hooks/useGraphSelection';
import { clearAllFilters } from '../../../graph/explore/exploreStore';
import { setSharedNodeIdToIndexMap } from '../../../graph/contexts/NodePositionContext';
import { ROW_HEIGHT } from '../../../graph/explore/ResultsTable';

/** 200 robots, each linked to the hub (id 0); robot 7 carries a definition. */
function graph(definition: string): GraphData {
  const nodes = [node(0, 'Hub', { type: 'page', domain: 'ai' })];
  const edges = [];
  for (let i = 1; i <= 200; i++) {
    nodes.push(node(i, `Robot ${i}`, { type: 'page', domain: 'robotics', ...(i === 7 ? { definition } : {}) }));
    edges.push({ id: `e${i}`, source: String(i), target: '0', edgeType: 'relatedTo' });
  }
  return { nodes, edges } as unknown as GraphData;
}

const camera = new THREE.PerspectiveCamera();
const positions = { current: null };
const noCounts = new Map<string, number>();

function Scene({ data }: { data: GraphData }) {
  const index = React.useMemo(() => new Map(data.nodes.map((n, i) => [String(n.id), i])), [data]);
  React.useEffect(() => { setSharedNodeIdToIndexMap(index); }, [index]);
  useGraphSelection({ graphData: data, nodeIdToIndexMap: index, nodePositionsRef: positions, connectionCountMap: noCounts, camera });
  return null;
}

async function show(data: GraphData) {
  const ui = (d: GraphData) => <><Scene data={d} /><RightDrawer /></>;
  const view = render(ui(data));
  act(() => useControlCenterUI.getState().openDrawer('explore'));
  await act(async () => { h.emit!(data); await Promise.resolve(); });
  return async (d: GraphData) => {
    view.rerender(ui(d));
    await act(async () => { h.emit!(d); await Promise.resolve(); });
  };
}

const grid = () => screen.getByRole('grid', { hidden: true });
const active = () => within(grid()).getAllByRole('row', { hidden: true }).find((r) => r.getAttribute('aria-selected') === 'true');
const fetchSpy = vi.fn();

beforeEach(() => {
  vi.stubGlobal('fetch', fetchSpy);
  fetchSpy.mockClear();
  useControlCenterUI.setState({ drawerTab: null, previousDrawerTab: null });
  act(() => clearAllFilters());
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

describe('from the results to a node and back', () => {
  it('searches, moves to a row with the arrows and opens it with Enter', async () => {
    await show(graph('A seventh robot.'));
    const box = within(screen.getByTestId('explore-panel')).getByRole('searchbox');
    fireEvent.change(box, { target: { value: 'robot 7' } });
    // No wait for the debounce: the arrow key applies the query itself.
    fireEvent.keyDown(box, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(grid());
    expect(grid()).toHaveAttribute('aria-rowcount', '12'); // header + Robot 7 and 70 to 79
    const opened: unknown[] = [];
    const on = (e: Event) => opened.push((e as CustomEvent).detail);
    window.addEventListener('visionclaw:search', on);
    expect(active()).toHaveTextContent('Robot 7');
    fireEvent.keyDown(grid(), { key: 'ArrowDown' });
    fireEvent.keyDown(grid(), { key: 'ArrowDown' });
    expect(active()).toHaveTextContent('Robot 71');
    expect(opened).toEqual([]); // the arrows only move the highlight
    fireEvent.keyDown(grid(), { key: 'Enter' });
    window.removeEventListener('visionclaw:search', on);
    expect(opened).toEqual([{ nodeId: '71' }]);
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    expect(screen.getByRole('heading', { name: 'Robot 71' })).toBeInTheDocument();
    expect(fetchSpy).not.toHaveBeenCalled(); // choosing a node tells no other site its name
    // the selection is Robot 71 and the hub, yet the list is still the query's
    expect(grid()).toHaveAttribute('aria-rowcount', '12');
  });

  it('returns to the same query, row and scroll position', async () => {
    await show(graph('x'));
    act(() => grid().focus());
    fireEvent.keyDown(grid(), { key: 'End' });
    const top = grid().scrollTop;
    expect(top).toBeGreaterThan(150 * ROW_HEIGHT);
    fireEvent.scroll(grid());
    const row = active()!.textContent;
    fireEvent.keyDown(grid(), { key: 'Enter' });
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    grid().scrollTop = 0; // Chromium does this to a hidden element, and reports it
    fireEvent.scroll(grid());
    screen.getByRole('button', { name: 'Back to results' }).focus(); // as a key or a real click does
    fireEvent.click(screen.getByRole('button', { name: 'Back to results' }));
    expect(useControlCenterUI.getState().drawerTab).toBe('explore');
    expect(grid().scrollTop).toBe(top);
    expect(active()!.textContent).toBe(row);
    await waitFor(() => expect(document.activeElement).toBe(grid()));
  });

  it('keeps Explore open when the graph is replaced, and updates the node detail', async () => {
    const replace = await show(graph('Old definition.'));
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { nodeId: '7' } })); });
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    act(() => useControlCenterUI.getState().openDrawer('explore'));
    await replace(graph('New definition.'));
    expect(useControlCenterUI.getState().drawerTab).toBe('explore');
    expect(screen.getByTestId('node-detail-panel')).toHaveTextContent('New definition.');
    expect(screen.getByTestId('node-detail-panel')).not.toHaveTextContent('Old definition.');
  });

  it('asking for the selected node shows it again, also after an agent marker took the panel', async () => {
    await show(graph('x'));
    const ask = () => act(() => { window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { nodeId: '7' } })); });
    ask();
    act(() => useControlCenterUI.getState().openDrawer('explore'));
    ask();
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
      detail: { nodeId: '2147483655', label: 'Scout', metadata: { node_type: 'agent' } } })); });
    expect(screen.getByRole('heading', { name: 'Scout' })).toBeInTheDocument();
    act(() => useControlCenterUI.getState().openDrawer('explore'));
    ask();
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    expect(screen.getByRole('heading', { name: 'Robot 7' })).toBeInTheDocument();
  });

  it('lists every node with no filter, but puts only the rows in view in the page', async () => {
    await show(graph('x'));
    expect(grid()).toHaveAttribute('aria-rowcount', '202');
    expect(within(grid()).getAllByRole('row').length).toBeLessThan(20);
    expect(within(grid()).getAllByRole('row')[1]).toHaveTextContent('Hub'); // most links first
  });
});
