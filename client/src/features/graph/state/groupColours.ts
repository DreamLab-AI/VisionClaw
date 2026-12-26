/**
 * The one colour rule for groups of nodes (communities, clusters).
 *
 * The largest groups take a colour of `GROUP_PALETTE` each; every other group is
 * `GROUP_OTHER`, a neutral grey. Nodes, hulls, names and the legend all ask
 * `communityColours` / `clusterColours`, so a swatch cannot disagree with the
 * scene. A dozen is as many hues as stay apart for a colour-blind reader; the
 * old per-id hue gave neighbouring ids colours nobody could tell apart.
 *
 * Communities are keyed on the server's `stableId` (ADR-2206), which survives a
 * new detection run; until labels arrive the wire id stands in, and a group
 * keeps its colour when the key changes over. A group holds its colour for as
 * long as it stays among the largest, so a small change of size repaints nothing.
 */
import * as THREE from 'three';

/**
 * Checked in `__tests__/groupColours.test.ts`: every pair, and every colour
 * against the grey, differs by a CIEDE2000 of at least 12 in normal,
 * protanopic and deuteranopic vision; contrast on the #000033 backdrop is at
 * least 3:1.
 */
export const GROUP_PALETTE: readonly string[] = Object.freeze([
  '#3dbeff', '#f7b797', '#75eb00', '#ff3d7e', '#5d3dff', '#81e4e4',
  '#c24100', '#98aa41', '#c200a2', '#358d7e', '#6680ff', '#aa4152',
]);
/** Groups past the palette: the legend's "Other" row. */
export const GROUP_OTHER = '#9aa3b2';
/** Nodes in no group, once some nodes are in one: the legend's "Unassigned" row. */
export const GROUP_NONE = '#5c6575';

const PALETTE_RGB = GROUP_PALETTE.map((c) => new THREE.Color(c));
const OTHER_RGB = new THREE.Color(GROUP_OTHER);
const NONE_RGB = new THREE.Color(GROUP_NONE);
const WHITE = new THREE.Color('#ffffff');
const _name = new THREE.Color();
/** Relative luminance a name has at least: 9.5:1 on the backdrop. On its own nodes the black outline sets it apart. */
const NAME_LUMINANCE = 0.45;

/**
 * Palette slot per group id for the `GROUP_PALETTE.length` largest groups.
 * `held` maps a group's key to the slot it already has.
 */
export function assignSlots(
  counts: ReadonlyMap<number, number>,
  keyOf: (id: number) => string,
  held: ReadonlyMap<string, number> = new Map(),
): Map<number, number> {
  const top = [...counts].filter(([id, n]) => id > 0 && n > 0)
    .sort((a, b) => b[1] - a[1] || a[0] - b[0])
    .slice(0, GROUP_PALETTE.length).map(([id]) => id);
  const slots = new Map<number, number>();
  const used = new Set<number>();
  for (const id of top) {
    const s = held.get(keyOf(id));
    if (s !== undefined && !used.has(s)) { slots.set(id, s); used.add(s); }
  }
  let free = 0;
  for (const id of top) {
    if (slots.has(id)) continue;
    while (used.has(free)) free++;
    slots.set(id, free);
    used.add(free);
  }
  return slots;
}

export class GroupColours {
  private counts: ReadonlyMap<number, number> = new Map();
  private stable: ReadonlyMap<number, number> = new Map();
  private slots = new Map<number, number>();
  /**
   * Last slot of every group that has had one. Kept when a group drops out:
   * after a new run the member counts arrive before the names, and for that
   * moment the ids are matched to the wrong groups.
   */
  private readonly held = new Map<string, number>();
  private _version = 0;
  private readonly listeners = new Set<() => void>();

  /** Bumps when some group's colour changes. */
  get version(): number { return this._version; }
  /** True once any node belongs to a group; until then callers keep their own colours. */
  get active(): boolean { return this.slots.size > 0; }

  readonly subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  };

  /** Members per group id over the nodes the client holds. */
  setCounts(counts: ReadonlyMap<number, number>): void {
    this.counts = counts;
    this.assign();
  }

  /** Stable id per wire id, from the community labels. */
  setStableIds(stable: ReadonlyMap<number, number>): void {
    // A group first seen without its stable id carries its colour to the stable key.
    for (const [id, s] of stable) {
      const slot = this.held.get(`wire:${id}`);
      const key = `stable:${s}`;
      if (slot !== undefined && s > 0 && !this.stable.has(id) && !this.held.has(key)) this.held.set(key, slot);
    }
    this.stable = stable;
    this.assign();
  }

  private readonly keyOf = (id: number): string => {
    const s = this.stable.get(id);
    return s !== undefined && s > 0 ? `stable:${s}` : `wire:${id}`;
  };

  private assign(): void {
    const next = assignSlots(this.counts, this.keyOf, this.held);
    for (const [id, slot] of next) this.held.set(this.keyOf(id), slot);
    const same = next.size === this.slots.size && [...next].every(([id, slot]) => this.slots.get(id) === slot);
    this.slots = next;
    if (same) return;
    this._version++;
    for (const l of this.listeners) l();
  }

  /** True when the group has a colour of its own rather than the shared grey. */
  isNamed(id: number): boolean { return this.slots.has(id); }

  /** CSS colour of a group; `id` ≤ 0 is "in no group". */
  css(id: number): string {
    if (!(id > 0)) return GROUP_NONE;
    const s = this.slots.get(id);
    return s === undefined ? GROUP_OTHER : GROUP_PALETTE[s];
  }

  /**
   * The group's colour for text, lightened no further than reading needs. A fixed share of
   * white made every name nearly white, and no name could be told from a page's title.
   */
  nameCss(id: number): string {
    this.paint(id, _name);
    const y = 0.2126 * _name.r + 0.7152 * _name.g + 0.0722 * _name.b;
    if (y < NAME_LUMINANCE) _name.lerp(WHITE, (NAME_LUMINANCE - y) / (1 - y));
    return `#${_name.getHexString()}`;
  }

  /** The same colour, linear RGB, into `out`. */
  paint(id: number, out: THREE.Color): THREE.Color {
    if (!(id > 0)) return out.copy(NONE_RGB);
    const s = this.slots.get(id);
    return out.copy(s === undefined ? OTHER_RGB : PALETTE_RGB[s]);
  }

  clear(): void {
    this.held.clear();
    this.counts = new Map();
    this.stable = new Map();
    this.assign();
  }
}

/** Louvain/Leiden communities (wire offset 44). */
export const communityColours = new GroupColours();
/** DBSCAN / k-means clusters (wire offset 36). */
export const clusterColours = new GroupColours();

/** Members per positive group id in one column of a strided analytics buffer. */
export function countGroups(buffer: Float32Array | null, stride: number, offset: number): Map<number, number> {
  const counts = new Map<number, number>();
  if (!buffer) return counts;
  for (let i = offset; i < buffer.length; i += stride) {
    const id = buffer[i];
    if (id > 0) counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  return counts;
}
