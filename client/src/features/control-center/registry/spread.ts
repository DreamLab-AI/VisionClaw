/**
 * Spread: how far apart the nodes stand. One rule for the dock's dial and the headset's buttons, from
 * the server's table (`physics_fields::SPREAD`; the headset's copy is `physics_fields.gd`): it moves
 * the stored numbers by a ratio, never onto a curve, so there is a way back. That way back also
 * leads past an end, to where a number stood before Spread brought it in from there.
 */
import { PHYSICS_PREFIX, physicsField } from './physicsSettings';
import { linLogOn } from './layoutModes';
import { makeDial } from './dial';
import doc from './physicsFields.json';

interface SpreadPart { path: string; turn: number; linLog?: boolean; from?: number; to?: number }
const PARTS = doc.spread.parts as SpreadPart[];

const dial = makeDial({
  mode: linLogOn,
  // A repulsion of 0 has no ratio, so nothing moves.
  moves: (p) => p.stored > 0,
  parts: (get) => {
    const on = linLogOn(get);
    return PARTS.filter((p) => p.linLog === undefined || p.linLog === on).map((p) => {
      const v = get(PHYSICS_PREFIX + p.path);
      const row = physicsField(p.path);
      const stored = typeof v === 'number' && Number.isFinite(v) ? v : row.default;
      const turns = (end: number) => Math.log(end / stored) / Math.log(p.turn);
      const from = p.from;
      return {
        path: PHYSICS_PREFIX + p.path,
        stored,
        low: from ?? row.min ?? 0,
        high: p.to ?? row.max ?? Infinity,
        stops: true,
        place: from === undefined ? undefined : (value: number) => Math.log(value / from) / Math.log(p.turn),
        moved: (by: number) => stored * p.turn ** by,
        turns,
      };
    });
  },
});

export const { position: spreadPosition, travel: spreadTravel, writes: spreadWrites, step: spreadStep } = dial;
