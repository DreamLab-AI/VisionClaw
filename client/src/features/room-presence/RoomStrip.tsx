/**
 * Who shares the room with this browser, and the way in and out of it (ADR-2260).
 *
 * The chip is there only for somebody who is signed in. Nothing is sent until they press Join.
 */
import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import { Monitor, RectangleGoggles, Users } from 'lucide-react';
import { GlassPanel } from '../control-center/primitives/GlassPanel';
import { useControlCenterUI } from '../control-center/state/useControlCenterUI';
import { graphDataManager } from '../graph/managers/graphDataManager';
import { nostrAuth } from '../../services/nostrAuthService';
import { initials, inkOn, personColour, personName, shortKey, PALE } from './personLook';
import { focusInRoom, type RoomFocus } from './roomFocus';
import { DEFAULT_ROOM, isRoomId, useRoomStore, type Participant } from './roomStore';
import { useRoomLink } from './useRoomLink';

const NAME_KEY = 'visionclaw.room.name';
const ROOM_KEY = 'visionclaw.room.id';
const MAX_NAME = 24;
const DISCS = 4;

const remembered = (key: string): string => {
  try { return localStorage.getItem(key) ?? ''; } catch { return ''; }
};
const remember = (key: string, value: string): void => {
  try { localStorage.setItem(key, value); } catch { /* it is only a convenience */ }
};

/** A person on the chip: their colour with their initials on it. */
const Disc: React.FC<{ did: string; text: string }> = ({ did, text }) => (
  <span
    aria-hidden="true"
    data-initials
    className="inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full px-0.5 text-[9px] font-semibold leading-none"
    style={{ background: personColour(did), color: inkOn(personColour(did)), boxShadow: `0 0 0 1px ${PALE}` }}
  >
    {text}
  </span>
);

/** Each person's initials, with the end of the key added where two people would read the same. */
function chipInitials(people: readonly Participant[]): string[] {
  const plain = people.map((p) => initials(p.name, p.did));
  return people.map((p, i) =>
    people.some((other, j) => other.did !== p.did && plain[j] === plain[i]) ? `${plain[i]}·${shortKey(p.did).slice(-2)}` : plain[i]);
}

/** Labels of the nodes people point at, from this browser's own copy of the graph. */
function useNodeLabels(nodes: ReadonlySet<number>): ReadonlyMap<number, string> {
  const [version, setVersion] = useState(0);
  const labels = useMemo(() => {
    const found = new Map<number, string>();
    if (nodes.size === 0) return found;
    for (const n of graphDataManager.getLastGraphData()?.nodes ?? []) {
      const id = graphDataManager.nodeIdMap.get(String(n.id));
      if (id !== undefined && nodes.has(id)) found.set(id, n.label || `Node ${id}`);
    }
    return found;
  }, [nodes, version]);
  const missing = labels.size < nodes.size;
  useEffect(
    () => (missing ? graphDataManager.onGraphDataChange(() => setVersion((v) => v + 1)) : undefined),
    [missing],
  );
  return labels;
}

const Dot: React.FC<{ did: string; size: number }> = ({ did, size }) => (
  <span
    aria-hidden="true"
    className="inline-block shrink-0 rounded-full"
    style={{ width: size, height: size, background: personColour(did), boxShadow: `0 0 0 1px ${PALE}` }}
  />
);

