/**
 * Lasting pins from the desktop (critic-2), over the server's existing nodePin and
 * nodeUnpin frames.
 *
 * The state changes only when the server acknowledges. A pin belongs to the shared
 * layout, not to this browser, and the server does not list its pins, so `pinned`
 * holds only what this page has had acknowledged. Unpin is therefore offered for
 * any node: it may have been pinned before a reload, or by someone else.
 *
 * Everything here goes by page, not by number. The server keeps a pin on its page when the graph
 * changes and the page gets another number; a pin kept by number here would release someone else's.
 */
import { create } from 'zustand';
import { webSocketService } from '../../../store/websocketStore';
import type { LayoutWriteRefusedMessage } from '../../../types/websocketTypes';
import { graphDataManager } from '../managers/graphDataManager';
import { pageNameOf, pageOf } from '../managers/dataManager/topology';
import type { GraphData } from '../managers/graphWorkerProxy';
import { sharedNodeIdToIndexMap, sharedNodePositions } from '../contexts/NodePositionContext';

export type PinAction = 'nodePin' | 'nodeUnpin';
export interface Vec3 { x: number; y: number; z: number }

/** How long to wait for an answer before saying there was none. */
export const ACK_TIMEOUT_MS = 8_000;

interface PinState {
  /** Pages this browser has had acknowledged as pinned. */
  pinned: ReadonlySet<string>;
  /**
   * The pinned pages whose acknowledgement predates a lost connection, or that were missing from
   * the graph since. The server keeps pins in memory, so a restart drops them without a word, and
   * it ends the pin of a page that leaves the graph; from here such a page looks the same as one
   * a filter hides. They stay in `pinned` so that Unpin all still releases them if they survived.
   */
  unconfirmed: ReadonlySet<string>;
  /** Requests waiting for an answer, by page. */
  pending: ReadonlyMap<string, PinAction>;
  /** Why the last request failed, by page. */
  problems: ReadonlyMap<string, string>;
}

export const usePinStore = create<PinState>(() => ({ pinned: new Set(), unconfirmed: new Set(), pending: new Map(), problems: new Map() }));

/** Which page has which number, in the graph as last read. */
let pageOfId = new Map<number, string>();
let idOfPage = new Map<string, number>();
/** The pages the server knows by name: a request names them, as their number may have changed. */
let named = new Set<string>();
/**
 * What a request was about: the answer names the number it was sent with. Kept when we stop
 * waiting, so that a late answer still finds its page; an answer to nothing asked here is ignored.
 */
const asked = new Map<number, { page: string; action: PinAction }>();
const timers = new Map<string, ReturnType<typeof setTimeout>>();
let listening = false;

const without = <K, V>(m: ReadonlyMap<K, V>, key: K): Map<K, V> => {
  const out = new Map(m);
  out.delete(key);
  return out;
};

graphDataManager.onGraphDataChange((graph: GraphData) => {
  pageOfId = new Map();
  idOfPage = new Map();
  named = new Set();
  for (const node of graph.nodes) {
    const id = graphDataManager.nodeIdMap.get(String(node.id));
    if (id === undefined) continue;
    pageOfId.set(id, pageOf(node));
    idOfPage.set(pageOf(node), id);
    if (pageNameOf(node) !== undefined) named.add(pageOf(node));
  }
  usePinStore.setState((s) => ({
    unconfirmed: new Set([...s.unconfirmed, ...[...s.pinned].filter((page) => !idOfPage.has(page))]),
  }));
});

const pageWith = (id: number): string => pageOfId.get(id) ?? String(id);

function settle(page: string, change: (s: PinState) => Partial<PinState>): void {
  clearTimeout(timers.get(page));
  timers.delete(page);
  usePinStore.setState((s) => ({ pending: without(s.pending, page), problems: without(s.problems, page), ...change(s) }));
}

const unpinned = (page: string) => (s: PinState): Partial<PinState> => {
  const pinned = new Set(s.pinned);
  pinned.delete(page);
  const unconfirmed = new Set(s.unconfirmed);
  unconfirmed.delete(page);
  return { pinned, unconfirmed };
};

const forget = (page: string) => { for (const [id, about] of asked) if (about.page === page) asked.delete(id); };

const fail = (page: string, why: string) => settle(page, (s) => ({ problems: new Map(s.problems).set(page, why) }));

