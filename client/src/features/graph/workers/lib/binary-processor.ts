/**
 * Applies a server position frame to the graph worker's target positions.
 *
 * A frame is one chunk of the client's stream (ADR-2141). Each position in it is absolute, so it
 * replaces the target and applying it twice changes nothing.
 */
import { getActualNodeId, type PositionRecord } from '../../../../types/binaryProtocol';
import type { HeldPositions } from './held-positions';
import { workerLogger } from './logger';

export interface ProcessFrameInput {
  records: Iterable<PositionRecord>;
  /** Target positions array (mutated in place). */
  targetPositions: Float32Array;
  /** reverseNodeIdMap: numeric wire ID → string node id. */
  reverseNodeIdMap: Map<number, string>;
  /** nodeIndexMap: string node id → array index. */
  nodeIndexMap: Map<string, number>;
  /** Set of pinned node numeric IDs. */
  pinnedNodeIds: Set<number>;
  /** Where the position of a node the worker does not know yet is kept. */
  heldPositions: HeldPositions;
}

/** Returns how many records named a node the worker does not know. */
export function processFrameUpdates(input: ProcessFrameInput): number {
  const { records, targetPositions, reverseNodeIdMap, nodeIndexMap, pinnedNodeIds, heldPositions } = input;
  let unknownCount = 0;
  for (const record of records) {
    // Strip flag bits (agent/knowledge/ontology type) from wire ID
    const nodeId = getActualNodeId(record.nodeId);
    const stringNodeId = reverseNodeIdMap.get(nodeId);
    if (stringNodeId === undefined) {
      heldPositions.hold(nodeId, record.x, record.y, record.z);
      unknownCount++;
      continue;
    }
    const nodeIndex = nodeIndexMap.get(stringNodeId);
    if (nodeIndex === undefined || pinnedNodeIds.has(nodeId)) continue;
    const i3 = nodeIndex * 3;
    targetPositions[i3]     = record.x;
    targetPositions[i3 + 1] = record.y;
    targetPositions[i3 + 2] = record.z;
  }
  return unknownCount;
}

/**
 * Emit a throttled warning when the binary stream contains unknown node IDs.
 * Returns the updated lastAlertTimestamp.
 */
export function warnUnknownNodes(unknownCount: number, lastAlertMs: number): number {
  if (unknownCount === 0) return lastAlertMs;
  const now = Date.now();
  if (now - lastAlertMs > 5000) {
    workerLogger.warn(`Binary stream names ${unknownCount} nodes missing from the topology.`);
    return now;
  }
  return lastAlertMs;
}