const Person: React.FC<{ person: Participant; own: boolean; labels: ReadonlyMap<number, string> }> = ({ person, own, labels }) => {
  const head = useRoomStore((s) => s.heads.get(person.did));
  const offView = useRoomStore((s) => s.offView);
  const held = person.held.find((id) => labels.has(id));
  const node = held ?? (person.selected !== null && labels.has(person.selected) ? person.selected : undefined);
  const pointsAtAny = person.held.length > 0 || person.selected !== null;

  let doing = 'Nothing selected';
  if (held !== undefined) doing = `Holds ${labels.get(held)}`;
  else if (node !== undefined) doing = `Selected ${labels.get(node)}`;
  else if (pointsAtAny) doing = 'On a node not in your view';
  const hidden = node !== undefined && offView.has(node);
  if (hidden) doing += ', hidden in your view';

  let target: RoomFocus | null = null;
  if (node !== undefined && !hidden) target = { node };
  else if (person.surface === 'headset' && head) target = { position: head };

  const name = own ? 'You' : personName(person.name, person.did, person.surface);
  const where = person.surface === 'headset' ? 'in a headset' : 'at a desk';
  const Icon = person.surface === 'headset' ? RectangleGoggles : Monitor;
  return (
    <li>
      <button
        type="button"
        disabled={!target}
        onClick={() => target && focusInRoom(target)}
        title={target ? `Go to ${node !== undefined ? labels.get(node) : name}` : undefined}
        aria-label={`${name}, key ending ${shortKey(person.did)}, ${where}. ${doing}`}
        className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left enabled:hover:bg-white/10 disabled:cursor-default focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Dot did={person.did} size={10} />
        <span className="min-w-0 flex-1">
          <span className="flex items-baseline gap-1.5">
            <span className="truncate text-xs font-medium">{name}</span>
            <span className="cc-value-readout shrink-0">{shortKey(person.did)}</span>
          </span>
          <span className="block truncate text-[11px] text-muted-foreground">{doing}</span>
        </span>
        <Icon size={14} aria-hidden="true" className="shrink-0 text-muted-foreground" />
      </button>
    </li>
  );
};

const JoinForm: React.FC = () => {
  const status = useRoomStore((s) => s.status);
  const join = useRoomStore((s) => s.join);
  const leave = useRoomStore((s) => s.leave);
  const [name, setName] = useState(() => remembered(NAME_KEY));
  const [room, setRoom] = useState(() => remembered(ROOM_KEY) || DEFAULT_ROOM);
  const [otherRoom, setOtherRoom] = useState(room !== DEFAULT_ROOM);
  const field = 'w-full rounded border border-border bg-background/60 px-2 py-1 text-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

  const submit = (e: React.FormEvent): void => {
    e.preventDefault();
    const id = otherRoom ? room.trim() : DEFAULT_ROOM;
    remember(NAME_KEY, name.trim());
    if (isRoomId(id)) remember(ROOM_KEY, id);
    join(id, name.trim());
  };
  return (
    <form onSubmit={submit} className="flex flex-col gap-2">
      <p className="text-[11px] text-muted-foreground">
        Others in the room, at desks and in headsets, will see your name, your key, and the node you
        have selected or are moving if they may see it too. You will see theirs.
      </p>
      <label className="cc-field-label flex flex-col gap-1">
        Your name (optional)
        <input value={name} maxLength={MAX_NAME} onChange={(e) => setName(e.target.value)} className={field} autoComplete="off" />
      </label>
      {otherRoom ? (
        <label className="cc-field-label flex flex-col gap-1">
          Room id
          <input value={room} onChange={(e) => setRoom(e.target.value)} className={field} spellCheck={false} />
        </label>
      ) : (
        <button type="button" onClick={() => setOtherRoom(true)} className="self-start text-[11px] text-muted-foreground underline hover:text-foreground">
          Join another room
        </button>
      )}
      <button
        type="submit"
        disabled={status === 'joining'}
        className="rounded bg-primary px-3 py-1.5 text-xs font-medium text-primary-foreground disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        {status === 'joining' ? 'Joining…' : 'Join room'}
      </button>
      {status === 'joining' && (
        <button type="button" onClick={leave} className="self-center text-[11px] text-muted-foreground underline hover:text-foreground">
          Cancel
        </button>
      )}
    </form>
  );
};

