/**
 * How another person is shown: the colour their key gives them and the name they are called by.
 *
 * Both follow the headset (`xr-client/scripts/person_look.gd` and `avatar.gd`), so somebody has the
 * same colour and name on a screen as in a headset. `__tests__/personLook.test.ts` compares the
 * colours with that file.
 */
import { sha256 } from '@noble/hashes/sha256';

export type Surface = 'desk' | 'headset';

export const PERSON_COLOURS = [
  '#c7feab', '#2cd308', '#f5b0f0', '#890659', '#b4759c', '#5223b8', '#5d6ffb', '#c9130a',
] as const;
export const PALE = '#f2f5fa';
export const DARK = '#10141c';

/** The headset's name for somebody who gave none. */
const HEADSET_DEFAULT_NAME = 'XR User';

const pubkeyOf = (did: string): string => did.slice(did.lastIndexOf(':') + 1).trim().toLowerCase();

export function personColour(did: string): string {
  return PERSON_COLOURS[sha256(pubkeyOf(did))[0] % PERSON_COLOURS.length];
}

/** Same second digest byte as PersonLook.of_key. Bit 2 adds a crown. */
export function personMark(did: string): number {
  return sha256(pubkeyOf(did))[1] % 8;
}

/** The end of the key, which nobody can choose for themselves as they can a name. */
export const shortKey = (did: string): string => pubkeyOf(did).slice(-4);

/** The server has already made the name one short line. */
export function personName(name: string, did: string, surface: Surface): string {
  const chosen = name.trim();
  if (chosen !== '' && chosen !== HEADSET_DEFAULT_NAME) return chosen;
  return `${surface === 'desk' ? 'Desk user' : HEADSET_DEFAULT_NAME} ${shortKey(did)}`;
}

const channel = (hex: string, at: number): number => {
  const c = parseInt(hex.slice(at, at + 2), 16) / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};
const luminance = (hex: string): number =>
  0.2126 * channel(hex, 1) + 0.7152 * channel(hex, 3) + 0.0722 * channel(hex, 5);

/** Whichever of the two reads better on `background`. */
export function inkOn(background: string): string {
  const l = luminance(background);
  const pale = (luminance(PALE) + 0.05) / (l + 0.05);
  const dark = (l + 0.05) / (luminance(DARK) + 0.05);
  return pale >= dark ? PALE : DARK;
}

/**
 * A few letters for the chip, so that two people are not told apart by colour alone: the initials
 * of a chosen name, else the end of the key.
 */
export function initials(name: string, did: string): string {
  const chosen = name.trim();
  if (chosen === '' || chosen === HEADSET_DEFAULT_NAME) return shortKey(did).slice(-2);
  return chosen.split(/\s+/).slice(0, 2).map((word) => String.fromCodePoint(word.codePointAt(0) as number).toUpperCase()).join('');
}
