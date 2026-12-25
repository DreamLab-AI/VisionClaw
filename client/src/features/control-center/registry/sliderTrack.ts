/**
 * Where a value sits on its slider. A `log` track gives each decade the same length, for a range
 * whose useful values sit near the bottom (gravity runs to 5 and ships at 0.002). It only places
 * the thumb: the number shown is the number stored.
 */
import type { RegistryField } from './types';

type Track = Pick<RegistryField, 'min' | 'max' | 'step' | 'track'>;

/** Thumb positions on a log track. */
export const LOG_TRACK_STEPS = 500;

const ends = (f: Track) => {
  const min = f.min ?? 0;
  const max = f.max ?? 100;
  // A log scale has no zero: the first position stands for it, the next for one step.
  const foot = min > 0 ? min : (f.step ?? max / LOG_TRACK_STEPS);
  return { min, max, foot, ratio: Math.log(max / foot) };
};

/** 0..1 along the track. */
export function trackPosition(f: Track, value: number): number {
  const { min, max, foot, ratio } = ends(f);
  if (f.track !== 'log') return Math.min(1, Math.max(0, (value - min) / (max - min)));
  if (value < foot) return 0;
  const first = min > 0 ? 0 : 1 / LOG_TRACK_STEPS;
  return Math.min(1, first + (1 - first) * (Math.log(value / foot) / ratio));
}

/** The value at 0..1 along the track; three figures on a log track. */
export function trackValue(f: Track, position: number): number {
  const { min, max, foot, ratio } = ends(f);
  const t = Math.min(1, Math.max(0, position));
  if (f.track !== 'log') return min + t * (max - min);
  if (t >= 1) return max;
  const first = min > 0 ? 0 : 1 / LOG_TRACK_STEPS;
  if (t < first || t === 0) return min;
  return Number((foot * Math.exp(ratio * ((t - first) / (1 - first)))).toPrecision(3));
}
