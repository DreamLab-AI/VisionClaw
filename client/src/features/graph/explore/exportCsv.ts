/** "Export CSV" of the Explore results (critic-3). Built in the browser from the table already in memory. */
import type { NodeColumns } from './tableSchema';
import { cellText } from './resultRows';

export const CSV_COLUMNS = ['id', 'label', 'type', 'domain', 'community', 'links', 'maturity', 'quality_score'] as const;

/**
 * One CSV cell. A spreadsheet runs a cell that begins with = + - or @ as a formula,
 * and page titles are written by many hands, so such a cell gets a leading
 * apostrophe. A leading tab or carriage return hides the same trick.
 */
export function csvCell(value: string): string {
  const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

/** RFC 4180 text: a header, then one line per row, in the order given. */
export function rowsToCsv(table: NodeColumns, rows: readonly number[]): string {
  const lines = rows.map((row) => CSV_COLUMNS
    .map((c) => csvCell(c === 'links' ? String(table.degree?.[row] ?? 0) : cellText(table, c, row))).join(','));
  return [CSV_COLUMNS.join(','), ...lines].join('\r\n') + '\r\n';
}

/** Offer `csv` as a file download. */
export function downloadCsv(csv: string, name: string): void {
  // The byte-order mark makes Excel read the file as UTF-8.
  const url = URL.createObjectURL(new Blob(['\ufeff', csv], { type: 'text/csv;charset=utf-8' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  // Safari reads the address after the click returns.
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
