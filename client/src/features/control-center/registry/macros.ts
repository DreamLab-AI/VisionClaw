/**
 * Macro layer — the 5 dock dials (ADR-2189 names: Spread, Glow, Motion, Labels, Atmosphere), that write to existing FROZEN paths via a transfer
 * function over t ∈ [0..1], and read them back (`derive`) for their at-rest position.
 * No macro introduces a new path; every path here also appears as a RegistryField
 * (annotated `macro: '<id>'`). See spec §1.1.
 */
import type { LucideIcon } from 'lucide-react';
// @ts-ignore - Atom exists in lucide-react but its type export lags the runtime.
import { Atom } from 'lucide-react';
import { Sun, Wind, Tags, CloudFog } from 'lucide-react';
import type { MacroDef } from './types';
import { physicsField } from './physicsSettings';
import { scopeFor, strongestScope } from './manifest';
import { ADAPTIVE_SPEED_PATH, LIN_LOG_PATH, adaptiveSpeedOn, linLogOn, type SettingGetter } from './layoutModes';

const clamp01 = (v: number): number => Math.max(0, Math.min(1, v));
const num = (get: SettingGetter, path: string, fallback: number): number => {
  const v = get(path);
  return typeof v === 'number' && Number.isFinite(v) ? v : fallback;
};

const P = 'visualisation.graphs.knowledge.physics.';
const S = 'visualisation.sceneEffects.';
/** The stored physics value, or the server's default until it has loaded. */
const physics = (get: SettingGetter, key: string): number => num(get, `${P}${key}`, physicsField(key).default);

const G = 'visualisation.graphView.';
const KG = 'visualisation.graphTypeVisuals.knowledgeGraph.';

/** ADR-2186 overview-label budget range the Labels dial spans, on the registry slider's step grid. */
const LABEL_BUDGET_MAX = 120;
const LABEL_BUDGET_STEP = 5;

/**
 * Spread in LinLog mode: scalingRatio 0.01 → 1 on a log scale, so the shipped 0.1
 * sits mid-dial. The slider goes to 100, but 10 already scatters the layout.
 */
const spreadToScalingRatio = (t: number): number => Number((0.01 * 100 ** t).toFixed(4));
const scalingRatioToSpread = (v: number): number => clamp01(Math.log10(Math.max(v, 0.01) / 0.01) / 2);

/**
 * The five dock dials (ADR-2189 §3). Ids are stable (`macro-<id>` test ids and the
 * `macro:` field annotations key on them); labels carry the ADR-2189 names.
 * Each dial's `scope` is derived from the paths it writes (see MACROS below).
 */
