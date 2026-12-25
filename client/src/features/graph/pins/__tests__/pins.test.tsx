/** Pins wait for the server's word, from the panel and from the menu (critic-2). */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, act, cleanup, fireEvent, within, waitFor } from '@testing-library/react';

const ws = vi.hoisted(() => ({
  ready: true,
  sent: [] as Array<[string, unknown]>,
  handlers: [] as Array<(m: unknown) => void>,
  status: [] as Array<(connected: boolean) => void>,
  graph: [] as Array<(g: unknown) => void>,
}));
vi.mock('../../../../store/websocketStore', () => ({
  webSocketService: {
    isReady: () => ws.ready,
    sendMessage: (type: string, data: unknown) => { ws.sent.push([type, data]); },
    onMessage: (h: (m: unknown) => void) => { ws.handlers.push(h); return () => {}; },
    onConnectionStatusChange: (h: (c: boolean) => void) => { ws.status.push(h); h(true); return () => {}; },
  },
}));
vi.mock('../../managers/graphDataManager', () => ({
  graphDataManager: { nodeIdMap: new Map([['7', 7], ['8', 8]]), onGraphDataChange: (h: (g: unknown) => void) => { ws.graph.push(h); return () => {}; }, mergeGraphData: vi.fn(async () => ({ nodesAdded: 1, edgesAdded: 0 })) },
}));
const api = vi.hoisted(() => ({ relations: vi.fn(), expand: vi.fn() }));
vi.mock('../../../../api/graphExpandApi', () => ({ fetchNodeRelations: api.relations, expandNode: api.expand }));

import { PinControls } from '../PinControls';
import { ACK_TIMEOUT_MS, pinNode, unpinNode, usePinStore } from '../pinStore';
import { NodeContextMenu } from '../../components/NodeContextMenu';
import { NodeDetailPanel } from '../../components/NodeDetailPanel';
import { setSharedNodeIdToIndexMap, setSharedNodePositions } from '../../contexts/NodePositionContext';

const answer = (type: string, data: object) => act(() => { ws.handlers.forEach((h) => h({ type, data })); });
/** The graph is read: the pages in the order of their numbers, from 7 on. */
const graphIs = (...pages: string[]) => act(() => { ws.graph.forEach((h) => h({ nodes: pages.map((metadataId, i) => ({ id: String(7 + i), metadataId, label: metadataId })), edges: [] })); });
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));

