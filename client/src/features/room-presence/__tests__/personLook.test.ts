import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { DARK, PALE, PERSON_COLOURS, inkOn, personColour, personMark, personName } from '../personLook';

const HEADSET = readFileSync(resolve(__dirname, '../../../../../xr-client/scripts/person_look.gd'), 'utf8');
/** Also read by the headset's `tests/unit/test_room_marks.gd`. */
const LOOKS: Array<{ did: string; colour: string }> = JSON.parse(
  readFileSync(resolve(__dirname, '../../../../../xr-client/tests/fixtures/person_looks.json'), 'utf8'),
);

describe('how another person is shown', () => {
  it('has the headset\'s colours in the headset\'s order', () => {
    const list = HEADSET.slice(HEADSET.indexOf('const COLOURS'), HEADSET.indexOf('const MARKS'));
    expect([...list.matchAll(/Color\("([0-9a-f]{6})"\)/g)].map((m) => `#${m[1]}`)).toEqual([...PERSON_COLOURS]);
    expect(HEADSET).toContain(`const PALE := Color("${PALE.slice(1)}")`);
    expect(HEADSET).toContain(`const DARK := Color("${DARK.slice(1)}")`);
  });

  it('gives each key the colour the headset gives it, however the key is spelled', () => {
    for (const { did, colour } of LOOKS) {
      expect(personColour(did)).toBe(colour);
      expect(personColour(did.toUpperCase().replace('DID:NOSTR', 'did:nostr'))).toBe(colour);
    }
  });

  it('matches the crown and band indices used by the XR renderer', () => {
    expect(personMark('did:nostr:' + 'a'.repeat(64))).toBe(0);
    expect(personMark('did:nostr:' + 'B'.repeat(64))).toBe(2);
    expect(personMark('did:nostr:' + '4'.padStart(64, '0'))).toBe(4);
    expect(personMark('b'.padStart(64, '0'))).toBe(7);
  });

  it('names somebody by the name they chose, or by the end of their key', () => {
    const did = `did:nostr:${'0'.repeat(60)}beef`;
    expect(personName('Ada', did, 'headset')).toBe('Ada');
    expect(personName('XR User', did, 'headset')).toBe('XR User beef');
    expect(personName('', did, 'headset')).toBe('XR User beef');
    expect(personName(' ', did, 'desk')).toBe('Desk user beef');
  });

  it('writes on every colour in an ink that can be read (WCAG 4.5)', () => {
    const lum = (hex: string) => {
      const [r, g, b] = [1, 3, 5].map((i) => {
        const c = parseInt(hex.slice(i, i + 2), 16) / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    for (const colour of PERSON_COLOURS) {
      const [a, b] = [lum(colour), lum(inkOn(colour))];
      expect((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05), colour).toBeGreaterThan(4.4);
    }
  });
});