const MACRO_DEFS: Array<Omit<MacroDef, 'scope'>> = [
  {
    id: 'density',
    // Was "Density": turning it up spreads nodes APART, so the old name read backwards.
    label: 'Spread',
    icon: Atom,
    // Writes the repulsion the current mode reads. centerGravityK acts in both modes.
    apply: (t, get) => [
      ...(linLogOn(get)
        ? [{ path: `${P}scalingRatio`, value: spreadToScalingRatio(t) }]
        : [
            { path: `${P}repelK`, value: 40 + t * 360 },    // 40 → 400
            { path: `${P}restLength`, value: 20 + t * 100 }, // 20 → 120
          ]),
      { path: `${P}centerGravityK`, value: 0.4 - t * 0.3 }, // 0.40 → 0.10
    ],
    derive: (get) =>
      linLogOn(get)
        ? scalingRatioToSpread(physics(get, 'scalingRatio'))
        : clamp01((physics(get, 'repelK') - 40) / 360),
    describe: (get) =>
      linLogOn(get)
        ? `repulsion ${physics(get, 'scalingRatio').toFixed(2)}, centre gravity ${physics(get, 'centerGravityK').toFixed(2)}`
        : `repulsion ${Math.round(physics(get, 'repelK'))}, spacing ${Math.round(physics(get, 'restLength'))}`,
  },
  {
    id: 'luminosity',
    // Was "Luminosity". ADR-2182 limits bloom to emphasis, so the dial no longer
    // switches bloom on or off: it sets glow strength, the gems' own glow and pulse, and ambient light. What glows
    // is graphView.nodes.bloomScope (Look › Emphasis glow): emphasised nodes by
    // default, the whole scene, or nothing.
    label: 'Glow',
    icon: Sun,
    apply: (t) => [
      { path: 'visualisation.glow.intensity', value: Math.round(1.5 * t * 20) / 20 },                 // 0 → 1.5, step 0.05
      { path: `${KG}gemGlow`, value: Math.round(1.125 * t * 40) / 40 },                                 // 0 → 1.125, step 0.025
      { path: `${KG}gemPulse`, value: Math.round(0.3 * t * 100) / 100 },                                // 0 → 0.3, step 0.01
      { path: 'visualisation.rendering.ambientLightIntensity', value: Math.round((0.2 + t * 1.2) * 10) / 10 }, // 0.2 → 1.4, step 0.1
    ],
    derive: (get) => clamp01(num(get, 'visualisation.glow.intensity', 0) / 1.5),
    describe: (get) => {
      const scope = get(`${G}nodes.bloomScope`);
      const what = scope === 'scene' ? 'whole scene' : scope === 'off' ? 'glow off' : 'emphasised nodes';
      return `glow ${num(get, 'visualisation.glow.intensity', 0).toFixed(2)} (${what}), ambient light ${num(get, 'visualisation.rendering.ambientLightIntensity', 0.2).toFixed(1)}`;
    },
  },
  {
    id: 'motion',
    label: 'Motion',
    icon: Wind,
    apply: (t) => [
      { path: `${P}globalSpeed`, value: 0.05 + t * 1.95 }, // 0.05 → 2.0
      { path: `${P}damping`, value: 0.98 - t * 0.33 },     // 0.98 → 0.65 (inverse)
      { path: `${P}temperature`, value: 0.6 * t },         // 0 → 0.6
    ],
    // Read back the value that acts: globalSpeed with adaptive speed on, damping without it.
    derive: (get) =>
      adaptiveSpeedOn(get)
        ? clamp01((physics(get, 'globalSpeed') - 0.05) / 1.95)
        : clamp01((0.98 - physics(get, 'damping')) / 0.33),
    describe: (get) =>
      adaptiveSpeedOn(get)
        ? `speed ${physics(get, 'globalSpeed').toFixed(2)}`
        : `damping ${physics(get, 'damping').toFixed(2)}`,
  },
  {
    id: 'focus',
    // Was "Focus" (label draw distance + font size). ADR-2186 replaced distance
    // culling with a priority-ranked budget: the dial sets how many of the most
    // important nodes carry a label at overview zoom, 0 → 120, on the registry
    // slider's step of 5 so the dial and the slider never disagree.
    label: 'Labels',
    icon: Tags,
    apply: (t) => [
      { path: `${G}labels.budget`, value: Math.round((t * LABEL_BUDGET_MAX) / LABEL_BUDGET_STEP) * LABEL_BUDGET_STEP },
    ],
    derive: (get) => clamp01(num(get, `${G}labels.budget`, 40) / LABEL_BUDGET_MAX),
    describe: (get) => `${Math.round(num(get, `${G}labels.budget`, 40))} overview labels`,
  },
  {
    id: 'atmosphere',
    label: 'Atmosphere',
    icon: CloudFog,
    apply: (t) => [
      { path: `${S}enabled`, value: t > 0 },
      { path: `${S}particleOpacity`, value: 0.8 * t }, // 0 → 0.8
      { path: `${S}wispOpacity`, value: 0.8 * t },     // 0 → 0.8
      { path: `${S}fogOpacity`, value: 0.12 * t },     // 0 → 0.12
    ],
    derive: (get) => clamp01(num(get, `${S}particleOpacity`, 0) / 0.8),
    describe: (get) => `particles ${Math.round(num(get, `${S}particleOpacity`, 0) * 100)}%, fog ${Math.round((num(get, `${S}fogOpacity`, 0) / 0.12) * 100)}%`,
  },
];

/** A dial's writes at `ts`, in every combination of the two layout flags. */
function writesInEveryMode(m: Pick<MacroDef, 'apply'>, ts: number[]): string[] {
  const paths = new Set<string>();
  for (const linLog of [true, false]) {
    for (const adaptive of [true, false]) {
      const get: SettingGetter = (p) => (p === LIN_LOG_PATH ? linLog : p === ADAPTIVE_SPEED_PATH ? adaptive : undefined);
      for (const t of ts) for (const w of m.apply(t, get)) paths.add(w.path);
    }
  }
  return [...paths];
}

/**
 * Each dial's scope is the strongest scope of the paths it writes, so the dock and
 * the settings rows can never disagree about where a value is stored.
 */
export const MACROS: MacroDef[] = MACRO_DEFS.map((m) => ({
  ...m,
  scope: strongestScope(writesInEveryMode(m, [0, 0.5, 1]).map(scopeFor)),
}));

export const MACROS_BY_ID: Record<string, MacroDef> = Object.fromEntries(
  MACROS.map((m) => [m.id, m]),
);

/**
 * Every path a macro writes in any mode, and the two flags that pick the mode. The
 * dock loads these, and a test proves none is off-registry.
 */
export const MACRO_PATHS: string[] = Array.from(
  new Set([...MACROS.flatMap((m) => writesInEveryMode(m, [0.5])), LIN_LOG_PATH, ADAPTIVE_SPEED_PATH]),
);
