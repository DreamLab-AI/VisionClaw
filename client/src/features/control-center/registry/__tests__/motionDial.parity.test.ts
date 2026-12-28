// ADR-2189: the Motion dial writes the same numbers on the desktop and in the headset, which loads the
// same fixture (xr-client/rust/src/motion_dial.rs).
import { describe, it, expect } from 'vitest';
import fixture from '../../../../../../tests/motion-dial-parity.json';
import { MACROS_BY_ID } from '../macros';

const P = 'visualisation.graphs.knowledge.physics.';

describe('Motion dial matches the shared parity fixture', () => {
  const dial = MACROS_BY_ID.motion;

  it.each(fixture.writes)('writes at $at', ({ at, writes }) => {
    const got = Object.fromEntries(dial.apply(at, () => undefined).map((w) => [w.path.slice(P.length), w.value]));
    for (const [name, value] of Object.entries(writes)) expect(got[name]).toBeCloseTo(value, 9);
  });

  it.each(fixture.reads)('reads back $at (adaptive speed $adaptiveSpeed)', (row) => {
    const get = (path: string) => (row as unknown as Record<string, unknown>)[path.slice(P.length)];
    expect(dial.derive(get)).toBeCloseTo(row.at, 9);
  });
});
