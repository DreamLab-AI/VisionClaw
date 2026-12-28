/**
 * A dial that moves stored numbers, never onto a curve, so there is a way back. Spread and Motion
 * are its two rules; both come from the server's table (`physicsFields.json`).
 */
import type { SettingGetter } from './layoutModes';

export type DialWrites = { path: string; value: number }[];

/** One number a dial moves, as it is now. */
export interface DialPart {
  path: string;
  stored: number;
  /** The ends it moves between. */
  low: number;
  high: number;
  /** It stops the whole dial at its ends. Another one stays at its end while the dial goes on. */
  stops: boolean;
  /** It stands for the dial's position: 0 where the dial begins, 1 where it ends. */
  place?: (value: number) => number;
  /** What it becomes after a move of `by` of the dial. */
  moved: (by: number) => number;
  /** The move that would bring it to `value`. */
  turns: (value: number) => number;
}

export interface DialRule {
  /** The switch that changes which numbers act. */
  mode: (get: SettingGetter) => boolean;
  /** The numbers that act, as stored. */
  parts: (get: SettingGetter) => DialPart[];
  /** Whether a number can be moved at all. */
  moves: (part: DialPart) => boolean;
}

/** The reach left in rounding: a stored number has seven figures. */
const ROUNDING = 1e-6;

/** The server keeps 32 bits, so a number is the same one when those agree. */
const holds = (get: SettingGetter, writes: DialWrites) =>
  writes.every((w) => Math.fround(Number(get(w.path))) === Math.fround(w.value));

export function makeDial(rule: DialRule) {
  /**
   * Where the numbers stood before the dial moved them, and what they were before and after its
   * last move. It counts while the settings show one of the two: once somebody else has written, it
   * is gone.
   */
  let held: { mode: boolean; from: DialWrites; seen: DialWrites[] } | null = null;
  const trail: { by: number; mode: boolean; from: DialWrites; to: DialWrites }[] = [];

  const originOf = (get: SettingGetter): DialWrites =>
    held && held.mode === rule.mode(get) && held.seen.some((s) => holds(get, s)) ? held.from : [];

  const parts = (get: SettingGetter) => {
    const origin = originOf(get);
    return rule.parts(get).map((p) => ({ ...p, origin: origin.find((w) => w.path === p.path)?.value ?? p.stored }));
  };

  /** The numbers the dial moves, as they are. */
  const current = (get: SettingGetter): DialWrites =>
    parts(get).filter(rule.moves).map((p) => ({ path: p.path, value: p.stored }));

  function note(get: SettingGetter, to: DialWrites): void {
    const now = current(get);
    const origin = originOf(get);
    held = { mode: rule.mode(get), from: origin.length > 0 ? origin : now, seen: [now, to] };
  }

  /**
   * Where a drag starts and how far it may go, in dial places. All of it is 0 to 1, unless the
   * number that stands for it is beyond an end or was brought in from there.
   */
  function travel(get: SettingGetter): { at: number; min: number; max: number } {
    const lead = parts(get).find((p) => p.place)!;
    if (!rule.moves(lead)) return { at: 0, min: 0, max: 1 };
    const at = lead.place!(lead.stored);
    const was = lead.place!(lead.origin);
    return { at, min: Math.min(0, at, was), max: Math.max(1, at, was) };
  }

  /** Where the dial stands, 0 to 1. */
  const position = (get: SettingGetter): number => Math.max(0, Math.min(1, travel(get).at));

  /**
   * The writes that move the dial by `by` from what is stored. At an end `stop` goes as far as it
   * can and `refuse` writes nothing. A number stored beyond an end may only come back, and then go
   * out again as far as it was.
   */
  function writes(by: number, get: SettingGetter, atEnd: 'stop' | 'refuse'): DialWrites {
    const all = parts(get);
    if (all.some((p) => p.place && !rule.moves(p))) return [];
    const moving = all.filter(rule.moves).map((p) => ({
      ...p,
      low: Math.min(p.low, p.stored, p.origin),
      high: Math.max(p.high, p.stored, p.origin),
    }));
    let least = -Infinity;
    let most = Infinity;
    for (const p of moving.filter((m) => m.stops)) {
      const [a, b] = [p.turns(p.low), p.turns(p.high)];
      least = Math.max(least, Math.min(a, b));
      most = Math.min(most, Math.max(a, b));
    }
    const move = Math.max(least, Math.min(most, by));
    if (atEnd === 'refuse' && Math.abs(move - by) > ROUNDING) return [];
    const to = moving.map((p) => {
      const value = move === 0 ? p.stored : p.moved(move);
      return { path: p.path, value: p.stops ? value : Math.max(p.low, Math.min(p.high, value)) };
    });
    note(get, to);
    return to;
  }

  /**
   * One press, by a share of the dial; nothing when a number that stops it would pass its end. The
   * opposite press writes the very numbers the last one started from, as long as nobody has written
   * others since: the server keeps 32 bits, so working back would miss the last figure now and then.
   */
  function step(by: number, get: SettingGetter): DialWrites {
    const mode = rule.mode(get);
    const last = trail[trail.length - 1];
    if (last && last.mode === mode && holds(get, last.to)) {
      if (last.by === -by) {
        note(get, last.from);
        return trail.pop()!.from;
      }
    } else {
      trail.length = 0;
    }
    const from = current(get);
    const to = writes(by, get, 'refuse');
    if (to.length > 0) trail.push({ by, mode, from, to });
    return to;
  }

  return { travel, position, writes, step };
}
