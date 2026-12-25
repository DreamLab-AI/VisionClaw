/**
 * heatColor: normalised attention heat (0..1) as a brightening of a node's own colour.
 *
 * Heat brightens and keeps the hue: every channel is multiplied by the same gain. The desktop
 * applies `heatGain` as it is, since its tone mapping takes values above 1 (a strong colour gets a little paler). The headset draws
 * without that headroom and caps the gain so that the brightest channel reaches 1 at most;
 * `heatBrightenFactor` is that rule, kept here as the source of the headset's parity fixtures.
 */

/** Luminance gain per unit heat. A fresh touch (heat ~0.49) lifts up to ~1.39x,
 *  a hammered node (heat ~0.86) up to ~1.69x: a clear pop. */
export const HEAT_BRIGHTEN_K = 0.8;

/** Multiplicative gain for a normalised 0..1 heat. */
export function heatGain(heat: number): number {
  return 1 + Math.max(0, heat) * HEAT_BRIGHTEN_K;
}

/**
 * Ratio-preserving brighten factor for a base RGB (0..1) at the given heat.
 * Returns a scalar `f >= 1` such that `(r,g,b) * f` brightens the colour while
 * keeping the brightest channel <= 1, so hue and saturation survive (never white)
 * and heat never darkens. `heat = 0` (or an already-saturated colour) is identity.
 */
export function heatBrightenFactor(r: number, g: number, b: number, heat: number): number {
  const gain = heatGain(heat);
  const maxc = Math.max(r, g, b);
  if (maxc <= 0) return gain; // black stays black; nothing to over-drive
  // Cap so max channel hits at most 1 (ratio preserved), and floor at 1 so an
  // already-clipping base colour is left untouched rather than dimmed.
  return Math.max(1, Math.min(gain, 1 / maxc));
}
