/** Ties the room to the graph socket, the signed-in user and what they select. Mount once. */
import { useEffect } from 'react';
import { useWebSocketStore } from '../../store/websocketStore';
import { nostrAuth } from '../../services/nostrAuthService';
import { graphDataManager } from '../graph/managers/graphDataManager';
import { roomFrame, roomSocketChanged, setRoomSocket, useRoomStore } from './roomStore';

export function useRoomLink(): void {
  useEffect(() => {
    const ws = useWebSocketStore.getState();
    // `sendMessage` queues while the socket is down. Nothing of the room may be sent late: by then
    // its user may have left.
    const isOpen = () => {
      const { isConnected, socket } = useWebSocketStore.getState();
      return isConnected && socket?.readyState === WebSocket.OPEN;
    };
    setRoomSocket({ isOpen, send: (type, data) => useWebSocketStore.getState().sendMessage(type, data) });
    const offs = [
      ws.onMessage((message) => {
        // The server refused the drag, so the node is in nobody's hand.
        if (message.type === 'layoutWriteRefused') useRoomStore.getState().setHeld(null);
        roomFrame(message as { type?: string; data?: unknown });
      }),
      ws.onConnectionStatusChange((open) => roomSocketChanged(open)),
    ];

    let pubkey = nostrAuth.getCurrentUser()?.pubkey;
    offs.push(nostrAuth.onAuthStateChanged((state) => {
      if (state.user?.pubkey === pubkey) return;
      pubkey = state.user?.pubkey;
      useRoomStore.getState().leave();
    }));

    // Another tab's sign-out changes nothing here by itself, but its user has said they are done.
    const onStored = (event: StorageEvent): void => {
      if (event.key !== 'nostr_user' && event.key !== null) return;
      let stored: unknown;
      try { stored = JSON.parse(event.newValue ?? 'null')?.pubkey; } catch { stored = undefined; }
      if (stored !== pubkey) useRoomStore.getState().leave();
    };
    window.addEventListener('storage', onStored);
    offs.push(() => window.removeEventListener('storage', onStored));

    const onSelected = (event: Event): void => {
      const detail = (event as CustomEvent<{ nodeId?: string; metadata?: { node_type?: unknown } } | null>).detail;
      // An agent marker is announced the same way, and its number may also be a node's.
      const id = detail?.metadata?.node_type === 'agent' ? undefined : detail?.nodeId;
      const node = id === undefined ? undefined : graphDataManager.nodeIdMap.get(String(id));
      useRoomStore.getState().setSelected(node ?? null);
    };
    window.addEventListener('visionclaw:node-selected', onSelected);
    // The page selected has another number now: the others in the room follow the number.
    const onUpdated = (event: Event): void => {
      if ((event as CustomEvent<{ previousNodeId?: string } | null>).detail?.previousNodeId !== undefined) onSelected(event);
    };
    window.addEventListener('visionclaw:node-updated', onUpdated);
    offs.push(() => window.removeEventListener('visionclaw:node-selected', onSelected));
    offs.push(() => window.removeEventListener('visionclaw:node-updated', onUpdated));

    return () => {
      useRoomStore.getState().leave();
      offs.forEach((off) => off());
      setRoomSocket(null);
    };
  }, []);
}
