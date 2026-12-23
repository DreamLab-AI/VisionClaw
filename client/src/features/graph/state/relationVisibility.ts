/**
 * Which relation (edge) types are dimmed, and which are present.
 *
 * The edge plan publishes the types on the graph with their counts; the legend
 * lists them and toggles them; the overview lines and the glass tubes read the
 * result. A dimmed type fades to the grey-out opacity: layout, node filters and
 * the edge set itself are untouched. Session state, not a stored setting.
 */
export interface RelationCount { type: string; count: number }

/** Plan key of an edge with no type on the wire. */
export const UNTYPED = 'untyped';
export const relationKey = (edgeType: string | null | undefined): string => (edgeType ? edgeType.toLowerCase() : UNTYPED);

class RelationVisibility {
  private readonly dimmed = new Set<string>();
  private _present: readonly RelationCount[] = [];
  private _version = 0;
  private readonly listeners = new Set<() => void>();

  /** Bumps when a type is dimmed or restored. */
  get version(): number { return this._version; }
  /** Types on the graph, most edges first. */
  get present(): readonly RelationCount[] { return this._present; }

  readonly subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  };

  isDimmed(type: string): boolean { return this.dimmed.has(type); }

  toggle(type: string): void {
    if (!this.dimmed.delete(type)) this.dimmed.add(type);
    this._version++;
    this.notify();
  }

  restoreAll(): void {
    if (this.dimmed.size === 0) return;
    this.dimmed.clear();
    this._version++;
    this.notify();
  }

  /** Per entry of `types`: 1 = dimmed. */
  mask(types: readonly string[]): Uint8Array {
    return Uint8Array.from(types, (t) => (this.dimmed.has(t) ? 1 : 0));
  }

  publish(present: readonly RelationCount[]): void {
    this._present = present;
    this.notify();
  }

  private notify(): void { for (const l of this.listeners) l(); }
}

export const relationVisibility = new RelationVisibility();