function onMessage(message: { type: string; data?: unknown }): void {
  if (message.type === 'nodePinAck' || message.type === 'nodeUnpinAck') {
    const id = (message.data as { nodeId?: unknown } | undefined)?.nodeId;
    if (typeof id !== 'number') return;
    const about = asked.get(id);
    // The answer to an earlier request about the same node says nothing about the one waiting.
    if (about === undefined || message.type !== `${about.action}Ack`) return;
    const { page } = about;
    forget(page);
    settle(page, (s) => {
      const pinned = new Set(s.pinned);
      if (message.type === 'nodePinAck') pinned.add(page); else pinned.delete(page);
      const unconfirmed = new Set(s.unconfirmed);
      unconfirmed.delete(page);
      return { pinned, unconfirmed };
    });
  } else if (message.type === 'layoutWriteRefused') {
    const { action, nodeId, message: why, requires } = message.data as LayoutWriteRefusedMessage['data'];
    if (action !== 'nodePin' && action !== 'nodeUnpin') return;
    // A refusal is about the caller's role; without an id it answers everything waiting.
    const pages = nodeId === null ? [...usePinStore.getState().pending.keys()] : [asked.get(nodeId)].map((about) => (about?.action === action ? about.page : undefined));
    for (const page of pages) {
      if (page === undefined) continue;
      forget(page);
      // Of a page that is not shown here, the server knows no pin of ours: nothing is left to release.
      if (action === 'nodeUnpin' && requires === 'page_in_graph' && !idOfPage.has(page)) settle(page, unpinned(page));
      else fail(page, why);
    }
  }
}

function request(action: PinAction, id: number, position?: Vec3, page = pageWith(id)): void {
  if (!webSocketService.isReady()) {
    // Never queued: a pin sent on reconnect would hold the node at an old position.
    fail(page, 'Not connected to the server. Try again once it is back.');
    return;
  }
  if (!listening) {
    listening = true;
    webSocketService.onMessage((m) => onMessage(m as { type: string; data?: unknown }));
    webSocketService.onConnectionStatusChange((connected) => {
      if (connected) return;
      asked.clear(); // the answers went with the connection
      usePinStore.setState((s) => ({ unconfirmed: s.pinned }));
    });
  }
  settle(page, (s) => ({ pending: new Map(s.pending).set(page, action) }));
  forget(page);
  asked.set(id, { page, action });
  timers.set(page, setTimeout(() => fail(page, 'The server did not answer. The node may not have changed.'), ACK_TIMEOUT_MS));
  webSocketService.sendMessage(action, { nodeId: id, ...((named.has(page) || !idOfPage.has(page)) && { metadataId: page }), ...(position && { position }) });
}

/** The id the server knows a node by, or null when the graph does not hold it. */
export const wireIdOf = (nodeId: string): number | null => graphDataManager.nodeIdMap.get(nodeId) ?? null;

/** Where the node is drawn now, which is where the user sees it. */
export function drawnPosition(nodeId: string): Vec3 | null {
  const at = sharedNodeIdToIndexMap.get(nodeId);
  if (at === undefined || !sharedNodePositions || at * 3 + 2 >= sharedNodePositions.length) return null;
  const [x, y, z] = sharedNodePositions.subarray(at * 3, at * 3 + 3);
  return Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z) ? { x, y, z } : null;
}

export function pinNode(nodeId: string): void {
  const id = wireIdOf(nodeId);
  if (id === null) return;
  const position = drawnPosition(nodeId);
  if (!position) {
    fail(pageWith(id), 'The node has no position yet. Try again once the graph is drawn.');
    return;
  }
  request('nodePin', id, position);
}

export function unpinNode(nodeId: string): void {
  const id = wireIdOf(nodeId);
  if (id !== null) request('nodeUnpin', id);
}

/** A number for the answer to name a page by that has none here. No node gets as high. */
const absentId = (index: number): number => 0xffff_ffff - index;

/**
 * Release every pin made from this browser. A page that is not shown here is asked for by its name:
 * it may be hidden from us now, and the server lets everybody take off their own pin.
 */
export function unpinAll(): void {
  const { pinned, pending } = usePinStore.getState();
  [...pinned].forEach((page, index) => {
    if (!pending.has(page)) request('nodeUnpin', idOfPage.get(page) ?? absentId(index), undefined, page);
  });
}

/**
 * The person has changed: forget what the former one pinned and asked for, and wait for no answer to it.
 * The server keeps the pins, which hold the shared layout.
 */
export function forgetPins(): void {
  timers.forEach(clearTimeout);
  timers.clear();
  asked.clear();
  usePinStore.setState({ pinned: new Set(), unconfirmed: new Set(), pending: new Map(), problems: new Map() });
}

export interface NodePin { known: boolean; status: string; pending: PinAction | null; problem: string | null; pinnedCount: number }

/** One node's pin state. `known` is false for selections the server has no node for (agent markers). */
export function useNodePin(nodeId: string | null): NodePin {
  const { pinned, unconfirmed, pending, problems } = usePinStore();
  const id = nodeId === null ? null : wireIdOf(nodeId);
  const page = id === null ? null : pageWith(id);
  const waiting = (page !== null && pending.get(page)) || null;
  const status = waiting === 'nodePin' ? 'Pinning…'
    : waiting === 'nodeUnpin' ? 'Unpinning…'
      : page === null || !pinned.has(page) ? ''
        : unconfirmed.has(page) ? 'Pinned earlier; it may no longer be held' : 'Pinned here';
  return {
    known: id !== null,
    status,
    pending: waiting,
    problem: (page !== null && problems.get(page)) || null,
    pinnedCount: pinned.size,
  };
}
