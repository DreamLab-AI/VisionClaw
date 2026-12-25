/**
 * Visual settings whose unit changed (ADR-2272), read from the server's own table
 * (`visual_conversions.rs` emits `visualConversions.json`).
 *
 * The server fills the new keys of the document it stores. The browser needs the same for the
 * copy it keeps itself and for a settings export from before the change: a new key that is
 * missing is filled from the old one, and the old one is dropped.
 */
import table from './visualConversions.json';

interface Source { key: string; was: number; range: number[]; kept: boolean }
interface Curve { times?: number; fullAt?: number; points?: number[][] }
export interface VisualConversion { to: string; from: Source[]; curve: Curve; examples: unknown[] }

export const VISUAL_CONVERSIONS = table.conversions as VisualConversion[];

function along(points: number[][], v: number): number {
  if (v <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    const [x0, y0] = points[i - 1];
    const [x1, y1] = points[i];
    if (v <= x1) return y0 + ((v - x0) / (x1 - x0)) * (y1 - y0);
  }
  return points[points.length - 1][1];
}

const isNumber = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

/** The new number for the old ones, or undefined when none of them is stored. */
export function convertedValue(c: VisualConversion, stored: readonly unknown[]): number | undefined {
  if (!stored.some(isNumber)) return undefined;
  const v = c.from.reduce((product, s, i) => product * (isNumber(stored[i]) ? (stored[i] as number) : s.was), 1);
  const { points, fullAt, times = 1 } = c.curve;
  const out = points ? along(points, v) : v * (fullAt ? Math.min(v / fullAt, 1) : 1) * times;
  return Math.round(out * 1e9) / 1e9;
}

/** A visual-document key as the path the settings store uses. */
export function storePath(key: string): string {
  return /^(nodes|edges|labels)\./.test(key) ? `visualisation.graphs.knowledge.${key}` : `visualisation.${key}`;
}

/** Store paths that no longer count. */
export const RETIRED_UNIT_PATHS: readonly string[] =
  [...new Set(VISUAL_CONVERSIONS.flatMap((c) => c.from.filter((s) => !s.kept).map((s) => storePath(s.key))))];

type Doc = Record<string, unknown>;
const isDoc = (v: unknown): v is Doc => v !== null && typeof v === 'object' && !Array.isArray(v);

function read(doc: Doc, path: string): unknown {
  let at: unknown = doc;
  for (const part of path.split('.')) at = isDoc(at) ? at[part] : undefined;
  return at;
}

function write(doc: Doc, path: string, value: unknown): void {
  const parts = path.split('.');
  const leaf = parts.pop()!;
  let at = doc;
  for (const part of parts) {
    if (!isDoc(at[part])) at[part] = {};
    at = at[part] as Doc;
  }
  at[leaf] = value;
}

/**
 * Fill the missing new keys of `doc` in place, before anything puts defaults under it.
 * `pathOf` says where a key of the table is in this document.
 */
export function fillNewKeys(doc: Doc, pathOf: (key: string) => string = (key) => key): void {
  for (const c of VISUAL_CONVERSIONS) {
    if (read(doc, pathOf(c.to)) != null) continue;
    const value = convertedValue(c, c.from.map((s) => read(doc, pathOf(s.key))));
    if (value !== undefined) write(doc, pathOf(c.to), value);
  }
}
