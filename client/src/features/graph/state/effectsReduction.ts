/**
 * How far this page has cut the scene effects to keep up its frame rate (`useFpsMonitor`).
 * Never stored and never written to the settings.
 */
import { useSyncExternalStore } from 'react';
import type { SceneEffectsSettings } from '../../settings/config/settings';

/** 0 full, 1 fewer particles and a coarser haze, 2 also no wisps, 3 no effects. */
export const MAX_EFFECTS_REDUCTION = 3;

let level = 0;
const listeners = new Set<() => void>();

export function setEffectsReduction(next: number): void {
  if (next === level) return;
  level = next;
  listeners.forEach((listener) => listener());
}

export function useEffectsReduction(): number {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    () => level,
  );
}

/** What to draw for the stored `effects` at `reduction`: never more than was chosen. */
export function reducedEffects(effects: SceneEffectsSettings | undefined, reduction: number): SceneEffectsSettings | undefined {
  if (reduction <= 0) return effects;
  return {
    ...effects,
    enabled: reduction < 3 && effects?.enabled !== false,
    particleCount: Math.min(effects?.particleCount ?? 256, reduction < 2 ? 128 : 64),
    atmosphereResolution: Math.min(effects?.atmosphereResolution ?? 128, 64),
    wispsEnabled: reduction < 2 && effects?.wispsEnabled !== false,
  };
}
