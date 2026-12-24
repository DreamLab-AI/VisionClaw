/** The node panel answers what a node is, why it is here, and how it is connected (inspect-1, inspect-3). */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, act, cleanup, fireEvent, within } from '@testing-library/react';
import { NodeDetailPanel } from '../NodeDetailPanel';
import type { NodeConnection } from '../../utils/graphIndex';

const link = (id: number, relation: string | null, direction: NodeConnection['direction'], provenance: NodeConnection['provenance']): NodeConnection =>
  ({ id: String(id), label: `Node ${id}`, relation, direction, provenance });

const fetchSpy = vi.fn();
const openSpy = vi.fn();
beforeEach(() => {
  fetchSpy.mockReset().mockImplementation(async () => ({ ok: false, status: 404, json: async () => ({}) }));
  openSpy.mockReset();
  vi.stubGlobal('fetch', fetchSpy);
  vi.stubGlobal('open', openSpy);
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

function show(detail: object) {
  render(<NodeDetailPanel embedded />);
  act(() => {
    window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
      detail: { nodeId: '1', label: 'Private plan', connectionCount: 0, connections: [], ...detail },
    }));
  });
}
const rowsOf = (section: string) => {
  const el = within(screen.getByRole('region', { name: section }));
  const values = el.getAllByRole('definition').map((d) => d.textContent);
  return Object.fromEntries(el.getAllByRole('term').map((t, i) => [t.textContent, values[i]]));
};

describe('NodeDetailPanel facts', () => {
  it('shows the definition, the source and the page quality', () => {
    show({ metadata: {
      definition: 'A plan nobody outside may see.', content: 'body text', type: 'owl_class', source_file: 'plan.md',
      last_commit: '2026-10-02T08:30:00Z', change_count: '7', maturity: 'growing', quality_score: '0.918',
    } });
    expect(screen.getByText('A plan nobody outside may see.')).toBeInTheDocument();
    expect(screen.queryByText('body text')).toBeNull();
    expect(rowsOf('About this node')).toEqual({
      Type: 'owl class', 'Source file': 'plan.md', 'Last change': '2 Oct 2026 (7 changes)',
    });
    expect(rowsOf('Page quality')).toEqual({ Maturity: 'growing', Quality: '0.92' });
  });

  it('says "not recorded" for what is missing, falls back to the slug, and shows authority only when present', () => {
    show({ metadataId: 'private-plan', metadata: {} });
    expect(rowsOf('About this node')).toEqual({ Type: 'not recorded', Page: 'private-plan', 'Last change': 'not recorded' });
    expect(rowsOf('Page quality')).toEqual({ Maturity: 'not recorded', Quality: 'not recorded' });
    cleanup();
    show({ metadata: { authority_score: 0.4 } });
    expect(rowsOf('Page quality')).toMatchObject({ Authority: '0.40' });
  });

  it.each([
    ['approval_claimed', 'approval claimed, not verified'],
    ['approval_mismatch', 'does not match its approval stamp'],
    ['never_approved', 'never approved'],
    ['unconfirmed', 'stamp cannot be confirmed'],
  ])('says what the last sync read from the approval stamp: %s', (state, words) => {
    show({ metadata: { approval_state: state } });
    expect(rowsOf('Page quality')).toMatchObject({ Approval: words });
  });

  it('has no approval row for a page no sync has checked, or a state it does not know', () => {
    show({ metadata: { approval_state: 'something_else' } });
    expect(rowsOf('Page quality')).not.toHaveProperty('Approval');
  });

  it('groups connections by relation and direction and marks where each came from', () => {
    show({ connections: [
      link(2, 'subClassOf', 'outgoing', 'asserted'), link(3, 'subClassOf', 'outgoing', 'inferred'),
      link(4, 'subClassOf', 'incoming', 'derived'), link(5, null, 'incoming', null),
    ] });
    const groups = screen.getAllByTestId('connection-group').map((g) => [
      g.getAttribute('aria-label'), within(g).getAllByRole('listitem').map((l) => l.textContent),
    ]);
    expect(groups).toEqual([
      ['sub class of, outgoing', ['Node 2asserted', 'Node 3inferred']],
      ['linked, no relation given, incoming', ['Node 5not recorded']],
      ['sub class of, incoming', ['Node 4derived']],
    ]);
  });

  it('expands a group past 30 and collapses it again', () => {
    show({ connections: Array.from({ length: 45 }, (_, i) => link(i + 2, 'relatedTo', 'outgoing', 'asserted')) });
    expect(screen.getAllByRole('listitem')).toHaveLength(30);
    fireEvent.click(screen.getByRole('button', { name: 'Show 15 more' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(45);
    fireEvent.click(screen.getByRole('button', { name: 'Show the first 30' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(30);
  });

  it('sends nothing anywhere on selection; the page opens only on a click', () => {
    show({ metadata: { definition: 'x' } });
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(openSpy).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Open full page' }));
    expect(openSpy).toHaveBeenCalledWith('https://narrativegoldmine.com/page/private-plan', '_blank', 'noopener,noreferrer');
  });

  it('says once that no link has an origin, instead of on every row', () => {
    show({ connections: [link(2, 'relatedTo', 'outgoing', null), link(3, 'relatedTo', 'outgoing', null)] });
    expect(screen.getAllByRole('listitem').map((l) => l.textContent)).toEqual(['Node 2', 'Node 3']);
    expect(screen.getByText('The server did not say where these links came from.')).toBeInTheDocument();
  });

  it('names the domain in words, and folds the tools so that the neighbours come first', () => {
    show({ metadata: { domain: 'earth-observation' }, connections: [link(2, 'relatedTo', 'outgoing', null)] });
    expect(rowsOf('About this node')).toMatchObject({ Domain: 'earth observation' });
    const tools = screen.getByRole('button', { name: /Distance, paths and pins/ });
    expect(tools).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('button', { name: 'Find a path from here' })).toBeNull();
    fireEvent.click(tools);
    expect(screen.getByRole('button', { name: 'Find a path from here' })).toBeInTheDocument();
    fireEvent.click(tools);
  });
});
