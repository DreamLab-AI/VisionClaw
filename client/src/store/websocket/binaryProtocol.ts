/**
 * binaryProtocol.ts — Binary message handling
 *
 * Handles: validateBinaryData, processBinaryData, position chunks and their acknowledgement,
 * agent actions, error frames.
 */

import { createLogger, createErrorMetadata } from '../../utils/loggerConfig';
import { debugState } from '../../utils/clientDebugState';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';
import {
  openPositionFrame,
  getNodeType,
  getActualNodeId,
  NodeType,
} from '../../types/binaryProtocol';
import { binaryProtocol, MessageType } from '../../services/BinaryWebSocketProtocol';
import type { WebSocketErrorFrame } from './types';
import { emit } from './connectionManager';
import { markStreamLive } from './reconnect';
import { pushTransientBeams } from '../transientBeamStore';
import { useAgentTargetStore } from '../agentTargetStore';
import { useAgentActivityStore } from '../../features/bots/agentActivityStore';
import { isAgentStateFrame } from '../../services/binaryProtocol/agentActionPayload';
import { nodeAnalyticsStore } from '../../features/analytics/store/nodeAnalyticsStore';

const logger = createLogger('WebSocketStore');

// ── Constants ──────────────────────────────────────────────────────────
// Upper bound on the node-type cache. The graph tops out near ~30k nodes;
// agent ids churn (spawn/despawn) so without a bound this Map grows for the
// life of the session. Cap well above the live node count and evict oldest
// (insertion-order) entries when exceeded.
const MAX_NODE_TYPE_ENTRIES = 65536;

// ── Encapsulated module-level state ────────────────────────────────────
let binaryMessageCount = 0;
let currentNodeTypeMap: Map<number, NodeType> = new Map();

// ── State accessors (used by index.ts for _getInternals / _reset) ──

export function resetBinaryState() {
  binaryMessageCount = 0;
  currentNodeTypeMap = new Map();
}

// ── Position ACK ───────────────────────────────────────────────────────

function sendPositionAck(
  get: () => { socket: WebSocket | null },
  sequenceId: number,
  nodesReceived: number,
) {
  const state = get();
  if (!state.socket || state.socket.readyState !== WebSocket.OPEN) {
    return;
  }

  try {
    const ackMessage = binaryProtocol.createBroadcastAck(sequenceId, nodesReceived);
    state.socket.send(ackMessage);

    if (debugState.isDataDebugEnabled() && sequenceId % 100 === 0) {
      logger.debug(`Sent BroadcastAck: seq=${sequenceId}, nodes=${nodesReceived}`);
    }
  } catch (error) {
    logger.error('Error sending position ACK:', createErrorMetadata(error));
  }
}

// ── Node type map ──────────────────────────────────────────────────────

/** Learn node types from the id flags of a frame's records; returns how many records it read. */
function updateNodeTypeMapFromParsed(
  records: Iterable<{ nodeId: number }>,
  set: (partial: { nodeTypeMap: Map<number, NodeType> }) => void,
): number {
  let count = 0;
  // Whether this chunk changed what the map SAYS (an id gained, lost or changed
  // its type). Re-ordering for eviction is not a change.
  let changed = false;
  for (const node of records) {
    count++;
    const nodeType = getNodeType(node.nodeId);
    if (nodeType !== NodeType.Unknown) {
      const actualId = getActualNodeId(node.nodeId);
      if (currentNodeTypeMap.get(actualId) !== nodeType) changed = true;
      // Re-insert to keep recently-seen ids at the tail (LRU-ish for eviction).
      if (currentNodeTypeMap.has(actualId)) {
        currentNodeTypeMap.delete(actualId);
      }
      currentNodeTypeMap.set(actualId, nodeType);
    }
  }

  // Bound the cache: evict oldest entries (Map preserves insertion order).
  while (currentNodeTypeMap.size > MAX_NODE_TYPE_ENTRIES) {
    const oldest = currentNodeTypeMap.keys().next().value;
    if (oldest === undefined) break;
    currentNodeTypeMap.delete(oldest);
    changed = true;
  }

  // Publish only a real change. The store's nodeTypeMap identity feeds the graph's
  // per-node visual-mode map and, through it, the edge plan (a pass over every edge):
  // a fresh Map on every position chunk rebuilt that plan about twice a second.
  if (changed) set({ nodeTypeMap: new Map(currentNodeTypeMap) });
  return count;
}

export function getCurrentNodeTypeMap(): Map<number, NodeType> {
  return new Map(currentNodeTypeMap);
}

// ── Validation ─────────────────────────────────────────────────────────

export function validateBinaryData(data: ArrayBuffer): boolean {
  if (!data || data.byteLength === 0) {
    return false;
  }

  if (data.byteLength > 50 * 1024 * 1024) {
    logger.warn(`Binary data too large: ${data.byteLength} bytes`);
    return false;
  }

  const firstByte = new DataView(data).getUint8(0);
  // Position frames lead with the protocol version (3/5), agent-action frames with the 0x23 tag.
  // Nothing else is sent to this client.
  if (firstByte !== 3 && firstByte !== 5 && firstByte !== MessageType.AGENT_ACTION) {
    console.warn(`[WS] Unexpected binary frame lead byte: ${firstByte}`);
    return false;
  }

  return true;
}

// ── Error frame handling ───────────────────────────────────────────────

