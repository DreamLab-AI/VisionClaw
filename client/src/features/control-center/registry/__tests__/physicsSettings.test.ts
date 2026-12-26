import { describe, it, expect } from 'vitest';
import { ALL_FIELDS } from '../settingsRegistry';
import { PHYSICS_FIELD_DEFAULTS, PHYSICS_FIELD_ROWS, PHYSICS_PREFIX, physicsField } from '../physicsSettings';
import { LOG_TRACK_STEPS, trackPosition, trackValue } from '../sliderTrack';
import { DEFAULT_PHYSICS_SETTINGS } from '../../../../api/settings/defaults';
import { buildPatch } from '../../../../services/jev/settingsPatch';
import { acceptedNumber } from '../acceptedNumber';
import { MACROS } from '../macros';

const sliders = ALL_FIELDS.filter(
  (f) => f.type === 'slider' && f.path?.startsWith(PHYSICS_PREFIX) && !f.path.startsWith(`${PHYSICS_PREFIX}semantic.`),
);

describe('physics fields: the panel is the server\'s table', () => {
  it('every physics slider has the table\'s range, step and track', () => {
    expect(sliders.length).toBeGreaterThan(35);
    for (const f of sliders) {
      const row = physicsField(f.path!.slice(PHYSICS_PREFIX.length));
      expect(f.accepts, f.key).toEqual(row.accepts);
      expect([f.min, f.max, f.step, f.track ?? 'linear'], f.key).toEqual([row.min, row.max, row.step, row.track]);
      expect(f.description, f.key).toContain(`Default ${row.default}.`);
      expect(f.description!.match(/default/gi), f.key).toHaveLength(1);
    }
  });

  it('no slider offers a number the server refuses', () => {
    for (const r of PHYSICS_FIELD_ROWS.filter((x) => x.step !== undefined)) {
      expect(r.min!, r.path).toBeGreaterThanOrEqual(r.accepts.min ?? -Infinity);
      expect(r.max!, r.path).toBeLessThanOrEqual(r.accepts.max ?? Infinity);
    }
  });

  it('the client\'s defaults are the server\'s', () => {
    for (const [key, value] of Object.entries(PHYSICS_FIELD_DEFAULTS)) {
      expect((DEFAULT_PHYSICS_SETTINGS as Record<string, unknown>)[key], key).toEqual(value);
    }
    for (const r of PHYSICS_FIELD_ROWS) expect(PHYSICS_FIELD_DEFAULTS[r.path], r.path).toBe(r.default);
  });

  it('a dial writes only numbers the server takes, in both layout modes', () => {
    for (const on of [true, false]) {
      for (const m of MACROS) for (const t of [0, 0.5, 1]) for (const w of m.apply(t, () => on)) {
        if (!w.path.startsWith(PHYSICS_PREFIX) || typeof w.value !== 'number') continue;
        const { accepts, path } = physicsField(w.path.slice(PHYSICS_PREFIX.length));
        expect(w.value, path).toBeGreaterThanOrEqual(accepts.min ?? -Infinity);
        expect(w.value, path).toBeLessThanOrEqual(accepts.max ?? Infinity);
      }
    }
  });
});

describe('log track', () => {
  const logs = sliders.filter((f) => f.track === 'log');

  it('reaches both ends and comes back to every value within 1%', () => {
    expect(logs.map((f) => f.key).sort()).toEqual(['scalingRatio']);
    for (const f of logs) {
      expect(trackValue(f, 0)).toBe(f.min);
      expect(trackValue(f, 1)).toBe(f.max);
      for (const v of [physicsField(f.key).default, f.max! / 7, f.max! / 90]) {
        const back = trackValue(f, trackPosition(f, v));
        expect(Math.abs(back - v) / v, `${f.key} ${v}`).toBeLessThan(0.01);
      }
      const seen = Array.from({ length: LOG_TRACK_STEPS + 1 }, (_, i) => trackValue(f, i / LOG_TRACK_STEPS));
      for (let i = 1; i < seen.length; i++) expect(seen[i], `${f.key} at ${i}`).toBeGreaterThan(seen[i - 1]);
    }
  });

  it('a default sits in the usable middle of its slider', () => {
    for (const f of logs) {
      const at = trackPosition(f, physicsField(f.key).default);
      expect(at, f.key).toBeGreaterThan(0.1);
      expect(at, f.key).toBeLessThan(0.9);
    }
  });

  it('a percentage in the chat means the thumb\'s place, not a share of the maximum', () => {
    const ratio = sliders.find((f) => f.key === 'scalingRatio')!;
    const half = buildPatch('set it to 50%', ratio, 0.1);
    expect(half.ok && half.patch.proposed).toBe(trackValue(ratio, 0.5));
    expect(half.ok && (half.patch.proposed as number)).toBeCloseTo(1, 1);
  });
});

describe('a number beyond the slider', () => {
  const by = (key: string) => sliders.find((f) => f.key === key)!;
  const asked = (command: string, key: string, current: number) => {
    const r = buildPatch(command, by(key), current);
    return r.ok ? r.patch.proposed : r.reason;
  };

  it('is held only by what the server takes', () => {
    expect(acceptedNumber(by('springK'), 300)).toBe(300);
    expect(acceptedNumber(by('springK'), 9000)).toBe(500);
    expect(acceptedNumber(by('gravity'), 3)).toBe(3);
    expect(acceptedNumber(by('restLength'), 5000)).toBe(5000);
    expect(acceptedNumber(by('restLength'), 0)).toBeNull();
    expect(acceptedNumber(by('warmupIterations'), 12.4)).toBe(12);
    expect(acceptedNumber({ min: 0, max: 1 }, 4)).toBe(1);
    expect(acceptedNumber(by('gravity'), NaN)).toBeNull();
  });

  it('can be asked for in the chat; a share or "more" stays on the slider', () => {
    expect(asked('set spring to 300', 'springK', 12)).toBe(300);
    expect(asked('set spring to 50%', 'springK', 12)).toBe(50);
    expect(asked('more spring', 'springK', 95)).toBe(100);
    // Stored beyond the slider already: "more" does not throw it back.
    expect(asked('more spring', 'springK', 300)).toBe(300);
    expect(asked('less spring', 'springK', 300)).toBe(240);
    expect(asked('set rest length to 0', 'restLength', 50)).toBe('bad-value');
  });

});

it('Layout Mode names every mode in words, and its description explains each', async () => {
  const { LAYOUT_MODES, LAYOUT_MODE_LABELS, LAYOUT_MODE_PATH } = await import('../physicsSettings');
  const { ALL_FIELDS } = await import('../settingsRegistry');
  const field = ALL_FIELDS.find((f) => f.path === LAYOUT_MODE_PATH)!;
  expect(Object.keys(field.optionLabels ?? {}).sort()).toEqual([...LAYOUT_MODES].sort());
  for (const name of Object.values(LAYOUT_MODE_LABELS)) expect(field.description).toContain(`${name}:`);
});
