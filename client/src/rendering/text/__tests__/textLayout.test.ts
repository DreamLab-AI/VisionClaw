import { describe, expect, it } from 'vitest';
import { layoutTextInline, LINE_SPACING } from '../textLayout';
import type { GlyphAtlasResult } from '../GlyphAtlas';

const glyph = { advance: 0.5, emW: 0.5, emH: 1, xOffset: 0, yOffset: 0, u: 0, v: 0, w: 0, h: 0 };
const atlas = { lineHeight: 1.2, metrics: new Map([['a', glyph]]) } as unknown as GlyphAtlasResult;

/** The vertical offset of the one glyph of each line. */
function rows(sizes: number[]): number[] {
  const a = () => new Float32Array(40);
  const off = a();
  layoutTextInline(
    sizes.map((fontSize) => ({ text: 'a', fontSize, color: '#ffffff' })), atlas, Infinity,
    off, a(), a(), a(), a(), a(), 0, 0, 0, 1, 0, 10, { r: 0, g: 0, b: 0, set() { /* unused */ } },
  );
  return sizes.map((_, i) => off[i * 2 + 1]);
}

describe('lines of a label', () => {
  it('each lies under the one above by its own height, which is what callers reserve', () => {
    const step = atlas.lineHeight * LINE_SPACING;
    const [first, second, third] = rows([1.4, 0.8, 0.6]);
    expect(first).toBeCloseTo(0);
    expect(second).toBeCloseTo(-step * 0.8);
    expect(third).toBeCloseTo(-step * (0.8 + 0.6));
  });
});
