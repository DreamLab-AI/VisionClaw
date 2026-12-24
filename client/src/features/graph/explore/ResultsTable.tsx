/**
 * The Explore results: every node that passes the filters, or the whole table
 * when there is none (inspect-2).
 *
 * Arrow keys, Page Up/Down, Home and End move the highlighted row; Enter or a
 * click opens the node through the existing `visionclaw:search` event. Only the
 * rows in view are in the DOM. Rows have a fixed height, so the window is plain
 * arithmetic and needs no library.
 *
 * It is a grid and not a listbox on purpose: the drawer and the hotkeys leave Esc
 * to any open listbox, so a permanent one would stop Esc closing the drawer.
 */
import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import type { ExploreStore } from './exploreStore';
import type { NodeColumns } from './tableSchema';
import { domainWords } from '../utils/domainColors';
import { downloadCsv, rowsToCsv } from './exportCsv';
import { cellText, defaultDirection, sortRows, type Sort, type SortKey } from './resultRows';

export const ROW_HEIGHT = 38;
export const VIEW_ROWS = 7;
const OVERSCAN = 4;
const VIEW_HEIGHT = ROW_HEIGHT * VIEW_ROWS;
const HEAD_HEIGHT = 24;

const nf = new Intl.NumberFormat('en-GB');

const COLUMNS: ReadonlyArray<{ key: SortKey; label: string }> = [
  { key: 'label', label: 'Name' },
  { key: 'type', label: 'Type' },
  { key: 'domain', label: 'Domain' },
  { key: 'maturity', label: 'Maturity' },
  { key: 'links', label: 'Links' },
];

const ellipsis: React.CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };
const css = {
  head: { display: 'flex', gap: 10, height: HEAD_HEIGHT, boxSizing: 'border-box', padding: '0 6px', borderBottom: '1px solid rgba(255,255,255,0.14)' } as React.CSSProperties,
  sort: (on: boolean): React.CSSProperties => ({
    background: 'transparent', border: 0, padding: '2px 0', color: 'inherit', font: 'inherit', fontSize: 11,
    cursor: 'pointer', opacity: on ? 1 : 0.7, fontWeight: on ? 600 : 400,
  }),
  export: {
    background: 'rgba(255,255,255,0.08)', color: 'inherit', border: '1px solid rgba(255,255,255,0.18)', borderRadius: 4,
    padding: '2px 8px', cursor: 'pointer', fontSize: 11,
  } as React.CSSProperties,
  scroller: { overflowY: 'auto', position: 'relative' } as React.CSSProperties,
  row: (at: number, active: boolean): React.CSSProperties => ({
    position: 'absolute', top: at * ROW_HEIGHT, left: 0, right: 0, height: ROW_HEIGHT, boxSizing: 'border-box',
    display: 'grid', gridTemplateColumns: 'minmax(0,auto) minmax(0,auto) minmax(0,auto) 1fr 44px', columnGap: 8,
    alignContent: 'center', padding: '0 6px', cursor: 'pointer', borderRadius: 3,
    background: active ? 'rgba(79,195,247,0.18)' : 'transparent',
    boxShadow: active ? 'inset 2px 0 0 #4FC3F7' : undefined,
  }),
  name: { ...ellipsis, gridColumn: '1 / 5', gridRow: 1 } as React.CSSProperties,
  meta: { ...ellipsis, gridRow: 2, fontSize: 11, opacity: 0.7 } as React.CSSProperties,
  links: { gridColumn: 5, gridRow: '1 / 3', alignSelf: 'center', textAlign: 'right', fontVariantNumeric: 'tabular-nums' } as React.CSSProperties,
};

/** `linked_page` → "linked page". */
const plain = (v: string) => v.replace(/_/g, ' ');

export interface ResultsTableProps {
  store: ExploreStore;
  table: NodeColumns;
  /** The grid element, so the search box can move focus into the results. */
  gridRef?: React.RefObject<HTMLDivElement | null>;
}

