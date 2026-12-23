/**
 * The last streamed position of each node the worker does not know yet.
 *
 * The server sends a node again only when it moves (ADR-2141), and the chunk is acknowledged
 * either way, so a position that arrives before its node would otherwise be lost for good.
 */

/** Above any graph the client draws; ids that never become known must not grow this for ever. */
const MAX_HELD = 65_536;

export class HeldPositions {
  private readonly byId = new Map<number, [number, number, number]>();

  constructor(private readonly limit = MAX_HELD) {}

  hold(nodeId: number, x: number, y: number, z: number): void {
    // Re-inserted, so the oldest entry is always first.
    this.byId.delete(nodeId);
    this.byId.set(nodeId, [x, y, z]);
    if (this.byId.size > this.limit) this.byId.delete(this.byId.keys().next().value!);
  }

  /** Return and forget the position held for a node. */
  take(nodeId: number): [number, number, number] | undefined {
    const position = this.byId.get(nodeId);
    if (position) this.byId.delete(nodeId);
    return position;
  }

  get size(): number {
    return this.byId.size;
  }
}
