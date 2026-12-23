import { createLogger, createErrorMetadata } from '../../../../utils/loggerConfig';
import { debugState } from '../../../../utils/clientDebugState';
import { BinaryNodeData, createBinaryNodeData, Vec3 } from '../../../../types/binaryProtocol';
import { binaryProtocol } from '../../../../services/BinaryWebSocketProtocol';
import { graphWorkerProxy } from '../graphWorkerProxy';
import { useWorkerErrorStore } from '../../../../store/workerErrorStore';
import type { WebSocketAdapter } from '../../../../store/websocketStore';
import type { GraphData } from '../graphWorkerProxy';

const logger = createLogger('GraphDataManager.wsClient');

/**
 * Process a raw binary WebSocket frame that carries physics positions.
 *
 * Every ack-paced chunk is applied. Delegates zero-copy to the worker via
 * `graphWorkerProxy.processBinaryFrame` (ADR-03 D7), which empties `positionData`.
 * Returns how many records named a node missing from the topology.
 */
export async function handleBinaryFrame(
  positionData: ArrayBuffer,
  _lastUpdateTime: number,
  onUpdateTime: (t: number) => void,
): Promise<number> {
  if (!positionData || positionData.byteLength === 0) return 0;

  const now = Date.now();
  onUpdateTime(now);

  try {
    if (debugState.isDataDebugEnabled()) {
      logger.debug(`Received binary data: ${positionData.byteLength} bytes`);
    }

    // Single binary entry point. The caller's ordered queue and the server's
    // per-chunk acknowledgement pace application; no frame may be throttled here.
    const frame = new Uint8Array(positionData);
    const unknown = await graphWorkerProxy.processBinaryFrame(frame);
    useWorkerErrorStore.getState().resetTransientErrors();

    if (debugState.isDataDebugEnabled()) {
      logger.debug('Processed binary data through worker');
    }
    return unknown;
  } catch (error) {
    logger.error('Error processing binary position data:', createErrorMetadata(error));
    useWorkerErrorStore.getState().recordTransientError('updateNodePositions');
    throw error;
  }
}

/**
 * Send current node positions to the backend over WebSocket.
 * Only fires while binary updates are enabled AND the user is actively
 * interacting (drag/pan) to avoid unnecessary upstream traffic.
 */
export async function sendNodePositions(
  binaryUpdatesEnabled: boolean,
  webSocketService: WebSocketAdapter | null,
  isUserInteracting: boolean,
  lastGraphData: GraphData | null,
  nodeIdMap: Map<string, number>,
  ensureNodeHasValidPosition: (node: import('../graphWorkerProxy').Node) => import('../graphWorkerProxy').Node,
): Promise<void> {
  if (!binaryUpdatesEnabled || !webSocketService || !isUserInteracting) return;

  try {
    const currentData = lastGraphData ?? { nodes: [], edges: [] };

    const binaryNodes: BinaryNodeData[] = currentData.nodes
      .filter(node => node && node.id)
      .map(node => {
        const validatedNode = ensureNodeHasValidPosition(node);
        const numericId = nodeIdMap.get(validatedNode.id) || 0;
        if (numericId === 0) {
          logger.warn(`No numeric ID found for node ${validatedNode.id}, skipping`);
          return null;
        }
        const velocity: Vec3 = (validatedNode.metadata?.velocity as Vec3) || { x: 0, y: 0, z: 0 };
        return {
          nodeId: numericId,
          position: {
            x: validatedNode.position.x || 0,
            y: validatedNode.position.y || 0,
            z: validatedNode.position.z || 0,
          },
          velocity,
        };
      })
      .filter((node): node is BinaryNodeData => node !== null);

    const buffer = createBinaryNodeData(binaryNodes);
    webSocketService.send(buffer);

    if (debugState.isDataDebugEnabled()) {
      logger.debug(`Sent positions for ${binaryNodes.length} nodes`);
    }
  } catch (error) {
    logger.error('Error sending node positions:', createErrorMetadata(error));
  }
}

/**
 * Activate binary position updates once the WebSocket is ready.
 * Polls with a 500 ms back-off when the socket is not yet open.
 *
 * @param webSocketService  Live WebSocket adapter.
 * @param setBinaryEnabled  Callback to flip the enabled flag.
 * @param retryTimerRef     Current retry timer handle (may be null).
 * @param onRetryTimer      Called with the new timer handle so the orchestrator can cancel it.
 */
export function enableBinaryUpdates(
  webSocketService: WebSocketAdapter | null,
  setBinaryEnabled: (v: boolean) => void,
  retryTimerRef: number | null,
  onRetryTimer: (handle: number | null) => void,
): void {
  if (!webSocketService) {
    logger.warn('Cannot enable binary updates: WebSocket service not set');
    return;
  }

  if (webSocketService.isReady()) {
    setBinaryEnabled(true);
    return;
  }

  if (retryTimerRef !== null) window.clearTimeout(retryTimerRef);

  const handle = window.setTimeout(() => {
    onRetryTimer(null);
    if (webSocketService.isReady()) {
      setBinaryEnabled(true);
      if (debugState.isEnabled()) logger.info('WebSocket ready, binary updates enabled');
    } else {
      if (debugState.isEnabled()) logger.info('WebSocket not ready yet, retrying...');
      enableBinaryUpdates(webSocketService, setBinaryEnabled, null, onRetryTimer);
    }
  }, 500) as unknown as number;

  onRetryTimer(handle);
}
