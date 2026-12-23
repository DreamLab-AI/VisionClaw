import { describe, it, expect } from 'vitest';
import { planLayoutCommands } from '../layoutCommands';
import { MACROS_BY_ID } from '../../../control-center/registry/macros';
import { ADAPTIVE_SPEED_PATH, LIN_LOG_PATH } from '../../../control-center/registry/layoutModes';

const P = 'visualisation.graphs.knowledge.physics.';
const settings = (linLog: boolean, adaptive: boolean, extra: Record<string, unknown> = {}) => {
  const values: Record<string, unknown> = { [LIN_LOG_PATH]: linLog, [ADAPTIVE_SPEED_PATH]: adaptive, ...extra };
  return (path: string) => values[path];
};

/** The physics values the kernel reads in each mode (visionclaw_unified.cu). */
const acts = (path: string, linLog: boolean, adaptive: boolean): boolean => {
  const key = path.replace(P, '');
  if (key === 'scalingRatio') return linLog;
  if (key === 'repelK' || key === 'restLength' || key === 'springK') return !linLog;
  if (key === 'globalSpeed') return adaptive;
  if (key === 'damping') return !adaptive;
  return key === 'centerGravityK' || key === 'temperature';
};

const MODES = [[true, true], [true, false], [false, true], [false, false]] as const;

describe.each(MODES)('layout controls with linLogMode=%s, adaptiveSpeed=%s', (linLog, adaptive) => {
  const get = settings(linLog, adaptive);

  it.each(['density', 'motion'])('the %s dial writes at least one value that acts', (id) => {
    for (const t of [0, 0.5, 1]) {
      expect(MACROS_BY_ID[id].apply(t, get).some((w) => acts(w.path, linLog, adaptive))).toBe(true);
    }
  });

  it.each(['spread it out', 'more repulsion', 'make it tight', 'more compact', 'increase the springs', 'damp the motion', 'more damping'])(
    '"%s" writes at least one value that acts',
    (cmd) => {
      const writes = planLayoutCommands(cmd, get).flatMap((c) => c.writes);
      expect(writes.some((w) => acts(w.path, linLog, adaptive))).toBe(true);
    },
  );

  it.each([0, 0.25, 0.5, 0.75, 1])('the Spread dial reads back the position %s it wrote', (t) => {
    const written = Object.fromEntries(MACROS_BY_ID.density.apply(t, get).map((w) => [w.path, w.value]));
    expect(MACROS_BY_ID.density.derive(settings(linLog, adaptive, written))).toBeCloseTo(t, 2);
  });
});

describe('direction of the LinLog and adaptive writes', () => {
  const valueOf = (cmd: string, key: string, get: (p: string) => unknown) =>
    planLayoutCommands(cmd, get).flatMap((c) => c.writes).find((w) => w.path === `${P}${key}`)?.value as number;
  const get = settings(true, true, { [`${P}globalSpeed`]: 1 });

  it('spread raises scalingRatio and lowers centerGravityK; tight does the reverse', () => {
    expect(valueOf('spread it out', 'scalingRatio', get)).toBeGreaterThan(0.1);
    expect(valueOf('make it tight', 'scalingRatio', get)).toBeLessThan(0.1);
    expect(valueOf('spread it out', 'centerGravityK', get)).toBeLessThan(valueOf('make it tight', 'centerGravityK', get));
  });

  it('damp lowers globalSpeed, "less damping" raises it', () => {
    expect(valueOf('damp the motion', 'globalSpeed', get)).toBe(0.5);
    expect(valueOf('less damping', 'globalSpeed', get)).toBe(2);
  });

  it('with both flags off the stored values are those written before', () => {
    const off = settings(false, false);
    expect(MACROS_BY_ID.density.apply(0.5, off)).toEqual([
      { path: `${P}repelK`, value: 220 },
      { path: `${P}restLength`, value: 70 },
      { path: `${P}centerGravityK`, value: 0.25 },
    ]);
    expect(valueOf('make it tight', 'springK', off)).toBe(5);
    expect(valueOf('damp the motion', 'damping', off)).toBe(0.3);
  });
});
