/**
 * Lasting pins from the desktop (critic-2), over the server's existing nodePin and
 * nodeUnpin frames.
 *
 * The state changes only when the server acknowledges. A pin belongs to the shared
 * layout, not to this browser, and the server does not list its pins, so `pinned`
 * holds only what this page has had acknowledged. Unpin is therefore offered for
 * any node: it may have been pinned before a reload, or by someone else.
 */
import { create } from 'zustand';
import { webSocketService } from '../../../store/websocketStore';
import type { LayoutWriteRefusedMessage } from '../../../types/websocketTypes';
import { graphDataManager } from '../managers/graphDataManager';
import { sharedNodeIdToIndexMap, sharedNodePositions } from '../contexts/NodePositionContext';

export type PinAction = 'nodePin' | 'nodeUnpin';
export interface Vec3 { x: number; y: number; z: number }

/** How long to wait for an answer before saying there was none. */
export const ACK_TIMEOUT_MS = 8_000;

interface PinState {
  /** Wire ids this page has had acknowledged as pinned. */
  pinned: ReadonlySet<number>;
  /**
   * The pinned ids whose acknowledgement predates a lost connection. The server keeps
   * pins in memory, so a restart drops them without a word. They stay in `pinned` so
   * that Unpin all still releases them if they did survive.
   */
  unconfirmed: ReadonlySet<number>;
  /** Requests waiting for an answer, by wire id. */
  pending: ReadonlyMap<number, PinAction>;
  /** Why the last request failed, by wire id. */
  problems: ReadonlyMap<number, string>;
}

export const usePinStore = create<PinState>(() => ({ pinned: new Set(), unconfirmed: new Set(), pending: new Map(), problems: new Map() }));

const timers = new Map<number, ReturnType<typeof setTimeout>>();
let listening = false;

const without = <V,>(m: ReadonlyMap<number, V>, id: number): Map<number, V> => {
  const out = new Map(m);
  out.delete(id);
  return out;
};

function settle(id: number, change: (s: PinState) => Partial<PinState>): void {
  clearTimeout(timers.get(id));
  timers.delete(id);
  usePinStore.setState((s) => ({ pending: without(s.pending, id), problems: without(s.problems, id), ...change(s) }));
}

const fail = (id: number, why: string) => settle(id, (s) => ({ problems: new Map(s.problems).set(id, why) }));

function onMessage(message: { type: string; data?: unknown }): void {
  if (message.type === 'nodePinAck' || message.type === 'nodeUnpinAck') {
    const id = (message.data as { nodeId?: unknown } | undefined)?.nodeId;
    if (typeof id !== 'number') return;
    settle(id, (s) => {
      const pinned = new Set(s.pinned);
      if (message.type === 'nodePinAck') pinned.add(id); else pinned.delete(id);
      const unconfirmed = new Set(s.unconfirmed);
      unconfirmed.delete(id);
      return { pinned, unconfirmed };
    });
  } else if (message.type === 'layoutWriteRefused') {
    const { action, nodeId, message: why } = message.data as LayoutWriteRefusedMessage['data'];
    if (action !== 'nodePin' && action !== 'nodeUnpin') return;
    // A refusal is about the caller's role; without an id it answers everything waiting.
    for (const id of nodeId === null ? [...usePinStore.getState().pending.keys()] : [nodeId]) fail(id, why);
  }
}

function request(action: PinAction, id: number, data: object): void {
  if (!webSocketService.isReady()) {
    // Never queued: a pin sent on reconnect would hold the node at an old position.
    fail(id, 'Not connected to the server. Try again once it is back.');
    return;
  }
  if (!listening) {
    listening = true;
    webSocketService.onMessage((m) => onMessage(m as { type: string; data?: unknown }));
    webSocketService.onConnectionStatusChange((connected) => {
      if (!connected) usePinStore.setState((s) => ({ unconfirmed: s.pinned }));
    });
  }
  settle(id, (s) => ({ pending: new Map(s.pending).set(id, action) }));
  timers.set(id, setTimeout(() => fail(id, 'The server did not answer. The node may not have changed.'), ACK_TIMEOUT_MS));
  webSocketService.sendMessage(action, data);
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
    fail(id, 'The node has no position yet. Try again once the graph is drawn.');
    return;
  }
  request('nodePin', id, { nodeId: id, position });
}

export function unpinNode(nodeId: string): void {
  const id = wireIdOf(nodeId);
  if (id !== null) request('nodeUnpin', id, { nodeId: id });
}

/** Release every pin made from this page, including those whose node has since left the graph. */
export function unpinAll(): void {
  const { pinned, pending } = usePinStore.getState();
  for (const id of pinned) if (!pending.has(id)) request('nodeUnpin', id, { nodeId: id });
}

export interface NodePin { known: boolean; status: string; pending: PinAction | null; problem: string | null; pinnedCount: number }

/** One node's pin state. `known` is false for selections the server has no node for (agent markers). */
export function useNodePin(nodeId: string | null): NodePin {
  const { pinned, unconfirmed, pending, problems } = usePinStore();
  const id = nodeId === null ? null : wireIdOf(nodeId);
  const waiting = (id !== null && pending.get(id)) || null;
  const status = waiting === 'nodePin' ? 'Pinning…'
    : waiting === 'nodeUnpin' ? 'Unpinning…'
      : id === null || !pinned.has(id) ? ''
        : unconfirmed.has(id) ? 'Pinned before the connection dropped; it may no longer be held' : 'Pinned here';
  return {
    known: id !== null,
    status,
    pending: waiting,
    problem: (id !== null && problems.get(id)) || null,
    pinnedCount: pinned.size,
  };
}
