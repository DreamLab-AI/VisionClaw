import React from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, screen, fireEvent, cleanup } from '@testing-library/react';
import { csvCell, rowsToCsv } from '../exportCsv';
import { ResultsTable } from '../ResultsTable';
import { ExploreStore } from '../exploreStore';
import { HighlightMask } from '../../state/highlightMask';
import { exploreNodes, node } from './fixtures';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function storeOf(nodes = exploreNodes()) {
  const indexMap = new Map(nodes.map((n, i) => [String(n.id), i]));
  const store = new ExploreStore(new HighlightMask(() => indexMap));
  store.setTable({ nodes, indexMap, nodeFilter: { includeLinkedPages: false } });
  return store;
}

describe('CSV export', () => {
  it('neutralises cells a spreadsheet would run, and quotes the rest by RFC 4180', () => {
    expect(['=1+1', '+44', '-x', '@me', '\tx'].map(csvCell)).toEqual(["'=1+1", "'+44", "'-x", "'@me", "'\tx"]);
    expect(csvCell('a = b')).toBe('a = b');
    expect(csvCell('say "hi", now')).toBe('"say ""hi"", now"');
    expect(csvCell('=HYPERLINK("x","y")')).toBe(`"'=HYPERLINK(""x"",""y"")"`);
    expect(csvCell('two\nlines')).toBe('"two\nlines"');
  });

  it('writes one line per row with the documented columns', () => {
    const store = storeOf([node(1, '=cmd', { type: 'page', domain: 'ai', maturity: 'draft', quality_score: '0.5' })]);
    expect(rowsToCsv(store.table!, [0]))
      .toBe("id,label,type,domain,community,links,maturity,quality_score\r\n1,'=cmd,page,ai,,0,draft,0.5\r\n");
  });

  it('exports exactly the rows that pass the filters, whatever node is selected', async () => {
    const store = storeOf();
    store.setClause('categories', { kind: 'values', column: 'domain', values: ['blockchain'] });
    store.setGraphSelection(['5']);
    let blob: Blob | null = null;
    let name = '';
    // jsdom has neither of these.
    const create = URL.createObjectURL;
    URL.createObjectURL = (b) => { blob = b as Blob; return 'blob:x'; };
    URL.revokeObjectURL = () => {};
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) { name = this.download; });
    render(<ResultsTable store={store} table={store.table!} />);
    fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
    URL.createObjectURL = create;
    const text = await new Promise<string>((resolve) => {
      const r = new FileReader();
      r.onload = () => resolve(String(r.result));
      r.readAsText(blob!);
    });
    const ids = text.trim().split('\r\n').slice(1).map((l) => l.split(',')[0]);
    expect(ids.sort()).toEqual(store.litRows().map((r) => String(r + 1)).sort());
    expect(ids).toEqual(['5', '6', '7']);
    expect(name).toMatch(/^visionclaw-nodes-\d{4}-\d\d-\d\d\.csv$/);
  });
});
