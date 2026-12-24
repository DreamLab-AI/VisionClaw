/**
 * The desktop's decoders and its acknowledgement, held to frames that Rust wrote (ADR-2057).
 *
 * The files in `fixtures/` come from `crates/visionclaw-wire/examples/desktop_fixtures.rs`, the
 * crate both Rust ends are tested against, and a Rust test fails when they differ from what it
 * builds. So nothing here lays out a frame: a field moved on either side fails one of the two.
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, describe, it, expect, vi } from 'vitest';
import {
  BINARY_NODE_SIZE_V3,
  NODE_ID_MASK,
  PROTOCOL_V3,
  PROTOCOL_V5,
  openPositionFrame,
  parseBinaryNodeData,
  getActualNodeId,
  isAgentNode,
} from '../binaryProtocol';
import { binaryProtocol } from '../../services/BinaryWebSocketProtocol';
import { decodeAgentActions } from '../../services/binaryProtocol/agentMessages';

const V5_SEQ_BYTES = 8;

function golden(name: string): ArrayBuffer {
  return new Uint8Array(readFileSync(resolve(__dirname, 'fixtures', name))).buffer;
}

/** The two records of both position frames. */
const RECORDS = [
  {
    nodeId: 42,
    position: { x: 1.5, y: -2.25, z: 3.75 },
    velocity: { x: 0.5, y: -0.25, z: 0.125 },
    ssspDistance: 12.5,
    ssspParent: 7,
    clusterId: 3,
    anomalyScore: 0.75,
    communityId: 9,
    centrality: 0.0625,
  },
  {
    nodeId: 0x8000002a,
    position: { x: -10, y: 20, z: -30 },
    velocity: { x: 0, y: 0, z: 0 },
    ssspDistance: Infinity,
    ssspParent: -1,
    clusterId: 0,
    anomalyScore: 0,
    communityId: 0,
    centrality: 0,
  },
];

describe('position frames', () => {
  it('reads every field of a V3 frame', () => {
    const frame = golden('position_v3.bin');
    expect(new Uint8Array(frame)[0]).toBe(PROTOCOL_V3);
    expect(frame.byteLength).toBe(1 + 2 * BINARY_NODE_SIZE_V3);
    expect(parseBinaryNodeData(frame)).toEqual(RECORDS);
  });

  it('reads the same records and the sequence out of a V5 frame', () => {
    const frame = golden('position_v5.bin');
    expect(new Uint8Array(frame)[0]).toBe(PROTOCOL_V5);
    expect(frame.byteLength).toBe(1 + V5_SEQ_BYTES + 2 * BINARY_NODE_SIZE_V3);
    expect(parseBinaryNodeData(frame)).toEqual(RECORDS);
    expect(openPositionFrame(frame)?.broadcastSequence).toBe(2 ** 32 + 1234);
  });

  it('keeps the class flags on the wire id and strips them on request', () => {
    const agent = parseBinaryNodeData(golden('position_v3.bin'))[1];
    expect(isAgentNode(agent.nodeId)).toBe(true);
    expect(getActualNodeId(agent.nodeId)).toBe(42);
    expect(NODE_ID_MASK).toBe(0x03ffffff);
  });

  it('declines a V2 frame — the server rejects V2 outright (ADR-2057)', () => {
    const buf = new ArrayBuffer(1 + 36);
    new DataView(buf).setUint8(0, 2);
    expect(parseBinaryNodeData(buf)).toEqual([]);
  });

  it('declines an unknown protocol version instead of auto-detecting (ADR-2057)', () => {
    const buf = new ArrayBuffer(1 + 36);
    new DataView(buf).setUint8(0, 0x7f);
    expect(parseBinaryNodeData(buf)).toEqual([]);
  });

  it('declines a V5 frame shorter than the 8-byte sequence, matching the server', () => {
    // Server: `if payload.len() < WIRE_V5_SEQ_SIZE` -> "V5 frame too small for
    // broadcast sequence". The client's
    // equivalent boundary is the whole frame: 1 version byte + 8 sequence bytes.
    for (const len of [1, 4, 8]) {
      const buf = new ArrayBuffer(len);
      new DataView(buf).setUint8(0, PROTOCOL_V5);
      expect(parseBinaryNodeData(buf)).toEqual([]);
    }
    // Exactly the header with no body is also empty, not garbage.
    expect(parseBinaryNodeData(golden('position_v5.bin').slice(0, 1 + V5_SEQ_BYTES))).toEqual([]);
  });

  it('declines a sibling opcode rather than reinterpreting it as node records', () => {
    for (const opcode of [0x23, 0x43, 0x44]) {
      const buf = new ArrayBuffer(1 + BINARY_NODE_SIZE_V3);
      new DataView(buf).setUint8(0, opcode);
      expect(parseBinaryNodeData(buf)).toEqual([]);
    }
  });
});

describe('position acknowledgement (0x34)', () => {
  afterEach(() => vi.useRealTimers());

  it('is written as Rust writes it', () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_700_000_000_123);
    const written = binaryProtocol.createBroadcastAck(48_113, 2500);
    expect(new Uint8Array(written)).toEqual(new Uint8Array(golden('ack.bin')));
  });
});

describe('agent actions (0x23)', () => {
  it('reads every field of a batch, with and without a payload', () => {
    const frame = golden('agent_actions.bin');
    expect(new Uint8Array(frame)[0]).toBe(0x23);
    const events = decodeAgentActions(frame.slice(1));
    expect(events).toHaveLength(2);
    expect(events[0]).toMatchObject({
      sourceAgentId: 0x82000001,
      targetNodeId: 42,
      actionType: 4,
      timestamp: 123_456,
      durationMs: 2000,
    });
    expect(new TextDecoder().decode(events[0].payload)).toBe('{"intent":"linking"}');
    expect(events[1]).toEqual({
      sourceAgentId: 0x82000002,
      targetNodeId: 43,
      actionType: 0,
      timestamp: 123_457,
      durationMs: 250,
    });
  });

  it('keeps the whole events of a batch that was cut short', () => {
    const frame = golden('agent_actions.bin');
    expect(decodeAgentActions(frame.slice(1, frame.byteLength - 1))).toHaveLength(1);
  });
});
