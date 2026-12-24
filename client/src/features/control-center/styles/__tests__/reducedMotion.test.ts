import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const css = readFileSync(resolve(__dirname, '../control-center.css'), 'utf8');

describe('control centre under prefers-reduced-motion', () => {
  // `transform: none` here took away what centres the dock: its left half began in the
  // middle of the window and the last buttons were off the screen.
  it('stops movement without undoing the transforms that place the dock and the panels', () => {
    const start = css.indexOf('@media (prefers-reduced-motion: reduce)');
    const block = css.slice(start, css.indexOf('\n}', start));
    expect(block).toContain('.cc-dock-transition');
    expect(block).toMatch(/transition: opacity/);
    expect(block).not.toMatch(/transform:/);
    expect(css).toMatch(/\.cc-dock-frame \{[^}]*transform: translateX\(-50%\)/);
  });
});

describe('the right-hand chips', () => {
  // row-reverse made Tab run from right to left across them.
  it('are not reordered against the document by the stylesheet', () => {
    const rule = css.slice(css.indexOf('.cc-corner--right {'));
    expect(rule.slice(0, rule.indexOf('}'))).not.toMatch(/reverse/);
  });
});
