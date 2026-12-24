/** Which marks the others in the room get in the graph. Pure, so it can be tested without a canvas. */
import { personColour, personName, shortKey } from './personLook';
import type { Participant, Position } from './roomStore';

export interface NodeMark {
  key: string;
  node: number;
  /** Holding is drawn heavier than having selected. */
  held: boolean;
  colour: string;
  name: string;
  /** Position among the marks on the same node, so that they do not cover each other. */
  slot: number;
}

export interface HeadMark {
  key: string;
  position: Position;
  colour: string;
  name: string;
}

/**
 * Each person's name as their marks show it. Two people who are called alike get the end of their
 * key too, since there are only eight colours.
 */
function markNames(participants: readonly Participant[]): (p: Participant) => string {
  const keys = new Map<string, Set<string>>();
  for (const p of participants) {
    const name = personName(p.name, p.did, p.surface);
    keys.set(name, (keys.get(name) ?? new Set()).add(p.did));
  }
  return (p) => {
    const name = personName(p.name, p.did, p.surface);
    return (keys.get(name)?.size ?? 0) > 1 ? `${name} ${shortKey(p.did)}` : name;
  };
}

/** The nodes somebody points at that `drawn` says are not on screen. */
export function offViewNodes(participants: readonly Participant[], drawn: (node: number) => boolean): Set<number> {
  const pointed = participants.flatMap((p) => (p.selected === null ? p.held : [...p.held, p.selected]));
  return new Set(pointed.filter((node) => !drawn(node)));
}

/** One mark for each person and node; a node both held and selected is held. */
export function nodeMarks(participants: readonly Participant[]): NodeMark[] {
  const nameOf = markNames(participants);
  const used = new Map<number, number>();
  return participants.flatMap((p) => {
    const nodes = new Set(p.held);
    if (p.selected !== null) nodes.add(p.selected);
    return [...nodes].map((node) => {
      const slot = used.get(node) ?? 0;
      used.set(node, slot + 1);
      return {
        key: `${p.surface}:${p.did}:${node}`,
        node,
        held: p.held.includes(node),
        colour: personColour(p.did),
        name: nameOf(p),
        slot,
      };
    });
  });
}

const RING_PX = 30;
/** Clearance between a node's outline and the ring, as a share of its radius. */
const RING_CLEAR = 1.25;

/**
 * How wide a node's ring is, in graph units, where one pixel covers `pixel` of them: round the node,
 * and never too small to see. `fine` asks for a thin line, since the line widens with the ring.
 */
export function ringSize(nodeRadius: number, pixel: number): { across: number; fine: boolean } {
  const across = Math.max(RING_PX * pixel, 2 * RING_CLEAR * nodeRadius);
  return { across, fine: across > 2 * RING_PX * pixel };
}

/** `self` is the user's own key: their own headset's head needs no marker at their desk. */
export function headMarks(
  participants: readonly Participant[],
  heads: ReadonlyMap<string, Position>,
  self: string | null,
): HeadMark[] {
  const nameOf = markNames(participants);
  return participants.flatMap((p) => {
    const position = p.surface === 'headset' && p.did !== self ? heads.get(p.did) : undefined;
    if (!position) return [];
    return [{ key: p.did, position, colour: personColour(p.did), name: nameOf(p) }];
  });
}
