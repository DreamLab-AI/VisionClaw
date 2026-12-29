/**
 * The presence room this browser is in, if its user asked to be in one (ADR-2260).
 *
 * Joining goes over the graph socket, which is already signed in, so it never asks for a
 * signature. Until the server says `roomJoined` nothing about what the user is doing is sent, and
 * from the moment they leave nothing more is.
 *
 * A co-analysis question goes into the room only while its reader shows it there (ADR-2282, point
 * 7), by its identifier alone. Whatever ends the stay ends that too, a lost connection included:
 * they have to ask for it again. The server names it to those who may see it, and nothing here
 * knows or sends anything of a verdict.
 */
import { create } from 'zustand';
import type { Surface } from './personLook';

/** The room a headset opens unless told otherwise (`graph_scene.gd` DEFAULT_ROOM_URN). */
export const DEFAULT_ROOM = 'urn:visionclaw:room:sha256-12-deadbeefcafe';
const ROOM_ID = /^urn:visionclaw:room:sha256-12-[0-9a-f]{12}$/i;
const QUESTION_ID = /^urn:visionclaw:candidate:sha256-12-[0-9a-f]{12}$/;
export const isRoomId = (text: string): boolean => ROOM_ID.test(text);

export interface Participant {
  did: string;
  name: string;
  surface: Surface;
  selected: number | null;
  held: number[];
  /** The question they show the room that they have open. A server from before that never says. */
  candidate: string | null;
}

export type Position = [number, number, number];

export interface RoomSocket {
  isOpen(): boolean;
  send(type: string, data: unknown): void;
}

type Status = 'out' | 'joining' | 'in';

interface RoomState {
  status: Status;
  room: string;
  /** Why the last attempt or stay ended, for the user to read. */
  notice: string | null;
  participants: Participant[];
  heads: ReadonlyMap<string, Position>;
  /** Pointed-at nodes that this view has but does not draw: filtered, collapsed or switched off. */
  offView: ReadonlySet<number>;
  /** The question that this browser shows the room. */
  shownQuestion: string | null;

  join(room: string, name: string): void;
  leave(): void;
  setSelected(node: number | null): void;
  setHeld(node: number | null): void;
  /** Tell the room that this question is open here, or take that back. Only in a room. */
  showQuestion(id: string | null): void;
}

const REFUSALS: Record<string, string> = {
  not_admitted: 'You are not admitted to this room. An owner or admin can give you a role.',
  room_full: 'This room is full.',
  bad_room: 'That is not a room id.',
};
const ENDINGS: Record<string, string> = {
  not_admitted: 'You are no longer admitted to this room.',
  replaced: 'You joined from another window, so this one has left.',
  signed_out: 'You left the room because your sign-in changed.',
};
const TRY_AGAIN = 'The room could not be reached. Try again.';
const NO_ANSWER = 'The server did not answer. It may not have shared rooms.';
/** The server gives its own admission question five seconds. */
const ANSWER_MS = 15_000;

const NOBODY = { participants: [] as Participant[], heads: new Map<string, Position>(), shownQuestion: null };

// Not in the store: nothing is drawn from these.
let socket: RoomSocket | null = null;
let wanted: { room: string; name: string } | null = null;
let pointing: { selected: number | null; held: number[] } = { selected: null, held: [] };
let waiting: ReturnType<typeof setTimeout> | undefined;

const stopWaiting = (): void => clearTimeout(waiting);

/** Send a join. A server from before shared rooms ignores it, so the wait has an end. */
function ask(): void {
  stopWaiting();
  socket?.send('roomJoin', wanted);
  waiting = setTimeout(() => {
    useRoomStore.getState().leave();
    useRoomStore.setState({ notice: NO_ANSWER });
  }, ANSWER_MS);
}

/** Tell the room what this user is doing. An older server ignores the question. */
function tell(): void {
  const { shownQuestion } = useRoomStore.getState();
  socket?.send('roomState', { ...pointing, ...(shownQuestion !== null && { candidate: shownQuestion }) });
}

const nodeId = (v: unknown): number | null =>
  typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : null;

