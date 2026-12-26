import React from 'react';
import { act, render, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { NodeDetailPanel } from '../NodeDetailPanel';

const link = (id: string, label: string) => ({ id, label, relation: null, direction: 'outgoing', provenance: null });
const select = (nodeId: string, label: string, connections: unknown[]) => act(() => {
  window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId, label, connectionCount: connections.length, connections } }));
});

it('following a link puts focus on the name of the node it led to, at the top', () => {
  render(<NodeDetailPanel embedded />);
  select('1', 'Loom', [link('2', 'Model')]);
  const page = screen.getByRole('heading', { name: 'About this node' }).closest<HTMLElement>('[data-testid="node-detail-panel"] > div')!;
  page.scrollTop = 80;
  screen.getByRole('button', { name: /Model/ }).focus();
  select('2', 'Model', [link('3', 'Thread')]);
  expect(screen.getByRole('heading', { name: 'Model' })).toHaveFocus();
  expect(page.scrollTop).toBe(0);
});

it('takes focus from nobody', () => {
  render(<><input aria-label="search" /><NodeDetailPanel embedded /></>);
  screen.getByLabelText('search').focus();
  select('1', 'Loom', [link('2', 'Model')]);
  expect(screen.getByLabelText('search')).toHaveFocus();
  act(() => (document.activeElement as HTMLElement).blur());
  select('2', 'Model', [link('1', 'Loom')]);
  expect(document.body).toHaveFocus();
  // What is still there after the change keeps it.
  screen.getByRole('button', { name: 'Open full page' }).focus();
  select('1', 'Loom', []);
  expect(screen.getByRole('button', { name: 'Open full page' })).toHaveFocus();
});
