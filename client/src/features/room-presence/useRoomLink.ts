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

    const onSelected = (event: Event): void => {
      const id = (event as CustomEvent<{ nodeId?: string } | null>).detail?.nodeId;
      // Agents and other markers are announced too; only a node of the graph has an id here.
      const node = id === undefined ? undefined : graphDataManager.nodeIdMap.get(String(id));
      useRoomStore.getState().setSelected(node ?? null);
    };
    window.addEventListener('visionclaw:node-selected', onSelected);
    offs.push(() => window.removeEventListener('visionclaw:node-selected', onSelected));

    return () => {
      useRoomStore.getState().leave();
      offs.forEach((off) => off());
      setRoomSocket(null);
    };
  }, []);
}
