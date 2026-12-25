/**
 * Spread: how far apart the nodes stand. One rule for the dock's dial and the headset's buttons, from
 * the server's table (`physics_fields::SPREAD`; the headset's copy is `physics_fields.gd`): it moves
 * the stored numbers by a ratio, never onto a curve, so there is a way back.
 */
import { PHYSICS_PREFIX, physicsField } from './physicsSettings';
import { linLogOn, type SettingGetter } from './layoutModes';
import doc from './physicsFields.json';

interface SpreadPart { path: string; turn: number; linLog?: boolean; from?: number; to?: number }
type SpreadWrites = { path: string; value: number }[];
const PARTS = doc.spread.parts as SpreadPart[];

/** The reach left in rounding: a stored number has seven figures. */
const ROUNDING = 1e-6;

const parts = (get: SettingGetter) => {
  const on = linLogOn(get);
  return PARTS.filter((p) => p.linLog === undefined || p.linLog === on).map((p) => {
    const v = get(PHYSICS_PREFIX + p.path);
    const row = physicsField(p.path);
    return {
      ...p,
      stored: typeof v === 'number' && Number.isFinite(v) ? v : row.default,
      low: p.from ?? row.min ?? 0,
      high: p.to ?? row.max ?? Infinity,
    };
  });
};

/** Where the dial stands, 0 to 1: the place of the repulsion that acts. */
export function spreadPosition(get: SettingGetter): number {
  const lead = parts(get).find((p) => p.from !== undefined)!;
  return Math.max(0, Math.min(1, Math.log(Math.max(lead.stored, lead.from!) / lead.from!) / Math.log(lead.turn)));
}

/**
 * The writes that move Spread by `by` turns from what is stored. At an end all of them stop
 * together: `stop` goes as far as they all can, `refuse` writes nothing. A number stored beyond an
 * end may only come back. A repulsion of 0 has no ratio, so nothing moves.
 */
export function spreadWrites(by: number, get: SettingGetter, atEnd: 'stop' | 'refuse'): SpreadWrites {
  const all = parts(get);
  if (all.some((p) => p.from !== undefined && p.stored <= 0)) return [];
  const moving = all.filter((p) => p.stored > 0);
  let least = -Infinity;
  let most = Infinity;
  for (const p of moving) {
    const turns = (end: number) => Math.log(end / p.stored) / Math.log(p.turn);
    const [a, b] = [turns(Math.min(p.low, p.stored)), turns(Math.max(p.high, p.stored))];
    least = Math.max(least, Math.min(a, b));
    most = Math.min(most, Math.max(a, b));
  }
  const move = Math.max(least, Math.min(most, by));
  if (atEnd === 'refuse' && Math.abs(move - by) > ROUNDING) return [];
  return moving.map((p) => ({ path: PHYSICS_PREFIX + p.path, value: move === 0 ? p.stored : p.stored * p.turn ** move }));
}

const trail: { by: number; linLog: boolean; from: SpreadWrites; to: SpreadWrites }[] = [];

/**
 * One press, by a share of the turn; nothing when a number would pass its end. The opposite press
 * writes the very numbers the last one started from, as long as nobody has written others since: the
 * server keeps 32 bits, so dividing again would miss the last figure now and then.
 */
export function spreadStep(by: number, get: SettingGetter): SpreadWrites {
  const linLog = linLogOn(get);
  const same = (w: { path: string; value: number }) => Math.fround(Number(get(w.path))) === Math.fround(w.value);
  const last = trail[trail.length - 1];
  if (last && last.linLog === linLog && last.to.every(same)) {
    if (last.by === -by) return trail.pop()!.from;
  } else {
    trail.length = 0;
  }
  const to = spreadWrites(by, get, 'refuse');
  if (to.length > 0) trail.push({ by, linLog, from: spreadWrites(0, get, 'stop'), to });
  return to;
}
