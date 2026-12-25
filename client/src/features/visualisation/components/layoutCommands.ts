/**
 * The Ask box's layout commands: spread, tight and damp.
 *
 * Which physics value acts depends on two settings (registry/layoutModes.ts), so
 * each command writes one the kernel reads in the current mode. Spread and tight
 * reuse the Spread dial's transfer function, so the box and the dock agree.
 */
import { MACROS_BY_ID } from '../../control-center/registry/macros';
import { adaptiveSpeedOn, linLogOn, type SettingGetter } from '../../control-center/registry/layoutModes';
import { PHYSICS_PREFIX, physicsWrites, type SettingWrite } from '../../control-center/state/settingWrites';
import { DEFAULT_PHYSICS_SETTINGS } from '../../../api/settings/defaults';

export interface LayoutCommand {
  description: string;
  writes: SettingWrite[];
}

const SPREAD_OUT = 0.9;
const PULL_IN = 0.15;
const SPEED_FLOOR = 0.05;
const SPEED_CEILING = 5;

const LESS = /\b(?:less|reduce|decrease|lower|weaken|weaker|loosen|looser)\b/;

const setSpread = (t: number, get: SettingGetter): LayoutCommand => {
  const { apply, derive } = MACROS_BY_ID.density;
  const writes = apply(t, get);
  const written = new Map<string, unknown>(writes.map((w) => [w.path, w.value]));
  // It stops short when one of its numbers is at its end.
  const reached = derive((path) => written.get(path) ?? get(path));
  return { description: `Setting Spread to ${Math.round(reached * 100)}%`, writes };
};

export function planLayoutCommands(lower: string, get: SettingGetter): LayoutCommand[] {
  const out: LayoutCommand[] = [];

  // "separate"/"split" are not here: they are about the two graphs, not the forces.
  const spreads = lower.includes('repul') || lower.includes('spread');
  if (spreads) {
    const increase =
      !LESS.test(lower) && (lower.includes('increase') || lower.includes('more') || lower.includes('spread'));
    out.push(setSpread(increase ? SPREAD_OUT : PULL_IN, get));
  }

  if (lower.includes('spring') || lower.includes('attract') || lower.includes('tight') || lower.includes('compact')) {
    const tighter =
      lower.includes('increase') || lower.includes('more') || lower.includes('tight') || lower.includes('compact');
    if (!linLogOn(get)) {
      const value = tighter ? 5.0 : 1.0;
      out.push({ description: `Setting spring strength to ${value}`, writes: physicsWrites({ springK: value }) });
    } else if (!spreads) {
      // LinLog mode has no global spring constant: pulling in is the reverse of Spread.
      out.push(setSpread(tighter && !LESS.test(lower) ? PULL_IN : SPREAD_OUT, get));
    }
  }

  if (lower.includes('damp')) {
    if (adaptiveSpeedOn(get)) {
      const stored = get(`${PHYSICS_PREFIX}globalSpeed`);
      const now = typeof stored === 'number' ? stored : (DEFAULT_PHYSICS_SETTINGS.globalSpeed ?? 1);
      const next = LESS.test(lower) ? Math.min(SPEED_CEILING, now * 2) : Math.max(SPEED_FLOOR, now / 2);
      const globalSpeed = Number(next.toFixed(3));
      out.push({
        description: `Setting Global Speed to ${globalSpeed}: Adaptive Speed is on, so it governs how fast motion settles`,
        writes: physicsWrites({ globalSpeed }),
      });
    } else {
      const value = lower.includes('increase') || lower.includes('more') ? 0.8 : 0.3;
      out.push({ description: `Setting damping to ${value}`, writes: physicsWrites({ damping: value }) });
    }
  }

  return out;
}
