// ACK payload: 8 bytes sequenceId + 4 bytes nodesReceived + 8 bytes timestamp = 20 bytes
export const BROADCAST_ACK_PAYLOAD_SIZE = 20;

/**
 * Encode a broadcast acknowledgement payload for backpressure flow control.
 * Send after the client processes a position update broadcast.
 *
 * @param sequenceId - Server broadcast sequence number (from position update header)
 * @param nodesReceived - Number of nodes successfully processed
 * @returns Binary payload (the caller puts the 0x34 tag before it)
 */
export function encodeBroadcastAckPayload(
  sequenceId: number,
  nodesReceived: number
): ArrayBuffer {
  const payload = new ArrayBuffer(BROADCAST_ACK_PAYLOAD_SIZE);
  const view = new DataView(payload);

  // Write sequenceId as BigInt64 (8 bytes, little-endian)
  const lowBits = sequenceId >>> 0;
  const highBits = Math.floor(sequenceId / 0x100000000) >>> 0;
  view.setUint32(0, lowBits, true);
  view.setUint32(4, highBits, true);

  // Write nodesReceived (4 bytes, little-endian)
  view.setUint32(8, nodesReceived, true);

  // Write timestamp (8 bytes, little-endian)
  const timestamp = Date.now();
  const tsLowBits = timestamp >>> 0;
  const tsHighBits = Math.floor(timestamp / 0x100000000) >>> 0;
  view.setUint32(12, tsLowBits, true);
  view.setUint32(16, tsHighBits, true);

  return payload;
}
