/**
 * The numeric physics settings as the server defines them: `physicsFields.json` is emitted from
 * the Rust table (`physics_fields::PHYSICS_FIELDS`) and pinned to it by a Rust test. Ranges,
 * steps and defaults are read from here and typed in nowhere else; the headset loads the same
 * document. Free of React and lucide, so the manifest emitter can import it.
 */
import type { Accepts, RegistryField } from './types';
import doc from './physicsFields.json';

export interface PhysicsFieldRow {
  /** wire name below `physics` */
  path: string;
  default: number;
  /** what the server takes; a missing end is open */
  accepts: Accepts;
  /** what a stored 0 stands for, by layout mode (SimulationParams::resolve_mode_defaults) */
  zeroIs?: Record<string, number>;
  /** stored as an integer */
  whole?: boolean;
  /** what the slider spans: the range one normally moves in */
  min?: number;
  max?: number;
  step?: number;
  track?: 'linear' | 'log';
  /** the words of a setting that the headset shows too; the others have theirs where they are placed */
  label?: string;
  description?: string;
  /** the number that must act (be above 0) for this one to act */
  actsWhile?: string;
  /** what a plain on/off button stores for "on" */
  on?: number;
}

export const PHYSICS_PREFIX = 'visualisation.graphs.knowledge.physics.';

export const PHYSICS_FIELD_ROWS = doc.fields as PhysicsFieldRow[];
const byPath = new Map(PHYSICS_FIELD_ROWS.map((r) => [r.path, r]));

/** Every plain default of the stored document, numbers, switches and choices. */
export const PHYSICS_FIELD_DEFAULTS = doc.defaults as Record<string, number | boolean | string>;

/** `actsWhen.equals` of a number that acts while another is above 0. */
export const ABOVE_0 = 'above0';

export const LAYOUT_MODE_PATH = `${PHYSICS_PREFIX}layoutMode`;

/** The number that acts for the stored one: in some layout modes a 0 stands for the mode's own. */
export function actingValue(zeroIs: Record<string, number> | undefined, stored: number, mode: unknown): number {
  return stored <= 0 && typeof mode === 'string' ? (zeroIs?.[mode] ?? stored) : stored;
}

/** The layout modes the server stores, in panel order. */
export const LAYOUT_MODES = doc.layoutModes as string[];

/** Display names for the stored physics.layoutMode values (ADR-2140). */
export const LAYOUT_MODE_LABELS: Record<string, string> = {
  forceDirected: 'Force directed',
  hierarchical: 'Hierarchical',
  radial: 'Radial',
  dagLeftRight: 'Hierarchical, left to right',
  typeClustering: 'Type clustering',
  spectral: 'Spectral',
  clustered: 'Clustered',
  temporal: 'Temporal',
};

export function layoutModeLabel(mode: string | undefined): string {
  if (!mode) return '';
  return LAYOUT_MODE_LABELS[mode] ?? mode;
}

export function physicsField(name: string): PhysicsFieldRow {
  const row = byPath.get(name);
  if (!row) throw new Error(`physics field ${name} is not in the server's table`);
  return row;
}

type SliderText = { label?: string } & Omit<RegistryField, 'label' | 'type' | 'path' | 'min' | 'max' | 'step' | 'track' | 'default' | 'accepts' | 'whole' | 'zeroIs'>;

/** A slider for the physics field `text.key`: only its words are written by hand, where the table has none. */
export function physicsSlider(text: SliderText): RegistryField {
  const row = physicsField(text.key);
  const words = (row.description ?? text.description ?? '').replace(/\.$/, '');
  const label = row.label ?? text.label;
  if (!label) throw new Error(`physics field ${text.key} has no label`);
  return {
    ...text,
    label,
    ...(row.actsWhile
      ? { actsWhen: { path: `${PHYSICS_PREFIX}${row.actsWhile}`, equals: ABOVE_0, otherwise: `Idle while "${physicsField(row.actsWhile).label}" is 0` } }
      : {}),
    type: 'slider',
    min: row.min,
    max: row.max,
    step: row.step,
    accepts: row.accepts,
    ...(row.zeroIs ? { zeroIs: row.zeroIs } : {}),
    ...(row.whole ? { whole: true } : {}),
    ...(row.track === 'log' ? { track: 'log' as const } : {}),
    path: `${PHYSICS_PREFIX}${row.path}`,
    description: `${words}. Default ${row.default}.`,
  };
}
