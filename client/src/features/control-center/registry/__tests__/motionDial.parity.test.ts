// ADR-2189: the Motion dial moves and reads the same on the desktop and in the headset, which loads
// the same fixture (xr-client/tests/unit/test_physics_fields.gd).
import { describe, it, expect } from 'vitest';
import fixture from '../../../../../../tests/motion-dial-parity.json';
import { MACROS_BY_ID } from '../macros';
import { PHYSICS_PREFIX as P } from '../physicsSettings';
import { ADAPTIVE_SPEED_PATH, type SettingGetter } from '../layoutModes';
import { motionStep } from '../motion';
import doc from '../physicsFields.json';

const NAMES = ['globalSpeed', 'damping', 'temperature'];
const PRESS = 1 / doc.motion.presses;
const reader = (adaptive: boolean, n: number[]): SettingGetter => (path) =>
  path === ADAPTIVE_SPEED_PATH ? adaptive : n[NAMES.indexOf(path.slice(P.length))];
const numbers = (from: number[], writes: { path: string; value: number }[]) =>
  from.map((v, i) => writes.find((w) => w.path === P + NAMES[i])?.value ?? v);

describe('Motion dial matches the shared parity fixture', () => {
  it.each(fixture.presses)('press $direction from $stored', ({ adaptive, stored, direction, writes }) => {
    const got = motionStep(direction * PRESS, reader(adaptive, stored));
    expect(got).toHaveLength(writes.length);
    writes.forEach((want, i) => expect(numbers(stored, got)[i]).toBeCloseTo(want, 6));
  });

  it.each(fixture.reads)('reads $stored, adaptive $adaptive', ({ adaptive, stored, at }) => {
    expect(MACROS_BY_ID.motion.derive(reader(adaptive, stored))).toBeCloseTo(at, 9);
  });

  it.each([true, false])('puts the very numbers back, adaptive %s', (adaptive) => {
    for (const by of [PRESS, -PRESS]) {
      const start = [1.0, 0.9, 0.0];
      const there = numbers(start, motionStep(by, reader(adaptive, start)));
      expect(there).not.toEqual(start);
      // read again from the server in between, which keeps 32 bits
      expect(numbers(there, motionStep(-by, reader(adaptive, there.map(Math.fround))))).toEqual(start);
    }
  });

  it('brings a drag back to the numbers it left', () => {
    const start = [1.0, 0.9, 0.0];
    const dial = MACROS_BY_ID.motion;
    const at = dial.derive(reader(true, start));
    const out = numbers(start, dial.apply(1, reader(true, start)));
    expect(out[0]).toBeCloseTo(2.0, 9);
    expect(numbers(out, dial.apply(at, reader(true, out)))[0]).toBeCloseTo(1.0, 9);
    expect(numbers(start, dial.apply(at, reader(true, start)))).toEqual(start);
  });
});