export const ResultsTable: React.FC<ResultsTableProps> = ({ store, table, gridRef }) => {
  const [sort, setSort] = useState<Sort>(defaultDirection('links'));
  // The highlight follows the node, not the position, so a re-sort or a new graph
  // load keeps it on the same row of data.
  const [activeId, setActiveId] = useState<string | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const ownRef = useRef<HTMLDivElement>(null);
  const ref = gridRef ?? ownRef;
  const baseId = useId();

  // litVersion, not version: sorting 10,000 rows again on every selection is wasted work.
  const rows = useMemo(() => sortRows(table, store.litRows(), sort),
    [table, store, store.litVersion, sort]);
  const idOf = (row: number) => cellText(table, 'id', row);
  // A shorter list can leave the old offset past its end.
  const maxTop = Math.max(0, rows.length * ROW_HEIGHT - VIEW_HEIGHT);
  const top = Math.min(scrollTop, maxTop);
  useEffect(() => {
    if (scrollTop > maxTop) setScrollTop(maxTop);
  }, [scrollTop, maxTop]);

  // The first row wholly in view stands in for a highlighted node the filters have dropped.
  const firstInView = Math.min(rows.length - 1, Math.ceil(top / ROW_HEIGHT));
  const found = useMemo(() => (activeId === null ? -1 : rows.findIndex((r) => cellText(table, 'id', r) === activeId)),
    [rows, table, activeId]);
  const active = activeId !== null && found < 0 ? firstInView : found;

  // A new query or order starts from the top; a graph refresh keeps the place.
  const search = store.getClause('search');
  const query = search?.kind === 'search' ? search.query : '';
  const listKey = `${query}\n${sort.key}\n${sort.descending}`;
  const shownKey = useRef(listKey);
  useEffect(() => {
    if (shownKey.current === listKey) return;
    shownKey.current = listKey;
    if (ref.current) ref.current.scrollTop = 0;
    setScrollTop(0);
  }, [listKey, ref]);

  const first = Math.max(0, Math.floor(top / ROW_HEIGHT) - OVERSCAN);
  const last = Math.min(rows.length, Math.ceil((top + VIEW_HEIGHT) / ROW_HEIGHT) + OVERSCAN);

  const highlight = (at: number) => {
    if (rows.length === 0) return;
    const i = Math.min(rows.length - 1, Math.max(0, at));
    setActiveId(idOf(rows[i]));
    const y = i * ROW_HEIGHT;
    const next = y < top ? y : y + ROW_HEIGHT > top + VIEW_HEIGHT ? y + ROW_HEIGHT - VIEW_HEIGHT : top;
    if (next === top) return;
    if (ref.current) ref.current.scrollTop = next;
    setScrollTop(next);
  };

  const open = (row: number) => {
    setActiveId(idOf(row));
    window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { nodeId: idOf(row) } }));
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    const to: Record<string, number> = {
      ArrowDown: active + 1,
      ArrowUp: active < 0 ? 0 : active - 1,
      PageDown: active + VIEW_ROWS,
      PageUp: active - VIEW_ROWS,
      Home: 0,
      End: rows.length - 1,
    };
    if (e.key in to) {
      e.preventDefault();
      highlight(to[e.key]);
    } else if (e.key === 'Enter' && active >= 0) {
      e.preventDefault();
      open(rows[active]);
    }
  };

  const rowId = (row: number) => `${baseId}-row-${row}`;
  const activeInDom = active >= first && active < last;

  return (
    <section aria-label="Results" data-testid="explore-results">
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 2 }}>
        <strong>Results</strong>
        <span style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <span style={{ opacity: 0.7 }}>{nf.format(rows.length)}</span>
          <button type="button" style={css.export} disabled={rows.length === 0} title="Save these rows, in this order"
            onClick={() => downloadCsv(rowsToCsv(table, rows), `visionclaw-nodes-${new Date().toISOString().slice(0, 10)}.csv`)}>
            Export CSV
          </button>
        </span>
      </div>
      <div
        ref={ref}
        role="grid"
        aria-label="Nodes that pass the filters"
        aria-rowcount={rows.length + 1}
        aria-colcount={COLUMNS.length}
        aria-activedescendant={activeInDom ? rowId(rows[active]) : undefined}
        tabIndex={0}
        data-explore-results=""
        onKeyDown={onKeyDown}
        // Rows are not focusable, so arriving by Tab needs a row to act on. The first one
        // in view: a click focuses the grid too, and scrolling then would move its target.
        onFocus={(e) => { if (e.target === e.currentTarget && active < 0) highlight(firstInView); }}
        // Hiding the tab zeroes the offset, and Chromium reports that as a scroll. The
        // drawer puts the offset back, so the window must not follow it to the top.
        onScroll={(e) => { if (!e.currentTarget.closest('[hidden]')) setScrollTop(e.currentTarget.scrollTop); }}
        style={{ ...css.scroller, maxHeight: VIEW_HEIGHT + HEAD_HEIGHT }}
      >
        <div role="row" aria-rowindex={1}
          style={{ ...css.head, position: 'sticky', top: 0, zIndex: 1, background: 'rgb(22,26,40)' }}>
          {COLUMNS.map((c) => {
            const on = sort.key === c.key;
            return (
              <span key={c.key} role="columnheader" aria-sort={on ? (sort.descending ? 'descending' : 'ascending') : 'none'}
                style={c.key === 'links' ? { marginLeft: 'auto' } : undefined}>
                <button type="button" style={css.sort(on)}
                  onKeyDown={(e) => { if (e.key === 'Enter') e.stopPropagation(); }}
                  onClick={() => setSort((s) => (s.key === c.key ? { ...s, descending: !s.descending } : defaultDirection(c.key)))}>
                  {c.label}{on && <span aria-hidden="true">{sort.descending ? ' ▾' : ' ▴'}</span>}
                </button>
              </span>
            );
          })}
        </div>
        <div role="rowgroup" style={{ position: 'relative', height: rows.length * ROW_HEIGHT }}>
          {rows.slice(first, last).map((row, k) => {
            const at = first + k;
            const label = cellText(table, 'label', row);
            return (
              <div key={row} id={rowId(row)} role="row" aria-rowindex={at + 2} aria-selected={at === active}
                title={label} style={css.row(at, at === active)} onClick={() => open(row)}>
                <span role="gridcell" style={css.name}>{label}</span>
                {(['type', 'domain', 'maturity'] as const).map((key, j) => (
                  <span key={key} role="gridcell" style={{ ...css.meta, gridColumn: j + 1 }}>{key === 'domain' ? domainWords(cellText(table, key, row)) : plain(cellText(table, key, row))}</span>
                ))}
                <span role="gridcell" aria-label={`${table.degree?.[row] ?? 0} links`} style={css.links}>
                  {nf.format(table.degree?.[row] ?? 0)}
                </span>
              </div>
            );
          })}
        </div>
      </div>
      {rows.length === 0 && <div role="status" style={{ opacity: 0.7, padding: '6px' }}>No node passes the filters.</div>}
    </section>
  );
};
