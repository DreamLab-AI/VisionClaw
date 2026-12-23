import { createLogger, createErrorMetadata } from '../../../../utils/loggerConfig';
import { debugState } from '../../../../utils/clientDebugState';
import { graphWorkerProxy } from '../graphWorkerProxy';
import { useWorkerErrorStore } from '../../../../store/workerErrorStore';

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
