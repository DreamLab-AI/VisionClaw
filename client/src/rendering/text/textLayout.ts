import type { GlyphAtlasResult } from './GlyphAtlas';

// Fallback metrics for characters not in the atlas
const FALLBACK_ADVANCE = 0.5;

/** How far a line's lower edge lies under that of the line above, in its own glyph heights. */
export const LINE_SPACING = 1.1;

/** Advance width of `text` in ems, as the layouts below step it. */
export function measureEm(text: string, atlas: GlyphAtlasResult): number {
  let w = 0;
  for (const char of text) w += atlas.metrics.get(char)?.advance ?? FALLBACK_ADVANCE;
  return w;
}

const ELLIPSIS = '...';
/** Longest title drawn whatever the width allows. */
const MAX_TITLE_CHARS = 40;

/** Shorten a title to `maxEm`, ending in an ellipsis rather than mid-word. */
export function fitTitle(text: string, atlas: GlyphAtlasResult, maxEm: number): string {
  const chars = Array.from(text);
  if (chars.length <= MAX_TITLE_CHARS && measureEm(text, atlas) <= maxEm) return text;
  const room = maxEm - measureEm(ELLIPSIS, atlas);
  let kept = '';
  let w = 0;
  for (const char of chars.slice(0, MAX_TITLE_CHARS - ELLIPSIS.length)) {
    w += atlas.metrics.get(char)?.advance ?? FALLBACK_ADVANCE;
    if (w > room) break;
    kept += char;
  }
  return kept.trimEnd() + ELLIPSIS;
}

/**
 * Lay out multi-line label text, writing glyphs directly into pre-allocated
 * InstancedBufferAttribute arrays (no per-label allocation). Lines are centred
 * on the anchor; the first one's lower edge sits on it and the rest go down.
 * Returns the number of glyphs written.
 */
export function layoutTextInline(
  lines: ReadonlyArray<{ text: string; fontSize: number; color: string }>,
  atlas: GlyphAtlasResult,
  maxWidth: number,
  // Output arrays (pre-allocated, written starting at `offset`)
  localOffArr: Float32Array,
  scaleArr: Float32Array,
  uvRectArr: Float32Array,
  colorArr: Float32Array,
  opacityArr: Float32Array,
  labelPosArr: Float32Array,
  // Per-label values
  worldX: number,
  worldY: number,
  worldZ: number,
  opacity: number,
  offset: number,
  maxGlyphs: number,
  // Scratch color object (reused by caller to avoid allocation)
  tempColor: { r: number; g: number; b: number; set(c: string): void },
): number {
  let glyphIdx = offset;
  let lineOffsetY = 0;

  for (const line of lines) {
    if (glyphIdx >= maxGlyphs) break;

    const scale = line.fontSize;
    // By this line's own height, as the callers reserve it: a small line under a large name
    // would otherwise land on whatever stands below.
    if (line !== lines[0]) lineOffsetY += atlas.lineHeight * scale * LINE_SPACING;
    tempColor.set(line.color);
    const cr = tempColor.r, cg = tempColor.g, cb = tempColor.b;

    // First pass: compute total line width for centering
    let lineWidth = 0;
    for (const char of line.text) {
      const m = atlas.metrics.get(char);
      lineWidth += m ? m.advance * scale : FALLBACK_ADVANCE * scale;
    }

    const effectiveWidth = Math.min(lineWidth, maxWidth);
    let cursorX = -effectiveWidth * 0.5;
    let accumulated = 0;

    for (const char of line.text) {
      if (glyphIdx >= maxGlyphs) break;

      const m = atlas.metrics.get(char);
      if (!m) {
        accumulated += FALLBACK_ADVANCE * scale;
        cursorX += FALLBACK_ADVANCE * scale;
        if (accumulated > effectiveWidth) break;
        continue;
      }

      const glyphW = m.emW * scale;
      const glyphH = m.emH * scale;

      if (accumulated + m.advance * scale > effectiveWidth + 0.01) break;

      const i3 = glyphIdx * 3;
      const i2 = glyphIdx * 2;
      const i4 = glyphIdx * 4;

      labelPosArr[i3] = worldX;
      labelPosArr[i3 + 1] = worldY;
      labelPosArr[i3 + 2] = worldZ;

      localOffArr[i2] = cursorX + m.xOffset * scale;
      localOffArr[i2 + 1] = -lineOffsetY - m.yOffset * scale;

      scaleArr[i2] = glyphW;
      scaleArr[i2 + 1] = glyphH;

      uvRectArr[i4] = m.u;
      uvRectArr[i4 + 1] = m.v;
      uvRectArr[i4 + 2] = m.w;
      uvRectArr[i4 + 3] = m.h;

      colorArr[i3] = cr;
      colorArr[i3 + 1] = cg;
      colorArr[i3 + 2] = cb;

      opacityArr[glyphIdx] = opacity;

      cursorX += m.advance * scale;
      accumulated += m.advance * scale;
      glyphIdx++;
    }
  }

  return glyphIdx - offset;
}
