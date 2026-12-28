/**
 * Control Center registry types — the build contract for the settings SSOT.
 *
 * `RegistryField.path` strings are the FROZEN backend contract: routing in
 * api/settings/endpoints.ts prefix-matches these exact strings. Never rename
 * a path here; presentation restructures around them.
 */

import type { LucideIcon } from 'lucide-react';

export type ControlType =
  | 'slider'
  | 'toggle'
  | 'color'
  | 'select'
  | 'text'
  | 'action-button'
  | 'nostr-button'
  | 'readonly';

/** What a `readonly` field displays (default: the renderer capabilities). */
export type ReadoutKind = 'renderer' | 'nodeFilterCount';

/** What the server stores for a number; a missing end is open. */
export interface Accepts {
  min?: number;
  max?: number;
  /** more than this, not equal to it */
  above?: number;
}

export interface RegistryField {
  /** unique within its group */
  key: string;
  label: string;
  type: ControlType;
  /** FROZEN backend dot-path — SSOT, never edit the string */
  path?: string;
  /** transient client-local key (analytics grouping); mutually exclusive with path */
  localKey?: string;
  /** seed value for a transient localKey field; for a stored one, what acts while nothing is stored (the row shows it) */
  default?: string | number | boolean;
  /** the setting whose stored value acts, ahead of `default`, while nothing is stored here */
  elseFrom?: string;
  min?: number;
  max?: number;
  step?: number;
  /** `log` spreads the range by ratio (registry/sliderTrack.ts); the stored number is unchanged. */
  track?: 'log';
  /** what the number field takes, when that is more than the slider spans (`min`..`max`) */
  accepts?: Accepts;
  /** stored as an integer */
  whole?: boolean;
  options?: string[];
  /** Display labels for `options` (stored value → label). Unlisted options show the stored value. */
  optionLabels?: Record<string, string>;
  /** 'reset_layout' | 'refresh_graph' | 'toggle-webgpu' | 'toggle-agent-offsets' | 'run_clustering' */
  action?: string;
  description?: string;
  /** divider label within the group */
  subgroup?: string;
  showWhen?: { localKey: string; equals: string };
  isPowerUserOnly?: boolean;
  /**
   * The setting that must hold for this value to act, and the short reason the row
   * shows when it does not. The control stays usable: the value is still stored. A number holds
   * while what acts of it is above 0 (`equals: 'above0'`; see `zeroIs`). `shipped` stands for a switch not read yet; without it, on.
   */
  actsWhen?: { path: string; equals: boolean | string; otherwise: string; shipped?: boolean };
  /** what a stored 0 stands for, by layout mode; the row shows the number that acts */
  zeroIs?: Record<string, number>;
  /** id of a macro that co-drives this path (dims the row while macro active) */
  macro?: string;
  /**
   * Source group id (the group file that declares the field). Set by the section
   * assembler; pathless test ids stay `setting-{sourceGroup}.{key}` so they do not
   * change when a field moves section (ADR-2189).
   */
  sourceGroup?: string;
  /** Storage scope for a pathless action whose effect is stored (e.g. reset_layout → shared). */
  scope?: SettingScope;
  /** For `readonly` fields: what the row displays (default `renderer`). */
  readout?: ReadoutKind;
}

/**
 * Where a setting is stored, derived from its server bucket (ADR-2189 §2):
 * `shared` — the one global physics document: it moves the layout for every viewer and the headset;
 * `server` — a server document stored under one constant key (`visual`, `rendering`,
 *            `quality_gates`, `node_filter`): every viewer loads it, so it is not per account;
 * `browser` — this browser only (localStorage).
 */
export type SettingScope = 'shared' | 'server' | 'browser';

export interface RegistryGroup {
  /** Source groups: 'motion' | 'look' | … ; sections: 'layers' | 'explore' | … (ADR-2189). */
  id: string;
  /** e.g. 'Layout' */
  label: string;
  icon: LucideIcon;
  description: string;
  /** Sections carry '1'..'7' (ADR-2189); source groups carry none. */
  hotkey?: string;
  /** coarse subtree paths for ensureLoaded() on first open */
  loadPaths: string[];
  fields: RegistryField[];
}

/**
 * Icon-free view of a group — the pure-data shape the group files export and the
 * manifest emitter consumes. `settingsRegistry.ts` re-attaches the LucideIcon to
 * produce a full RegistryGroup. Keeping icons out of this shape lets the emitter
 * (ts-node, no bundler) import group data without pulling in lucide-react/React.
 */
export type GroupData = Omit<RegistryGroup, 'icon'>;

/** A drag's start and limits, in dial positions; `at`, `min` and `max` may lie outside 0..1. */
export interface DialTravel {
  at: number;
  min: number;
  max: number;
}

export interface MacroDef {
  id: string;
  label: string;
  icon: LucideIcon;
  /** forward write: t in [0..1] → path writes. `get` reads the settings, because which
   *  layout value acts depends on two of them (layoutModes.ts). */
  apply: (t: number, get: (path: string) => unknown) => Array<{ path: string; value: number | boolean }>;
  /** one key press, by a share of the turn; nothing when it cannot be taken back. Without it a press is `apply`. */
  step?: (by: number, get: (path: string) => unknown) => Array<{ path: string; value: number | boolean }>;
  /** where a drag starts and how far it may go, when a stored value can stand beyond the dial; else 0..1 from `derive` */
  travel?: (get: (path: string) => unknown) => DialTravel;
  /** read-back: derive dial position [0..1] from current settings */
  derive: (get: (path: string) => unknown) => number;
  /** strongest scope over the paths `apply` writes (derived in macros.ts, never hand-set) */
  scope: SettingScope;
  /** plain-language readout of what the dial currently sets (the dial's aria-valuetext) */
  describe: (get: (path: string) => unknown) => string;
}

export interface ManifestEntry {
  key: string;
  path: string | null;
  testid: string;
  control: ControlType;
  /** section id (ADR-2189): the rail entry / hotkey that opens this control */
  group: string;
  /** the group file that declares the field */
  sourceGroup: string;
  /** subsection label within the section */
  subgroup: string;
  scope: SettingScope;
  label: string;
  min?: number;
  max?: number;
  step?: number;
  /** on a `log` slider the native input holds the thumb's place, not the value */
  track?: 'log';
  action?: string;
  clientOnly: boolean;
  /** inferred endpoint bucket: physics|rendering|qualityGates|nodeFilter|constraints|visual|null */
  server: string | null;
}
