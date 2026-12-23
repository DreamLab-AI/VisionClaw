import * as THREE from 'three';

export interface GlyphMetrics {
  u: number;  // UV origin x (0..1)
  v: number;  // UV origin y (0..1)
  w: number;  // UV width (0..1)
  h: number;  // UV height (0..1)
  emW: number;  // drawn quad width, ems
  emH: number;  // drawn quad height, ems
  advance: number;  // horizontal advance in normalized units
  xOffset: number;  // bearing offset
  yOffset: number;  // baseline offset
}

export interface GlyphAtlasResult {
  texture: THREE.CanvasTexture;
  metrics: Map<string, GlyphMetrics>;
  lineHeight: number;  // normalized line height
}

const range = (from: number, to: number): string =>
  Array.from({ length: to - from + 1 }, (_, i) => String.fromCodePoint(from + i)).join('');

/** Printable ASCII, Latin-1, Latin Extended-A, typographic punctuation and the symbols the metadata lines use. */
export const ATLAS_CHARS =
  range(0x20, 0x7e) +
  range(0xa1, 0xac) + range(0xae, 0xff) + // not the no-break space or the invisible soft hyphen
  range(0x100, 0x17f) +
  '\u00A0\u2013\u2014\u2018\u2019\u201C\u201D\u2022\u2026\u20AC' +
  '\u25CF\u25C7\u25CB\u25C9\u27E8\u27E9\u21B3\u26A1\u2665\u2713\u26A0\u2605\u2606';

/** Wide enough for every character above in half the height; the row packer throws when it is not. */
const ATLAS_WIDTH = 2048;
const ATLAS_HEIGHT = 1024;
const GLYPH_FONT_SIZE = 48;
/** Black outline drawn this far beyond the glyph edge, atlas px (about 1.5 CSS px at a 13 px label). */
const OUTLINE = 5.5;
/** Room for the outline, plus a texel so linear filtering never reaches a neighbour. */
const GLYPH_PADDING = Math.ceil(OUTLINE) + 1;
/** Text box above and below the baseline, ems: room for accented capitals and descenders. */
const ASCENT = 1.0;
const DESCENT = 0.27;

let _cached: GlyphAtlasResult | null = null;

export function createGlyphAtlas(fontSize: number = GLYPH_FONT_SIZE): GlyphAtlasResult {
  if (_cached) return _cached;

  const canvas = document.createElement('canvas');
  canvas.width = ATLAS_WIDTH;
  canvas.height = ATLAS_HEIGHT;
  const ctx = canvas.getContext('2d')!;

  ctx.clearRect(0, 0, ATLAS_WIDTH, ATLAS_HEIGHT);

  ctx.font = `${fontSize}px system-ui, sans-serif`;
  ctx.textBaseline = 'alphabetic';
  // Black outline, white fill: the material reads red as fill and alpha as coverage.
  ctx.strokeStyle = '#000000';
  ctx.lineWidth = OUTLINE * 2;
  ctx.lineJoin = 'round';
  ctx.fillStyle = '#ffffff';

  const metrics = new Map<string, GlyphMetrics>();
  const ascent = Math.ceil(ASCENT * fontSize);
  const charHeight = ascent + Math.ceil(DESCENT * fontSize) + GLYPH_PADDING * 2;

  let cursorX = 0;
  let cursorY = 0;

  for (const char of ATLAS_CHARS) {
    const measured = ctx.measureText(char);
    const charWidth = Math.ceil(measured.width) + GLYPH_PADDING * 2;

    // Wrap to next row if needed
    if (cursorX + charWidth > ATLAS_WIDTH) {
      cursorX = 0;
      cursorY += charHeight;
    }
    if (cursorY + charHeight > ATLAS_HEIGHT) throw new Error('glyph atlas is full');

    ctx.strokeText(char, cursorX + GLYPH_PADDING, cursorY + GLYPH_PADDING + ascent);
    ctx.fillText(char, cursorX + GLYPH_PADDING, cursorY + GLYPH_PADDING + ascent);

    metrics.set(char, {
      u: cursorX / ATLAS_WIDTH,
      v: cursorY / ATLAS_HEIGHT,
      w: charWidth / ATLAS_WIDTH,
      h: charHeight / ATLAS_HEIGHT,
      emW: charWidth / fontSize,
      emH: charHeight / fontSize,
      advance: measured.width / fontSize,
      // The quad includes the padding; the text box does not.
      xOffset: -GLYPH_PADDING / fontSize,
      yOffset: GLYPH_PADDING / fontSize,
    });

    cursorX += charWidth;
  }

  const texture = new THREE.CanvasTexture(canvas);
  texture.flipY = false;  // UVs are computed in canvas-space (y-down); don't invert
  texture.minFilter = THREE.LinearFilter;
  texture.magFilter = THREE.LinearFilter;
  texture.generateMipmaps = false;
  texture.needsUpdate = true;

  _cached = { texture, metrics, lineHeight: ASCENT + DESCENT };
  return _cached;
}
