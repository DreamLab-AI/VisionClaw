import { describe, it, expect } from 'vitest';
import { encodeBroadcastAckPayload, BROADCAST_ACK_PAYLOAD_SIZE } from '../backpressure';

/** The full 21-byte frame is pinned in services/__tests__/BinaryWebSocketProtocol.ack.test.ts. */
describe('encodeBroadcastAckPayload', () => {
  it.each([[42, 100], [0, 0], [0x1_0000_0001, 5000]])('writes sequence %i and %i nodes', (sequence, nodes) => {
    const before = Date.now();
    const payload = encodeBroadcastAckPayload(sequence, nodes);
    const view = new DataView(payload);
    expect(payload.byteLength).toBe(BROADCAST_ACK_PAYLOAD_SIZE);
    expect(Number(view.getBigUint64(0, true))).toBe(sequence);
    expect(view.getUint32(8, true)).toBe(nodes);
    const sentAt = Number(view.getBigUint64(12, true));
    expect(sentAt).toBeGreaterThanOrEqual(before);
    expect(sentAt).toBeLessThanOrEqual(Date.now());
  });
});
