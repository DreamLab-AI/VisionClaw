/**
 * The server's name for the graph this client holds (docs/PROTOCOL-registry.md, `topologyRevision`).
 *
 * Sent with a filter_update, it lets the server answer with counts alone when the graph has not
 * changed, in place of the whole graph again on every reconnect. A wrong claim would keep an old
 * graph on screen, so a revision is claimed only while the manager holds the very graph it was
 * received for: every replacement or edit of the graph changes the manager's version.
 */
import { graphDataManager } from '../../features/graph/managers/graphDataManager';

let held: { revision: string; graphVersion: number } | null = null;
/** Graph version left by the last initialGraphLoad, or null if there was none or it was not applied. */
let loadedVersion: number | null = null;

const isCurrent = (version: number) => version === graphDataManager.getGraphVersion();

/** The revision to send, if the graph it names is still the one held. */
export function heldTopologyRevision(): string | undefined {
  return held && isCurrent(held.graphVersion) ? held.revision : undefined;
}

/** Call once an initialGraphLoad has been applied, or left out. */
export function noteServerLoad(applied: boolean): void {
  loadedVersion = applied ? graphDataManager.getGraphVersion() : null;
}

/** Take the revision from the counts that end a filter_update's answer. */
export function noteTopologyRevision(revision: unknown): void {
  // An older server, or counts nobody asked for: they name no graph.
  if (typeof revision !== 'string' || revision === '') return;
  if (heldTopologyRevision() !== revision) {
    held = loadedVersion !== null && isCurrent(loadedVersion)
      ? { revision, graphVersion: loadedVersion }
      : null;
  }
  loadedVersion = null;
}

export function resetTopologyRevision(): void {
  held = null;
  loadedVersion = null;
}
