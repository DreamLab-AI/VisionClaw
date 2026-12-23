import { describe, it, expect } from 'vitest';
import { decodeAgentAction, decodeAgentActions } from '../agentMessages';
import { AGENT_ACTION_HEADER_SIZE } from '../frameTypes';
import type { AgentActionEvent } from '../frameTypes';

const sampleAction: AgentActionEvent = {
  sourceAgentId: 1,
  targetNodeId: 255,
  actionType: 3,
  timestamp: 9999,
  durationMs: 500,
};

/** The server's event layout; the client only decodes it. */
function encodeAgentActionPayload(event: AgentActionEvent): ArrayBuffer {
  const extra = event.payload ?? new Uint8Array(0);
  const out = new Uint8Array(AGENT_ACTION_HEADER_SIZE + extra.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, event.sourceAgentId, true);
  view.setUint32(4, event.targetNodeId, true);
  view.setUint8(8, event.actionType);
  view.setUint32(9, event.timestamp, true);
  view.setUint16(13, event.durationMs, true);
  out.set(extra, AGENT_ACTION_HEADER_SIZE);
  return out.buffer;
}

describe('agent action decode', () => {
  it('action without payload', () => {
    const buf = encodeAgentActionPayload(sampleAction);
    expect(buf.byteLength).toBe(AGENT_ACTION_HEADER_SIZE);
    const decoded = decodeAgentAction(buf);
    expect(decoded).not.toBeNull();
    expect(decoded!.sourceAgentId).toBe(sampleAction.sourceAgentId);
    expect(decoded!.targetNodeId).toBe(sampleAction.targetNodeId);
    expect(decoded!.actionType).toBe(sampleAction.actionType);
    expect(decoded!.timestamp).toBe(sampleAction.timestamp);
    expect(decoded!.durationMs).toBe(sampleAction.durationMs);
    expect(decoded!.payload).toBeUndefined();
  });

  it('action with extra payload bytes', () => {
    const extra = new Uint8Array([0xde, 0xad, 0xbe, 0xef]);
    const action: AgentActionEvent = { ...sampleAction, payload: extra };
    const buf = encodeAgentActionPayload(action);
    expect(buf.byteLength).toBe(AGENT_ACTION_HEADER_SIZE + 4);
    const decoded = decodeAgentAction(buf);
    expect(decoded!.payload).toEqual(extra);
  });

  it('returns null for undersized payload', () => {
    expect(decodeAgentAction(new ArrayBuffer(AGENT_ACTION_HEADER_SIZE - 1))).toBeNull();
  });
});


// ---- Shipping 0x23 wire frame (bare type tag + batch) ----
//
// Mirrors the server's encode_agent_actions (src/utils/binary_protocol.rs:1233):
// `[0x23][count:u16 le][(len:u16 le)(event 15B+payload)]…` — no 6-byte
// header. The store's tagged-frame branch decodes with data.slice(1); this
// round-trip pins that contract so the gate/offset can never silently drift
// again (beams went dark when a 6-byte strip misaligned the batch count).

function buildServerBatchFrame(actions: AgentActionEvent[]): ArrayBuffer {
  const encoded = actions.map(a => new Uint8Array(encodeAgentActionPayload(a)));
  const total = 3 + encoded.reduce((n, e) => n + 2 + e.byteLength, 0);
  const out = new Uint8Array(total);
  const view = new DataView(out.buffer);
  out[0] = 0x23;
  view.setUint16(1, actions.length, true);
  let offset = 3;
  for (const e of encoded) {
    view.setUint16(offset, e.byteLength, true);
    offset += 2;
    out.set(e, offset);
    offset += e.byteLength;
  }
  return out.buffer;
}

describe('shipping 0x23 batch frame decodes after a 1-byte tag strip', () => {
  it('round-trips a coalesced batch of three actions', () => {
    const actions: AgentActionEvent[] = [0, 1, 2].map(i => ({
      ...sampleAction,
      sourceAgentId: 10000 + i,
      targetNodeId: 400 + i,
    }));
    const frame = buildServerBatchFrame(actions);
    const decoded = decodeAgentActions(frame.slice(1));
    expect(decoded).toHaveLength(3);
    decoded.forEach((d, i) => {
      expect(d.sourceAgentId).toBe(10000 + i);
      expect(d.targetNodeId).toBe(400 + i);
      expect(d.durationMs).toBe(sampleAction.durationMs);
    });
  });

  it('a 6-byte strip misaligns the batch (the regression this guards)', () => {
    const frame = buildServerBatchFrame([sampleAction]);
    expect(decodeAgentActions(frame.slice(6))).not.toHaveLength(1);
  });
});
