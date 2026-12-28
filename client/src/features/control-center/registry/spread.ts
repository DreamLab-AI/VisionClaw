/**
 * Spread: how far apart the nodes stand. One rule for the dock's dial and the headset's buttons, from
 * the server's table (`physics_fields::SPREAD`; the headset's copy is `physics_fields.gd`): it moves
 * the stored numbers by a ratio, never onto a curve, so there is a way back. That way back also
 * leads past an end, to where a number stood before Spread brought it in from there.
 */
import { PHYSICS_PREFIX, physicsField } from './physicsSettings';
import { linLogOn, type SettingGetter } from './layoutModes';
import doc from './physicsFields.json';

interface SpreadPart { path: string; turn: number; linLog?: boolean; from?: number; to?: number }
type SpreadWrites = { path: string; value: number }[];
const PARTS = doc.spread.parts as SpreadPart[];

/** The reach left in rounding: a stored number has seven figures. */
const ROUNDING = 1e-6;

/** The server keeps 32 bits, so a number is the same one when those agree. */
const holds = (get: SettingGetter, writes: SpreadWrites) =>
  writes.every((w) => Math.fround(Number(get(w.path))) === Math.fround(w.value));

/**
 * Where the numbers stood before Spread moved them, and what they were before and after its last
 * move. It counts while the settings show one of the two: once somebody else has written, it is gone.
 */
let held: { linLog: boolean; from: SpreadWrites; seen: SpreadWrites[] } | null = null;

const originOf = (get: SettingGetter): SpreadWrites =>
  held && held.linLog === linLogOn(get) && held.seen.some((s) => holds(get, s)) ? held.from : [];

const parts = (get: SettingGetter) => {
  const on = linLogOn(get);
  const origin = originOf(get);
  return PARTS.filter((p) => p.linLog === undefined || p.linLog === on).map((p) => {
    const v = get(PHYSICS_PREFIX + p.path);
    const row = physicsField(p.path);
    const stored = typeof v === 'number' && Number.isFinite(v) ? v : row.default;
    const from = origin.find((w) => w.path === PHYSICS_PREFIX + p.path)?.value;
    return {
      ...p,
      stored,
      origin: from ?? stored,
      low: p.from ?? row.min ?? 0,
      high: p.to ?? row.max ?? Infinity,
    };
  });
};

/** The numbers that Spread moves, as they are. */
const current = (get: SettingGetter): SpreadWrites =>
  parts(get).filter((p) => p.stored > 0).map((p) => ({ path: PHYSICS_PREFIX + p.path, value: p.stored }));

function note(get: SettingGetter, to: SpreadWrites): void {
  const now = current(get);
  const origin = originOf(get);
  held = { linLog: linLogOn(get), from: origin.length > 0 ? origin : now, seen: [now, to] };
}

/** A number's place on the dial, not held to 0..1. */
const placeOf = (value: number, from: number, turn: number) => Math.log(value / from) / Math.log(turn);

/** Where the dial stands, 0 to 1: the place of the repulsion that acts. */
export function spreadPosition(get: SettingGetter): number {
  return Math.max(0, Math.min(1, spreadTravel(get).at));
}

/**
 * Where a drag starts and how far it may go, in dial places. All of it is 0 to 1, unless the
 * repulsion stands beyond an end or was brought in from there.
 */
export function spreadTravel(get: SettingGetter): { at: number; min: number; max: number } {
  const lead = parts(get).find((p) => p.from !== undefined)!;
  if (lead.stored <= 0) return { at: 0, min: 0, max: 1 };
  const at = placeOf(lead.stored, lead.from!, lead.turn);
  const was = placeOf(lead.origin, lead.from!, lead.turn);
  return { at, min: Math.min(0, at, was), max: Math.max(1, at, was) };
}

/**
 * The writes that move Spread by `by` turns from what is stored. At an end all of them stop
 * together: `stop` goes as far as they all can, `refuse` writes nothing. A number stored beyond an
 * end may only come back, and then go out again as far as it was. A repulsion of 0 has no ratio, so
 * nothing moves.
 */
export function spreadWrites(by: number, get: SettingGetter, atEnd: 'stop' | 'refuse'): SpreadWrites {
  const all = parts(get);
  if (all.some((p) => p.from !== undefined && p.stored <= 0)) return [];
  const moving = all.filter((p) => p.stored > 0);
  let least = -Infinity;
  let most = Infinity;
  for (const p of moving) {
    const turns = (end: number) => Math.log(end / p.stored) / Math.log(p.turn);
    const [a, b] = [turns(Math.min(p.low, p.stored, p.origin)), turns(Math.max(p.high, p.stored, p.origin))];
    least = Math.max(least, Math.min(a, b));
    most = Math.min(most, Math.max(a, b));
  }
  const move = Math.max(least, Math.min(most, by));
  if (atEnd === 'refuse' && Math.abs(move - by) > ROUNDING) return [];
  const writes = moving.map((p) => ({ path: PHYSICS_PREFIX + p.path, value: move === 0 ? p.stored : p.stored * p.turn ** move }));
  note(get, writes);
  return writes;
}

const trail: { by: number; linLog: boolean; from: SpreadWrites; to: SpreadWrites }[] = [];

/**
 * One press, by a share of the turn; nothing when a number would pass its end. The opposite press
 * writes the very numbers the last one started from, as long as nobody has written others since: the
 * server keeps 32 bits, so dividing again would miss the last figure now and then.
 */
export function spreadStep(by: number, get: SettingGetter): SpreadWrites {
  const linLog = linLogOn(get);
  const last = trail[trail.length - 1];
  if (last && last.linLog === linLog && holds(get, last.to)) {
    if (last.by === -by) {
      note(get, last.from);
      return trail.pop()!.from;
    }
  } else {
    trail.length = 0;
  }
  const from = current(get);
  const to = spreadWrites(by, get, 'refuse');
  if (to.length > 0) trail.push({ by, linLog, from, to });
  return to;
}
