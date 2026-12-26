/**
 * Three forces give the hierarchy a shape: spheres around the middle (`dagBiasK`), flat floors
 * (`layerBiasK`), and flat levels (`semantic.dag`). Each is sound by itself; two at once
 * give no clear shape: spheres and floors pull against each other, and levels decide the height alone (ADR-2256).
 * This says which are on and what turns the others off. Nothing here is ever done unasked.
 */
import { LAYOUT_MODE_PATH, PHYSICS_PREFIX, actingValue, physicsField } from './physicsSettings';
import type { SettingGetter } from './layoutModes';
import type { SettingWrite } from '../state/settingWrites';

export interface HierarchyShape {
  id: 'spheres' | 'floors' | 'levels';
  label: string;
  on: (get: SettingGetter) => boolean;
  /** `null` when the layout mode itself asks for the shape, so that no setting turns it off */
  off: (get: SettingGetter) => SettingWrite | null;
}

const P = PHYSICS_PREFIX;

const byPull = (id: HierarchyShape['id'], label: string, key: string): HierarchyShape => {
  const pull = (get: SettingGetter, stored: number) => actingValue(physicsField(key).zeroIs, stored, get(LAYOUT_MODE_PATH));
  return {
    id,
    label,
    on: (get) => pull(get, Number(get(`${P}${key}`)) || 0) > 0,
    off: (get) => (pull(get, 0) > 0 ? null : { path: `${P}${key}`, value: 0 }),
  };
};

export const HIERARCHY_SHAPES: readonly HierarchyShape[] = [
  byPull('spheres', 'Spheres', 'dagBiasK'),
  byPull('floors', 'Floors', 'layerBiasK'),
  {
    id: 'levels',
    label: 'Levels',
    on: (get) => get(`${P}semantic.dag.enabled`) === true && Number(get(`${P}semantic.dag.levelAttraction`)) > 0,
    off: () => ({ path: `${P}semantic.dag.enabled`, value: false }),
  },
];

export interface KeepChoice {
  shape: HierarchyShape;
  writes: SettingWrite[];
}

/** `null` while at most one shape is on; otherwise those that are, and each one that can be kept alone. */
export function hierarchyConflict(get: SettingGetter): { on: HierarchyShape[]; keep: KeepChoice[] } | null {
  const on = HIERARCHY_SHAPES.filter((s) => s.on(get));
  if (on.length < 2) return null;
  const keep = on.flatMap((shape) => {
    const writes = on.filter((s) => s !== shape).map((s) => s.off(get));
    return writes.includes(null) ? [] : [{ shape, writes: writes as SettingWrite[] }];
  });
  return { on, keep };
}
