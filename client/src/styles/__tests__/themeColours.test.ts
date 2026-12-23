import { readFileSync } from 'node:fs';
import path from 'node:path';
import postcss from 'postcss';
import tailwind from '@tailwindcss/postcss';
import { expect, it } from 'vitest';

const entry = path.resolve(__dirname, '../index.css');

it('compiles the theme colour classes the components use', async () => {
  const { css } = await postcss([tailwind()]).process(readFileSync(entry, 'utf8'), { from: entry });
  const compiled = css.replace(/\\/g, '');
  for (const name of [
    'data-[state=checked]:bg-primary', // a switch that is on
    'data-[state=unchecked]:bg-input', // a switch that is off
    'text-muted-foreground',
    'border-border',
  ]) {
    expect(compiled, name).toContain(`.${name}`);
  }
  expect(compiled).toContain('hsl(var(--primary))');
}, 60_000);

it('names the config after every import, so the build keeps the colour values', () => {
  // The production build drops an @import that follows another rule. With @config above them,
  // base.css went missing and the panels turned black, while the classes above still compiled.
  const source = readFileSync(entry, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  expect(source.indexOf('@config')).toBeGreaterThan(source.lastIndexOf('@import'));
});

it('tells the browser the page is dark, so scrollbars and form controls are not drawn light', async () => {
  const { css } = await postcss([tailwind()]).process(readFileSync(entry, 'utf8'), { from: entry });
  expect(css).toMatch(/:root\s*\{[^}]*color-scheme:\s*dark/);
}, 60_000);