function useSignedInKey(): string | null {
  const [key, setKey] = useState(() => nostrAuth.getCurrentUser()?.pubkey ?? null);
  useEffect(() => nostrAuth.onAuthStateChanged((s) => setKey(s.user?.pubkey ?? null)), []);
  return key;
}

export const RoomStrip: React.FC = () => {
  useRoomLink();
  const key = useSignedInKey();
  const status = useRoomStore((s) => s.status);
  const notice = useRoomStore((s) => s.notice);
  const participants = useRoomStore((s) => s.participants);
  const leave = useRoomStore((s) => s.leave);
  const [open, setOpen] = useState(false);
  const chip = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  // The legend shares this corner and steps aside while the panel is up.
  const shown = open && key !== null;
  const drawerOpen = useControlCenterUI((s) => s.drawerTab !== null);
  useEffect(() => {
    useControlCenterUI.getState().setRoomPanelOpen(shown);
    return () => useControlCenterUI.getState().setRoomPanelOpen(false);
  }, [shown]);
  const nodes = useMemo(
    () => new Set(participants.flatMap((p) => (p.selected === null ? p.held : [...p.held, p.selected]))),
    [participants],
  );
  const labels = useNodeLabels(nodes);

  if (!key) return null;
  const joined = status === 'in';
  const count = participants.length;
  const letters = chipInitials(participants);
  const people = count === 1 ? '1 other person here' : `${count} others here`;
  return (
    <div
      className="cc-corner-raised relative flex flex-col-reverse items-end gap-2"
      data-corner-item="room"
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || !open) return;
        e.stopPropagation();
        setOpen(false);
        chip.current?.focus();
      }}
    >
      <button
        ref={chip}
        type="button"
        data-testid="room-chip"
        aria-controls={open ? panelId : undefined}
        aria-expanded={open}
        aria-label={joined ? `Shared room, ${people}` : 'Shared room, not joined'}
        onClick={() => setOpen((v) => !v)}
        className="cc-glass flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Users size={13} aria-hidden="true" />
        Room
        {joined && (
          <span className="flex items-center gap-1">
            {participants.slice(0, DISCS).map((p, i) => <Disc key={`${p.surface}:${p.did}`} did={p.did} text={letters[i]} />)}
            <span className="cc-value-readout">{count === 0 ? 'only you' : count}</span>
          </span>
        )}
      </button>
      {open && (
        <GlassPanel
          id={panelId}
          elevation="overlay"
          role="region"
          aria-label="Shared room"
          data-testid="room-panel"
          data-scene-occluder=""
          // Pinned to the screen's edge, or beside the drawer, so the legend knows where it ends.
          className="cc-corner-raised__panel w-64 overflow-y-auto p-3 text-foreground"
          style={{
            position: 'fixed',
            right: drawerOpen ? 'calc(var(--cc-edge) + var(--cc-drawer-width) + 0.5rem)' : 'var(--cc-edge)',
            bottom: 'var(--cc-dock-clearance)',
            margin: 0,
          }}
        >
          <div className="mb-2 flex items-center justify-between">
            <span className="cc-title">Shared room</span>
            {joined && (
              <button
                type="button"
                onClick={leave}
                className="rounded border border-border px-2 py-0.5 text-[11px] hover:bg-white/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                Leave
              </button>
            )}
          </div>
          {notice && <p role="alert" className="mb-2 text-[11px] text-amber-400">{notice}</p>}
          {!joined && <JoinForm />}
          {joined && count === 0 && <p className="text-[11px] text-muted-foreground">Nobody else is here.</p>}
          {joined && count > 0 && (
            <ul className="-mx-1.5 flex flex-col">
              {participants.map((p) => (
                <Person key={`${p.surface}:${p.did}`} person={p} own={p.did === `did:nostr:${key}`} labels={labels} />
              ))}
            </ul>
          )}
        </GlassPanel>
      )}
    </div>
  );
};

RoomStrip.displayName = 'RoomStrip';
