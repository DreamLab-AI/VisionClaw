import * as THREE from 'three';

/** Colour science for the palette checks: Machado 2009 simulation, CIEDE2000, WCAG contrast. */
type V3 = [number, number, number];
export const VISION: Record<string, V3[]> = {
  normal: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
  protan: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
  deutan: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]],
};
/** Rare (about 1 in 10,000), so held to a lower separation than the two above. */
export const TRITAN: V3[] = [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.3039]];
/** Linear RGB (three converts from sRGB on set). */
export const linear = (hex: string): V3 => new THREE.Color(hex).toArray() as V3;
export const apply = (m: V3[], c: V3): V3 => m.map((r) => Math.min(1, Math.max(0, r[0] * c[0] + r[1] * c[1] + r[2] * c[2]))) as V3;
export function lab([r, g, b]: V3): V3 {
  const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : (t * 24389 / 27 + 16) / 116);
  const x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
  const y = f(0.2126729 * r + 0.7151522 * g + 0.072175 * b);
  const z = f((0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
const rad = Math.PI / 180;
export function deltaE2000(p: V3, q: V3): number {
  const [L1, a1, b1] = p, [L2, a2, b2] = q;
  const cb = (Math.hypot(a1, b1) + Math.hypot(a2, b2)) / 2;
  const g = 0.5 * (1 - Math.sqrt(cb ** 7 / (cb ** 7 + 25 ** 7)));
  const x1 = a1 * (1 + g), x2 = a2 * (1 + g);
  const c1 = Math.hypot(x1, b1), c2 = Math.hypot(x2, b2);
  const hue = (y: number, x: number) => ((Math.atan2(y, x) / rad) + 360) % 360;
  const h1 = hue(b1, x1), h2 = hue(b2, x2);
  let dh = h2 - h1;
  if (dh > 180) dh -= 360; else if (dh < -180) dh += 360;
  const dH = 2 * Math.sqrt(c1 * c2) * Math.sin((dh / 2) * rad);
  const Lm = (L1 + L2) / 2, Cm = (c1 + c2) / 2;
  const hm = (h1 + h2) / 2 + (Math.abs(h1 - h2) > 180 ? 180 : 0);
  const T = 1 - 0.17 * Math.cos((hm - 30) * rad) + 0.24 * Math.cos(2 * hm * rad)
    + 0.32 * Math.cos((3 * hm + 6) * rad) - 0.2 * Math.cos((4 * hm - 63) * rad);
  const sl = 1 + (0.015 * (Lm - 50) ** 2) / Math.sqrt(20 + (Lm - 50) ** 2);
  const sc = 1 + 0.045 * Cm, sh = 1 + 0.015 * Cm * T;
  const rt = -2 * Math.sqrt(Cm ** 7 / (Cm ** 7 + 25 ** 7)) * Math.sin(60 * Math.exp(-(((hm - 275) / 25) ** 2)) * rad);
  const u = (L2 - L1) / sl, v = (c2 - c1) / sc, w = dH / sh;
  return Math.sqrt(u * u + v * v + w * w + rt * v * w);
}
const luminance = (hex: string) => { const [r, g, b] = linear(hex); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
export const contrast = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};
