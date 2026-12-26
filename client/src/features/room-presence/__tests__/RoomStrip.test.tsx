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
import { useControlCenterUI } from '../../control-center/state/useControlCenterUI';
import { useControlCenterHotkeys } from '../../control-center/hooks/useControlCenterHotkeys';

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
  useRoomStore.setState({ status: 'out', notice: null, participants: [], heads: new Map(), offView: new Set() });
  useControlCenterUI.setState({ cornerPanel: { left: null, right: null } });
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

  it('can be given up while the answer is still awaited, and while the connection is down', () => {
    render(<RoomStrip />);
    fireEvent.click(screen.getByTestId('room-chip'));
    fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(h.sent.at(-1)).toEqual(['roomLeave', {}]);
    expect(useRoomStore.getState().status).toBe('out');

    // Cancelled while the socket is down: nothing is asked for when it comes back.
    fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
    hear('roomJoined', { room: DEFAULT_ROOM });
    h.open = false;
    act(() => h.status.forEach((l) => l(false)));
    // Nor is the leaving queued, to be sent late: the server has ended the seat with the socket.
    h.sent = [];
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    h.open = true;
    act(() => h.status.forEach((l) => l(true)));
    expect(h.sent).toEqual([]);
  });

  it('stops waiting for a server that does not answer', () => {
    vi.useFakeTimers();
    try {
      render(<RoomStrip />);
      fireEvent.click(screen.getByTestId('room-chip'));
      fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
      act(() => { vi.advanceTimersByTime(20_000); });
      expect(useRoomStore.getState().status).toBe('out');
      expect(h.sent.at(-1)).toEqual(['roomLeave', {}]);
      expect(screen.getByRole('alert').textContent).toMatch(/did not answer/);
      // A join that was answered is left alone.
      fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
      hear('roomJoined', { room: DEFAULT_ROOM });
      act(() => { vi.advanceTimersByTime(60_000); });
      expect(useRoomStore.getState().status).toBe('in');
    } finally {
      vi.useRealTimers();
    }
  });

  it('leaves when another tab signs out or signs in as somebody else', () => {
    const elsewhere = (key: string | null, newValue: string | null) =>
      act(() => { window.dispatchEvent(new StorageEvent('storage', { key, newValue })); });
    render(<RoomStrip />);
    joinRoom();
    elsewhere('nostr_user', JSON.stringify({ pubkey: 'b'.repeat(64) }));
    elsewhere('something.else', null);
    expect(useRoomStore.getState().status).toBe('in');
    for (const value of [null, JSON.stringify({ pubkey: 'e'.repeat(64) })]) {
      elsewhere('nostr_user', value);
      expect(useRoomStore.getState().status).toBe('out');
      expect(h.sent.at(-1)).toEqual(['roomLeave', {}]);
      fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
      hear('roomJoined', { room: DEFAULT_ROOM });
    }
    elsewhere(null, null);
    expect(useRoomStore.getState().status).toBe('out');
  });

  it('does not take an agent marker for the node that has its number', () => {
    render(<RoomStrip />);
    joinRoom();
    selected('7');
    h.sent = [];
    act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId: '7', metadata: { node_type: 'agent' } } }));
    });
    expect(h.sent).toEqual([['roomState', { selected: null, held: [] }]]);
  });

  it('offers no way to a node this view does not draw', () => {
    const went: unknown[] = [];
    const onFocus = (e: Event) => went.push((e as CustomEvent).detail);
    window.addEventListener(ROOM_FOCUS_EVENT, onFocus);
    render(<RoomStrip />);
    joinRoom();
    hear('roomParticipants', { participants: [{ did: ADA, name: 'Ada', surface: 'desk', selected: 7 }] });
    act(() => useRoomStore.setState({ offView: new Set([7]) }));
    const ada = screen.getByRole('button', { name: /^Ada.*Selected Orbital mechanics, hidden in your view/ }) as HTMLButtonElement;
    expect(ada.disabled).toBe(true);
    fireEvent.click(ada);
    expect(went).toEqual([]);
    window.removeEventListener(ROOM_FOCUS_EVENT, onFocus);
  });

  it('tells people apart on the chip by more than colour', () => {
    render(<RoomStrip />);
    joinRoom();
    hear('roomParticipants', { participants: [
      { did: ADA, name: 'Chidi Okafor', surface: 'desk' },
      { did: BOB, name: 'Dora', surface: 'desk' },
      { did: `did:nostr:${'d'.repeat(62)}42`, name: '', surface: 'headset' },
    ] });
    const chip = screen.getByTestId('room-chip');
    expect([...chip.querySelectorAll('[data-initials]')].map((el) => el.textContent)).toEqual(['CO', 'D', '42']);
    expect(chip.textContent).toContain('3');
    expect(chip.getAttribute('aria-label')).toBe('Shared room, 3 others here');
  });

  it('keeps a typed name while another panel has its place', () => {
    render(<RoomStrip />);
    fireEvent.click(screen.getByTestId('room-chip'));
    fireEvent.change(screen.getByLabelText(/Your name/), { target: { value: 'Ro' } });
    act(() => useControlCenterUI.getState().setCornerPanel('right', 'kpi'));
    expect(screen.queryByLabelText(/Your name/)).toBeNull();
    fireEvent.click(screen.getByTestId('room-chip'));
    expect((screen.getByLabelText(/Your name/) as HTMLInputElement).value).toBe('Ro');
  });

  it('closes on Escape, says it is open, and keeps the legend out from under it', () => {
    const Keys = () => { useControlCenterHotkeys(); return null; };
    render(<><Keys /><RoomStrip /></>);
    const chip = screen.getByTestId('room-chip');
    fireEvent.click(chip);
    const panel = screen.getByRole('region', { name: 'Shared room' });
    expect(chip.getAttribute('aria-controls')).toBe(panel.id);
    // Tab from the chip goes into the panel it opened.
    expect(chip.compareDocumentPosition(panel) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(useControlCenterUI.getState().cornerPanel.right).toBe('room');
    const name = screen.getByLabelText(/Your name/);
    name.focus();
    fireEvent.keyDown(name, { key: 'Escape' });
    expect(screen.queryByRole('region', { name: 'Shared room' })).toBeNull();
    expect(document.activeElement).toBe(chip);
    expect(useControlCenterUI.getState().cornerPanel.right).toBeNull();
  });
});
