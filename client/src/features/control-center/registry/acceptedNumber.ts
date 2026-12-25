/**
 * The number that is stored for one that was typed in or asked for: held inside what the server
 * takes, which can be far more than the slider spans. `null` when there is no such number.
 */
import type { Accepts, RegistryField } from './types';

export function acceptedNumber(
  field: Pick<RegistryField, 'min' | 'max' | 'accepts' | 'whole'>,
  value: number,
): number | null {
  if (!Number.isFinite(value)) return null;
  const { min, max, above }: Accepts = field.accepts ?? { min: field.min, max: field.max };
  if (above !== undefined && value <= above) return null;
  const held = Math.min(max ?? Infinity, Math.max(min ?? -Infinity, value));
  return field.whole ? Math.round(held) : held;
}
