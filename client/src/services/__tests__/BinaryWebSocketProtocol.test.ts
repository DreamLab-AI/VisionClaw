import { describe, it, expect } from 'vitest';
import { AGENT_ACTION_COLORS, AGENT_ACTION_HEADER_SIZE, AgentActionType } from '../BinaryWebSocketProtocol';
import { decodeAgentAction } from '../binaryProtocol/agentMessages';

describe('Agent Action Events (0x23)', () => {
  it('should decode a single agent action event', () => {
    // Create payload: 15 bytes header
    const payload = new ArrayBuffer(AGENT_ACTION_HEADER_SIZE);
    const view = new DataView(payload);

    // sourceAgentId: 1001
    view.setUint32(0, 1001, true);
    // targetNodeId: 5000
    view.setUint32(4, 5000, true);
    // actionType: Query (0)
    view.setUint8(8, AgentActionType.Query);
    // timestamp: 1234567890
    view.setUint32(9, 1234567890, true);
    // durationMs: 500
    view.setUint16(13, 500, true);

    const event = decodeAgentAction(payload);

    expect(event).not.toBeNull();
    expect(event!.sourceAgentId).toBe(1001);
    expect(event!.targetNodeId).toBe(5000);
    expect(event!.actionType).toBe(AgentActionType.Query);
    expect(event!.timestamp).toBe(1234567890);
    expect(event!.durationMs).toBe(500);
  });

  it('should decode all action types correctly', () => {
    const actionTypes = [
      AgentActionType.Query,
      AgentActionType.Update,
      AgentActionType.Create,
      AgentActionType.Delete,
      AgentActionType.Link,
      AgentActionType.Transform,
    ];

    for (const actionType of actionTypes) {
      const payload = new ArrayBuffer(AGENT_ACTION_HEADER_SIZE);
      const view = new DataView(payload);

      view.setUint32(0, 100, true);
      view.setUint32(4, 200, true);
      view.setUint8(8, actionType);
      view.setUint32(9, Date.now(), true);
      view.setUint16(13, 300, true);

      const event = decodeAgentAction(payload);

      expect(event).not.toBeNull();
      expect(event!.actionType).toBe(actionType);
    }
  });

  it('should handle agent action with payload', () => {
    const extraData = new Uint8Array([0xDE, 0xAD, 0xBE, 0xEF]);
    const payload = new ArrayBuffer(AGENT_ACTION_HEADER_SIZE + extraData.length);
    const view = new DataView(payload);

    view.setUint32(0, 100, true);
    view.setUint32(4, 200, true);
    view.setUint8(8, AgentActionType.Update);
    view.setUint32(9, 0, true);
    view.setUint16(13, 500, true);

    // Add extra payload
    new Uint8Array(payload, AGENT_ACTION_HEADER_SIZE).set(extraData);

    const event = decodeAgentAction(payload);

    expect(event).not.toBeNull();
    expect(event!.payload).toBeDefined();
    expect(event!.payload!.length).toBe(4);
    expect(event!.payload![0]).toBe(0xDE);
  });

  it('should reject payload that is too small', () => {
    const tooSmall = new ArrayBuffer(10); // Less than 15 bytes

    const event = decodeAgentAction(tooSmall);

    expect(event).toBeNull();
  });

  it('should have correct color mappings for all action types', () => {
    expect(AGENT_ACTION_COLORS[AgentActionType.Query]).toBe('#3b82f6');     // Blue
    expect(AGENT_ACTION_COLORS[AgentActionType.Update]).toBe('#eab308');    // Yellow
    expect(AGENT_ACTION_COLORS[AgentActionType.Create]).toBe('#22c55e');    // Green
    expect(AGENT_ACTION_COLORS[AgentActionType.Delete]).toBe('#ef4444');    // Red
    expect(AGENT_ACTION_COLORS[AgentActionType.Link]).toBe('#a855f7');      // Purple
    expect(AGENT_ACTION_COLORS[AgentActionType.Transform]).toBe('#06b6d4'); // Cyan
  });

  it('should have correct header size constant', () => {
    // 4 (sourceAgentId) + 4 (targetNodeId) + 1 (actionType) + 4 (timestamp) + 2 (durationMs) = 15
    expect(AGENT_ACTION_HEADER_SIZE).toBe(15);
  });
});
