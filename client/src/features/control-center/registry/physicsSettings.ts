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
  /** stored as an integer */
  whole?: boolean;
  /** what the slider spans: the range one normally moves in */
  min?: number;
  max?: number;
  step?: number;
  track?: 'linear' | 'log';
  /** what a plain on/off button stores for "on" */
  on?: number;
}

export const PHYSICS_PREFIX = 'visualisation.graphs.knowledge.physics.';

export const PHYSICS_FIELD_ROWS = doc.fields as PhysicsFieldRow[];
const byPath = new Map(PHYSICS_FIELD_ROWS.map((r) => [r.path, r]));

/** Every plain default of the stored document, numbers, switches and choices. */
export const PHYSICS_FIELD_DEFAULTS = doc.defaults as Record<string, number | boolean | string>;

/** The layout modes the server stores, in panel order. */
export const LAYOUT_MODES = doc.layoutModes as string[];

export function physicsField(name: string): PhysicsFieldRow {
  const row = byPath.get(name);
  if (!row) throw new Error(`physics field ${name} is not in the server's table`);
  return row;
}

type SliderText = Omit<RegistryField, 'type' | 'path' | 'min' | 'max' | 'step' | 'track' | 'default' | 'accepts' | 'whole'>;

/** A slider for the physics field `text.key`: only its words are written by hand. */
export function physicsSlider(text: SliderText): RegistryField {
  const row = physicsField(text.key);
  const words = (text.description ?? '').replace(/\.$/, '');
  return {
    ...text,
    type: 'slider',
    min: row.min,
    max: row.max,
    step: row.step,
    accepts: row.accepts,
    ...(row.whole ? { whole: true } : {}),
    ...(row.track === 'log' ? { track: 'log' as const } : {}),
    path: `${PHYSICS_PREFIX}${row.path}`,
    description: `${words}. Default ${row.default}.`,
  };
}