export function readParticipants(data: unknown): Participant[] {
  const list = (data as { participants?: unknown } | null)?.participants;
  if (!Array.isArray(list)) return [];
  return list.flatMap((p): Participant[] => {
    if (typeof p?.did !== 'string' || (p.surface !== 'desk' && p.surface !== 'headset')) return [];
    return [{
      did: p.did,
      name: typeof p.name === 'string' ? p.name : '',
      surface: p.surface,
      selected: nodeId(p.selected),
      held: Array.isArray(p.held) ? p.held.map(nodeId).filter((id: number | null) => id !== null) : [],
      candidate: typeof p.candidate === 'string' && QUESTION_ID.test(p.candidate) ? p.candidate : null,
    }];
  });
}

export function readHeads(data: unknown): Map<string, Position> {
  const list = (data as { heads?: unknown } | null)?.heads;
  const heads = new Map<string, Position>();
  if (!Array.isArray(list)) return heads;
  for (const h of list) {
    const p = h?.position;
    if (typeof h?.did === 'string' && Array.isArray(p) && p.length === 3 && p.every(Number.isFinite)) {
      heads.set(h.did, [p[0], p[1], p[2]]);
    }
  }
  return heads;
}

export const useRoomStore = create<RoomState>((set, get) => {
  const point = (next: typeof pointing): void => {
    pointing = next;
    if (get().status === 'in' && socket?.isOpen()) tell();
  };
  return {
    status: 'out',
    room: DEFAULT_ROOM,
    notice: null,
    offView: new Set<number>(),
    ...NOBODY,

    join: (room, name) => {
      if (!isRoomId(room)) { set({ notice: REFUSALS.bad_room }); return; }
      if (!socket?.isOpen()) { set({ notice: 'Not connected to the server. Try again in a moment.' }); return; }
      wanted = { room, name };
      set({ status: 'joining', room, notice: null, ...NOBODY });
      ask();
    },

    leave: () => {
      if (wanted === null) return;
      wanted = null;
      stopWaiting();
      if (socket?.isOpen()) socket.send('roomLeave', {});
      set({ status: 'out', notice: null, ...NOBODY });
    },

    setSelected: (selected) => {
      if (selected !== pointing.selected) point({ ...pointing, selected });
    },
    setHeld: (node) => {
      if (node !== (pointing.held[0] ?? null)) point({ ...pointing, held: node === null ? [] : [node] });
    },
    showQuestion: (id) => {
      if (id === get().shownQuestion || get().status !== 'in' || !socket?.isOpen()) return;
      set({ shownQuestion: id });
      tell();
    },
  };
});

/** The graph socket has opened or closed. A room outlives a lost connection; leaving ends it. */
export function roomSocketChanged(open: boolean): void {
  if (wanted === null) return;
  useRoomStore.setState({ status: 'joining', ...NOBODY });
  stopWaiting();
  if (open) ask();
}

/** Take a frame from the server. Those of a room the user has already left are dropped. */
export function roomFrame(frame: { type?: string; data?: unknown }): void {
  if (wanted === null) return;
  const reason = String((frame.data as { reason?: unknown } | null)?.reason ?? '');
  switch (frame.type) {
    case 'roomJoined':
      stopWaiting();
      useRoomStore.setState({ status: 'in' });
      if (pointing.selected !== null || pointing.held.length > 0) tell();
      break;
    case 'roomRefused':
    case 'roomLeft': {
      // The answer to an older request of ours: a newer join is still on its way.
      if (reason === 'left') break;
      const words = frame.type === 'roomLeft' ? ENDINGS : REFUSALS;
      wanted = null;
      stopWaiting();
      useRoomStore.setState({ status: 'out', notice: words[reason] ?? TRY_AGAIN, ...NOBODY });
      break;
    }
    case 'roomParticipants':
      useRoomStore.setState({ participants: readParticipants(frame.data) });
      break;
    case 'roomHeads':
      useRoomStore.setState({ heads: readHeads(frame.data) });
      break;
  }
}

export function setRoomSocket(next: RoomSocket | null): void {
  socket = next;
}
