// Re-exported so that callers keep their import paths.
export * from './binaryProtocol/frameTypes';

import { MessageType } from './binaryProtocol/frameTypes';
import { decodeAgentActions } from './binaryProtocol/agentMessages';
import { encodeBroadcastAckPayload } from './binaryProtocol/backpressure';

export const binaryProtocol = {
  /**
   * Acknowledge one applied position chunk (ADR-2141): `[0x34][20-byte payload]`, 21 bytes with no
   * message header, which is what the server's BinaryProtocol::decode_message reads.
   *
   * @param sequenceId - the sequence the chunk carried
   * @param nodesReceived - records read from it
   */
  createBroadcastAck(sequenceId: number, nodesReceived: number): ArrayBuffer {
    const payload = encodeBroadcastAckPayload(sequenceId, nodesReceived);
    const frame = new Uint8Array(1 + payload.byteLength);
    frame[0] = MessageType.BROADCAST_ACK;
    frame.set(new Uint8Array(payload), 1);
    return frame.buffer;
  },

  decodeAgentActions,
};
