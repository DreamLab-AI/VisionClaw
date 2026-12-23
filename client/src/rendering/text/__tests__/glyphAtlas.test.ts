import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

/** jsdom has no 2D canvas: record what the atlas draws, with a wide glyph for every character. */
const calls: { op: 'stroke' | 'fill'; char: string; x: number; y: number }[] = [];
const ctx = {
  font: '', textBaseline: '', strokeStyle: '', fillStyle: '', lineWidth: 0, lineJoin: '',
  clearRect: () => {},
  measureText: (c: string) => ({ width: c.charCodeAt(0) > 0x2000 ? 48 : 34 }),
  strokeText: (char: string, x: number, y: number) => calls.push({ op: 'stroke', char, x, y }),
  fillText: (char: string, x: number, y: number) => calls.push({ op: 'fill', char, x, y }),
};

describe('glyph atlas (ADR-2186)', () => {
  beforeEach(() => {
    calls.length = 0;
    vi.resetModules();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(ctx as never);
  });
  afterEach(() => { vi.restoreAllMocks(); });

  it('holds every Latin-1 and Latin Extended-A letter', async () => {
    const { createGlyphAtlas } = await import('../GlyphAtlas');
    const { metrics } = createGlyphAtlas();
    for (const word of ['Å', 'é', 'ß', 'ñ', 'Ø', 'Łódź', 'Dvořák', 'Şişli', 'Erdős', 'ÿ', 'ſ', '“x” – y…']) {
      for (const c of word) expect(metrics.has(c), `${word}: ${c}`).toBe(true);
    }
    for (let c = 0x100; c <= 0x17f; c++) expect(metrics.has(String.fromCodePoint(c))).toBe(true);
  });

  it('gives each glyph its own cell with room for the outline', async () => {
    const { createGlyphAtlas } = await import('../GlyphAtlas');
    const { metrics } = createGlyphAtlas();
    const cells = [...metrics.values()].map((m) => ({ x0: m.u, x1: m.u + m.w, y0: m.v, y1: m.v + m.h }));
    for (const c of cells) { expect(c.x1).toBeLessThanOrEqual(1); expect(c.y1).toBeLessThanOrEqual(1); }
    for (let a = 0; a < cells.length; a++) for (let b = a + 1; b < cells.length; b++) {
      const p = cells[a], q = cells[b];
      expect(p.x0 < q.x1 - 1e-9 && q.x0 < p.x1 - 1e-9 && p.y0 < q.y1 - 1e-9 && q.y0 < p.y1 - 1e-9).toBe(false);
    }
    // the stroke reaches lineWidth / 2 beyond the glyph; the quad starts that much earlier
    const first = metrics.get('A')!;
    expect(-first.xOffset * 48).toBeGreaterThan(ctx.lineWidth / 2);
    expect(calls.filter((c) => c.op === 'stroke')).toHaveLength(calls.length / 2);
  });
});
