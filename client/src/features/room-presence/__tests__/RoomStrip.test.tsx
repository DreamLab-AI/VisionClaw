import React from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({
  user: { pubkey: 'b'.repeat(64) } as { pubkey: string } | undefined,
  authListeners: [] as Array<(s: unknown) => void>,
  messages: [] as Array<(m: unknown) => void>,
  status: [] as Array<(open: boolean) => void>,
  sent: [] as Array<[string, unknown]>,
  open: true,
}));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: {
    getCurrentUser: () => h.user,
    onAuthStateChanged: (l: (s: unknown) => void) => { h.authListeners.push(l); l({ authenticated: !!h.user, user: h.user }); return () => {}; },
  },
}));
vi.mock('../../../store/websocketStore', () => ({
  useWebSocketStore: {
    getState: () => ({
      isConnected: h.open,
      socket: { readyState: 1 },
      sendMessage: (type: string, data: unknown) => h.sent.push([type, data]),
      onMessage: (l: (m: unknown) => void) => { h.messages.push(l); return () => {}; },
      onConnectionStatusChange: (l: (open: boolean) => void) => { h.status.push(l); l(h.open); return () => {}; },
    }),
  },
}));
vi.mock('../../graph/managers/graphDataManager', () => ({
  graphDataManager: {
    nodeIdMap: new Map([['7', 7]]),
    reverseNodeIds: new Map([[7, '7']]),
    getLastGraphData: () => ({ nodes: [{ id: '7', label: 'Orbital mechanics' }], edges: [] }),
    onGraphDataChange: () => () => {},
  },
}));

import { RoomStrip } from '../RoomStrip';
import { ROOM_FOCUS_EVENT } from '../roomFocus';
import { DEFAULT_ROOM, useRoomStore } from '../roomStore';

const ADA = `did:nostr:${'a'.repeat(64)}`;
const BOB = `did:nostr:${'c'.repeat(64)}`;
const hear = (type: string, data: unknown) => act(() => h.messages.forEach((l) => l({ type, data })));
const selected = (nodeId: string) =>
  act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId } })); });
const joinRoom = () => {
  fireEvent.click(screen.getByTestId('room-chip'));
  fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
  hear('roomJoined', { room: DEFAULT_ROOM });
};

beforeEach(() => {
  h.user = { pubkey: 'b'.repeat(64) };
  h.authListeners = []; h.messages = []; h.status = []; h.sent = [];
  localStorage.clear();
  useRoomStore.setState({ status: 'out', notice: null, participants: [], heads: new Map() });
});

describe('RoomStrip', () => {
  it('is not there for a signed-out visitor', () => {
    h.user = undefined;
    render(<RoomStrip />);
    expect(screen.queryByTestId('room-chip')).toBeNull();
  });

  it('shares nothing until Join is pressed', () => {
    render(<RoomStrip />);
    selected('7');
    fireEvent.click(screen.getByTestId('room-chip'));
    expect(h.sent).toEqual([]);
    fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
    expect(h.sent).toEqual([['roomJoin', { room: DEFAULT_ROOM, name: '' }]]);
    hear('roomJoined', { room: DEFAULT_ROOM });
    expect(h.sent[1]).toEqual(['roomState', { selected: 7, held: [] }]);
    // A marker that is not a node of the graph counts as no selection.
    selected('agent-1');
    expect(h.sent[2]).toEqual(['roomState', { selected: null, held: [] }]);
  });

  it('lists who is here and takes the camera to their node or head', () => {
    const went: unknown[] = [];
    const onFocus = (e: Event) => went.push((e as CustomEvent).detail);
    window.addEventListener(ROOM_FOCUS_EVENT, onFocus);
    render(<RoomStrip />);
    joinRoom();
    hear('roomParticipants', { participants: [
      { did: ADA, name: 'Ada', surface: 'desk', selected: 7 },
      { did: BOB, name: '', surface: 'headset' },
      { did: `did:nostr:${'d'.repeat(64)}`, name: 'Eve', surface: 'desk', held: [99] },
    ] });
    hear('roomHeads', { heads: [{ did: BOB, position: [1, 2, 3] }] });
    fireEvent.click(screen.getByRole('button', { name: /^Ada.*at a desk.*Selected Orbital mechanics/ }));
    fireEvent.click(screen.getByRole('button', { name: /^XR User cccc.*in a headset/ }));
    expect(went).toEqual([{ node: 7 }, { position: [1, 2, 3] }]);
    const eve = screen.getByRole('button', { name: /^Eve.*not in your view/ }) as HTMLButtonElement;
    expect(eve.disabled).toBe(true);
    window.removeEventListener(ROOM_FOCUS_EVENT, onFocus);
  });

  it('leaves when asked and when the user signs out', () => {
    render(<RoomStrip />);
    joinRoom();
    fireEvent.click(screen.getByRole('button', { name: 'Leave' }));
    expect(h.sent.at(-1)).toEqual(['roomLeave', {}]);
    fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
    hear('roomJoined', { room: DEFAULT_ROOM });
    h.user = undefined;
    act(() => h.authListeners.forEach((l) => l({ authenticated: false })));
    expect(h.sent.at(-1)).toEqual(['roomLeave', {}]);
    expect(useRoomStore.getState().status).toBe('out');
  });

  it('lets go of a node the server would not let the user move', () => {
    render(<RoomStrip />);
    joinRoom();
    act(() => useRoomStore.getState().setHeld(7));
    expect(h.sent.at(-1)).toEqual(['roomState', { selected: null, held: [7] }]);
    hear('layoutWriteRefused', {});
    expect(h.sent.at(-1)).toEqual(['roomState', { selected: null, held: [] }]);
  });
});