export function handleErrorFrame(
  error: WebSocketErrorFrame,
  get: () => { forceReconnect: () => void },
  processMessageQueueFn: () => void,
) {
  logger.error('Received error frame from server:', error);

  emit('error-frame', error);

  switch (error.category) {
    case 'validation':
      if (error.affectedPaths && error.affectedPaths.length > 0) {
        emit('validation-error', {
          paths: error.affectedPaths,
          message: error.message
        });
      }
      break;

    case 'rate_limit':
      if (error.retryAfter) {
        logger.warn(`Rate limited. Retry after ${error.retryAfter}ms`);
        emit('rate-limit', {
          retryAfter: error.retryAfter,
          message: error.message
        });
      }
      break;

    case 'auth':
      emit('auth-error', {
        code: error.code,
        message: error.message
      });
      break;

    case 'server':
      if (error.retryable && error.retryAfter) {
        setTimeout(() => {
          processMessageQueueFn();
        }, error.retryAfter);
      }
      break;

    case 'protocol':
      logger.error('Protocol error - considering reconnection');
      if (error.code === 'PROTOCOL_VERSION_MISMATCH') {
        get().forceReconnect();
      }
      break;
  }
}

// ── Binary message processing handlers ─────────────────────────────────

async function handlePositionFrame(
  data: ArrayBuffer,
  get: () => { socket: WebSocket | null },
  set: (partial: { nodeTypeMap: Map<number, NodeType> }) => void,
) {
  const frame = openPositionFrame(data);
  if (!frame) return;

  // Read everything the main thread needs before the buffer goes to the worker: the transfer
  // empties it here.
  nodeAnalyticsStore.ingest(frame); // ADR-03 D7: analytics live on the main thread.
  const nodesReceived = updateNodeTypeMapFromParsed(frame, set);

  const graphType = graphDataManager.getGraphType();
  binaryMessageCount = (binaryMessageCount || 0) + 1;

  if (binaryMessageCount % 100 === 1 && debugState.isDataDebugEnabled()) {
    logger.debug('Position frame received', { graphType, dataSize: data.byteLength, msgCount: binaryMessageCount });
  }

  try {
    await graphDataManager.updateNodePositions(data);
    if (binaryMessageCount % 100 === 1 && debugState.isDataDebugEnabled()) {
      logger.debug('Node positions updated successfully', { graphType });
    }
  } catch (error) {
    // Not applied, so not acknowledged: the server rebuilds this chunk after its ack timeout.
    logger.error('Error processing position frame:', createErrorMetadata(error));
    return;
  }

  markStreamLive(get, set as Parameters<typeof markStreamLive>[1]);

  // Applied: acknowledge THIS chunk by the sequence it carried (ADR-2141). The server marks its
  // nodes as held by this client and builds the next chunk. A frame with no sequence (V3) has
  // nothing to name.
  if (frame.broadcastSequence !== undefined) {
    sendPositionAck(get, frame.broadcastSequence, nodesReceived);
  }
}

/**
 * Agent actions arrive under a bare one-byte tag:
 * `[0x23][count:u16][(len:u16)(event 15B+payload)]…` (encode_agent_actions,
 * src/utils/binary_protocol.rs).
 */
function handleAgentActionTagged(data: ArrayBuffer) {
  const actions = data.byteLength >= 18
    ? binaryProtocol.decodeAgentActions(data.slice(1))
    : [];
  dispatchAgentActions(actions);
}

function dispatchAgentActions(actions: ReturnType<typeof binaryProtocol.decodeAgentActions>) {
  if (actions.length === 0) return;
  // State frames (ADR-2142 / ADR-2135) are presence plus lifecycle only: they reach the registry and
  // nothing else, so the 5 s keep-alive adds no beam, heat, drift credit or transcript line.
  const work = actions.some(isAgentStateFrame) ? actions.filter(a => !isAgentStateFrame(a)) : actions;
  if (work.length > 0) {
    // Live transcript + attention heat consume this event.
    emit('agent-action', work);
    // Embodied transient beams (0x23 → TransientBeamsLayer). Distinct sink,
    // pushed in parallel so neither path can starve the other.
    pushTransientBeams(work);
    // The Agent Ops activity list, kept whether or not the panel is open.
    useAgentActivityStore.getState().push(work);
  }
  // The agent registry: every source id with live evidence, and its lifecycle (agentTargetStore).
  useAgentTargetStore.getState().pushActions(actions);

  if (debugState.isDataDebugEnabled()) {
    logger.debug(`Processed ${actions.length} agent action(s)`);
  }
}

// ── Main binary data processor ─────────────────────────────────────────

export async function processBinaryData(
  data: ArrayBuffer,
  get: () => { socket: WebSocket | null },
  set: (partial: { nodeTypeMap: Map<number, NodeType> }) => void,
) {
  try {
    if (debugState.isDataDebugEnabled()) {
      logger.debug(`Processing binary data: ${data.byteLength} bytes`);
    }

    // An unknown tag goes to the position reader, which declines it.
    const isAgentAction = data.byteLength > 0 && new DataView(data).getUint8(0) === MessageType.AGENT_ACTION;
    if (isAgentAction) handleAgentActionTagged(data);
    else await handlePositionFrame(data, get, set);
  } catch (error) {
    logger.error('Error processing binary data:', createErrorMetadata(error));
  }
}