beforeEach(() => {
  ws.ready = true;
  ws.sent = [];
  usePinStore.setState({ pinned: new Set(), unconfirmed: new Set(), pending: new Map(), problems: new Map() });
  graphIs('loom', 'model');
  setSharedNodeIdToIndexMap(new Map([['7', 1], ['8', 0]]));
  setSharedNodePositions(new Float32Array([0, 0, 0, 1.5, -2, 3]));
  api.relations.mockReset().mockResolvedValue({ outgoing: [{ edgeType: 'relatedTo', label: 'related to', count: 3 }], incoming: [] });
  api.expand.mockReset().mockResolvedValue({ nodes: [], edges: [] });
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe('pin controls', () => {
  it('sends nodePin with the id and drawn position, and shows the pin only after the ack', () => {
    render(<PinControls nodeId="7" />);
    expect(screen.getByText(/moves the shared layout/)).toBeInTheDocument();
    click('Pin');
    expect(ws.sent).toEqual([['nodePin', { nodeId: 7, metadataId: 'loom', position: { x: 1.5, y: -2, z: 3 } }]]);
    expect(screen.getByRole('status')).toHaveTextContent('Pinning…');
    expect(usePinStore.getState().pinned.size).toBe(0);
    click('Pin'); // still waiting: not sent twice
    expect(ws.sent).toHaveLength(1);
    answer('nodePinAck', { nodeId: 7 });
    expect(screen.getByRole('status')).toHaveTextContent('Pinned here');
  });

  it('unpins on the ack, and Unpin all releases every pin made here', () => {
    render(<PinControls nodeId="7" />);
    act(() => { pinNode('7'); pinNode('8'); });
    answer('nodePinAck', { nodeId: 7 });
    answer('nodePinAck', { nodeId: 8 });
    ws.sent = [];
    click('Unpin all (2)');
    expect(ws.sent).toEqual([['nodeUnpin', { nodeId: 7, metadataId: 'loom' }], ['nodeUnpin', { nodeId: 8, metadataId: 'model' }]]);
    expect(usePinStore.getState().pinned.size).toBe(2);
    answer('nodeUnpinAck', { nodeId: 7 });
    expect(screen.getByRole('status')).toHaveTextContent('');
    expect(screen.getByRole('button', { name: 'Unpin all (1)' })).toBeInTheDocument();
    answer('nodeUnpinAck', { nodeId: 8 });
    expect(screen.queryByRole('button', { name: /Unpin all/ })).toBeNull();
  });

  it("shows the server's refusal and leaves the node unpinned; a refused drag is not a pin's business", () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    answer('layoutWriteRefused', { action: 'nodeDragUpdate', nodeId: 7, message: 'drag refused', role: 'viewer', requires: 'editor' });
    expect(screen.queryByRole('alert')).toBeNull();
    answer('layoutWriteRefused', { action: 'nodePin', nodeId: 7, message: 'Pinning nodes needs the Editor role.', role: 'viewer', requires: 'editor' });
    expect(screen.getByRole('alert')).toHaveTextContent('Pinning nodes needs the Editor role.');
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(), pending: new Map() });
  });

  it('does not queue a pin while disconnected, and reports silence', () => {
    vi.useFakeTimers();
    render(<PinControls nodeId="7" />);
    ws.ready = false;
    click('Pin');
    expect(ws.sent).toEqual([]);
    expect(screen.getByRole('alert')).toHaveTextContent('Not connected');
    ws.ready = true;
    click('Pin');
    expect(screen.queryByRole('alert')).toBeNull();
    act(() => { vi.advanceTimersByTime(ACK_TIMEOUT_MS); });
    expect(screen.getByRole('alert')).toHaveTextContent('did not answer');
  });

  it('stops claiming a pin after the connection drops, but can still release it', () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    answer('nodePinAck', { nodeId: 7 });
    act(() => { ws.status.forEach((h) => h(false)); });
    act(() => { ws.status.forEach((h) => h(true)); });
    expect(screen.getByRole('status')).toHaveTextContent('it may no longer be held');
    expect(screen.getByRole('button', { name: 'Unpin all (1)' })).toBeInTheDocument();
    click('Pin');
    answer('nodePinAck', { nodeId: 7 });
    expect(screen.getByRole('status')).toHaveTextContent('Pinned here');
  });

  it('keeps a pin on its page when the page gets another number', () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    answer('nodePinAck', { nodeId: 7 });
    graphIs('new', 'loom');
    expect(screen.getByRole('status')).toHaveTextContent('');
    ws.sent = [];
    click('Unpin all (1)');
    expect(ws.sent).toEqual([['nodeUnpin', { nodeId: 8, metadataId: 'loom' }]]);
    answer('nodeUnpinAck', { nodeId: 8 });
    expect(usePinStore.getState().pinned.size).toBe(0);
  });

  it('takes an answer for the page that was asked about, whatever has its number by then', () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    graphIs('new', 'loom');
    answer('nodePinAck', { nodeId: 7 });
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(['loom']), pending: new Map() });
  });

  it('gives a late answer to the page it was asked about, and ignores one to nothing asked here', () => {
    vi.useFakeTimers();
    act(() => { pinNode('7'); pinNode('8'); });
    answer('nodePinAck', { nodeId: 8 });
    act(() => { vi.advanceTimersByTime(ACK_TIMEOUT_MS); });
    graphIs('model', 'loom');
    answer('nodePinAck', { nodeId: 7 });
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(['model', 'loom']), problems: new Map() });
    answer('nodeUnpinAck', { nodeId: 7 });
    expect(usePinStore.getState().pinned.size).toBe(2);
  });

  it('no longer vouches for the pin of a page that was missing for a while, but can release it', () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    answer('nodePinAck', { nodeId: 7 });
    graphIs('model');
    graphIs('loom', 'model');
    expect(screen.getByRole('status')).toHaveTextContent('it may no longer be held');
    ws.sent = [];
    click('Unpin all (1)');
    expect(ws.sent).toEqual([['nodeUnpin', { nodeId: 7, metadataId: 'loom' }]]);
  });

  it('releases its pin on a page that is not shown any more, by name and apart from every number in use', () => {
    render(<PinControls nodeId="7" />);
    act(() => { pinNode('7'); pinNode('8'); });
    answer('nodePinAck', { nodeId: 7 });
    answer('nodePinAck', { nodeId: 8 });
    graphIs('model');
    ws.sent = [];
    click('Unpin all (2)');
    expect(ws.sent).toEqual([['nodeUnpin', { nodeId: 0xffffffff, metadataId: 'loom' }], ['nodeUnpin', { nodeId: 7, metadataId: 'model' }]]);
    answer('nodeUnpinAck', { nodeId: 0xffffffff });
    expect(usePinStore.getState().pinned).toEqual(new Set(['model']));
  });

  it('forgets a pin on a page that is not shown when the server knows of none', () => {
    render(<PinControls nodeId="7" />);
    click('Pin');
    answer('nodePinAck', { nodeId: 7 });
    graphIs('model');
    click('Unpin all (1)');
    answer('layoutWriteRefused', { action: 'nodeUnpin', nodeId: 0xffffffff, message: 'not in the graph', role: 'editor', requires: 'page_in_graph' });
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(), pending: new Map(), problems: new Map() });
  });

  it('takes only an answer to the request that is waiting', () => {
    vi.useFakeTimers();
    act(() => { pinNode('7'); });
    act(() => { vi.advanceTimersByTime(ACK_TIMEOUT_MS); });
    act(() => { unpinNode('7'); });
    answer('nodePinAck', { nodeId: 7 });
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(), pending: new Map([['loom', 'nodeUnpin']]) });
    answer('nodeUnpinAck', { nodeId: 7 });
    expect(usePinStore.getState()).toMatchObject({ pinned: new Set(), pending: new Map() });
  });

  it('names no page for a node that has none', () => {
    act(() => { ws.graph.forEach((h) => h({ nodes: [{ id: '7', label: 'plain' }], edges: [] })); });
    act(() => { pinNode('7'); });
    expect(ws.sent).toEqual([['nodePin', { nodeId: 7, position: { x: 1.5, y: -2, z: 3 } }]]);
  });

  it('offers nothing for a selection the server has no node for', () => {
    const { container } = render(<PinControls nodeId="2147483655" />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe('the node menu', () => {
  const openFromPanel = async () => {
    render(<><NodeDetailPanel embedded /><NodeContextMenu /></>);
    act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: {
        nodeId: '7', label: 'Loom', connectionCount: 1,
        connections: [{ id: '8', label: 'Model', relation: null, direction: 'outgoing', provenance: null }],
      } }));
    });
    const opener = screen.getByRole('button', { name: 'Expand relations' });
    opener.focus();
    fireEvent.click(opener);
    await screen.findByRole('menuitem', { name: /related to/ });
    return opener;
  };
  const menu = () => screen.getByRole('menu', { name: 'Actions for Loom' });
  const key = (k: string) => fireEvent.keyDown(document.activeElement!, { key: k });

  it('goes with its page: withdrawn, or another page under its number', async () => {
    const is = (...labels: string[]) => act(() => { ws.graph.forEach((h) => h({ nodes: labels.map((label, i) => ({ id: String(7 + i), label })), edges: [] })); });
    await openFromPanel();
    is('Loom', 'Model');
    expect(menu()).toBeInTheDocument();
    is('Model');
    expect(screen.queryByRole('menu')).toBeNull();
  });

  it('opens from the panel with focus on the first item, and the arrow keys move through it', async () => {
    const opener = await openFromPanel();
    const [pin, unpin, expand] = within(menu()).getAllByRole('menuitem');
    expect(document.activeElement).toBe(pin);
    key('ArrowDown');
    expect(document.activeElement).toBe(unpin);
    key('End');
    expect(document.activeElement).toBe(expand);
    key('ArrowDown');
    expect(document.activeElement).toBe(pin);
    key('ArrowUp');
    expect(document.activeElement).toBe(expand);
    key('Escape');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  it('pins from the menu and stays open for the answer', async () => {
    await openFromPanel();
    fireEvent.click(within(menu()).getByRole('menuitem', { name: 'Pin' }));
    expect(ws.sent).toEqual([['nodePin', { nodeId: 7, metadataId: 'loom', position: { x: 1.5, y: -2, z: 3 } }]]);
    expect(within(menu()).getByRole('status')).toHaveTextContent('Pinning…');
    answer('nodePinAck', { nodeId: 7 });
    expect(within(menu()).getByRole('status')).toHaveTextContent('Pinned here');
  });

  it('still expands a relation, then closes and returns focus', async () => {
    const opener = await openFromPanel();
    fireEvent.click(within(menu()).getByRole('menuitem', { name: /related to/ }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    expect(api.expand).toHaveBeenCalledWith('7', { edgeType: 'relatedTo', direction: 'outgoing', limit: 25 });
    expect(document.activeElement).toBe(opener);
  });
});
