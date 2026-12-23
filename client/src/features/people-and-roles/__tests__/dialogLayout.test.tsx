// jsdom lays nothing out, so this holds the two halves of the rule that keeps the table from being
// squashed in a short window: the scrolling dialog carries the class, and the stylesheet the class
// compiles to stops its children shrinking.

import { readFileSync } from 'node:fs';
import path from 'node:path';
import React from 'react';
import postcss from 'postcss';
import tailwind from '@tailwindcss/postcss';
import { render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { PeopleAndRolesDialog } from '../PeopleAndRolesDialog';

vi.mock('../rolesApi', () => ({ fetchPairedHeadsets: async () => [] }));

it('scrolls the whole dialog, and never shrinks the table inside it', async () => {
  const admin = {
    rows: [], outOfDate: false, loading: false, busy: false, failure: null, notice: '',
    read: async () => {}, send: async () => true, dismiss: () => {},
  };
  render(<PeopleAndRolesDialog open onOpenChange={() => {}} me={{ pubkey: '11'.repeat(32), role: 'owner' }} admin={admin} />);
  const classes = (await screen.findByRole('dialog')).className.split(/\s+/);
  expect(classes).toEqual(expect.arrayContaining(['flex', 'flex-col', 'overflow-y-auto', '[&>*]:shrink-0']));
  expect(classes.some((c) => c.startsWith('max-h-'))).toBe(true);

  const entry = path.resolve(__dirname, '../../../styles/index.css');
  const { root } = await postcss([tailwind()]).process(readFileSync(entry, 'utf8'), { from: entry });
  let shrink: string | undefined;
  root.walkRules((rule) => {
    if (rule.selector.replace(/\\/g, '').startsWith('.[&>*]:shrink-0')) rule.walkDecls('flex-shrink', (d) => void (shrink = d.value));
  });
  expect(shrink).toBe('0');
}, 60_000);
