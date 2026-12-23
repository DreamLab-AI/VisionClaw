import { createLogger } from '../utils/loggerConfig';

const logger = createLogger('binaryProtocol');


/**
 * Binary Protocol for WebSocket node data communication
 * Aligns with server-side src/utils/binary_protocol.rs
 *
 * Protocol Versions:
 * - V2: RETIRED 36-byte stride; declined.
 * - V3: 52 bytes per node (adds cluster_id, anomaly_score, community_id, centrality)
 * - V4: RETIRED delta encoding. Positions are always absolute; a V4 frame is declined.
 * - V5: V3 records behind an 8-byte broadcast sequence (the live stream)
 *
 * V3 wire layout (ADR-031 D2): id@0, position@4 (12B), velocity@16 (12B),
 * sssp_distance@28 (f32), sssp_parent@32 (i32), cluster_id@36 (u32),
 * anomaly@40 (f32), community@44 (u32), centrality@48 (f32). Stride 52 B.
 */

export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

export interface BinaryNodeData {
  nodeId: number;
  position: Vec3;
  velocity: Vec3;
  ssspDistance: number;
  ssspParent: number;
  // V3 analytics fields (optional for backwards compatibility)
  clusterId?: number;
  anomalyScore?: number;
  communityId?: number;
  /** PageRank centrality, normalised (ADR-031 D2, wire offset 48). */
  centrality?: number;
}

/** One 52-byte position record, with an absolute position that replaces the previous one. */
export interface PositionRecord {
  /** Wire id: the type flags are still in its high bits. */
  nodeId: number;
  x: number;
  y: number;
  z: number;
  vx: number;
  vy: number;
  vz: number;
  ssspDistance: number;
  ssspParent: number;
  clusterId: number;
  anomalyScore: number;
  communityId: number;
  centrality: number;
}

// Protocol version constants (must match server)
export const PROTOCOL_V2 = 2;
export const PROTOCOL_V3 = 3;
export const PROTOCOL_V4 = 4;
export const PROTOCOL_V5 = 5;

/**
 * Opcodes that ride the same binary socket as position frames but belong to a
 * DIFFERENT codec with its own framing rules (ADR-2019 tag-byte registry):
 *
 * - `0x23` agent-action batch: `[0x23][u16 count]([u16 len][event])*`
 * - `0x43` avatar pose (XR presence sibling frame)
 * - `0x44` agent co-presence (ADR-2020)
 *
 * None of these is a position-frame version. The position decoder must decline
 * them rather than attempt size-based auto-detection, which would happily
 * reinterpret their payload as node records (ADR-2057 removed that fallback
 * entirely — an unrecognised version is now declined outright).
 */
export const SIBLING_OPCODES: ReadonlySet<number> = new Set([0x23, 0x43, 0x44]);

// V3 wire format: 52 bytes per node. ADR-2057 removed the 36-byte V2 stride and
// its size-autodetect heuristic: the server rejects V2 outright
// (`src/utils/binary_protocol.rs:565`), so nothing on the live wire is 36 bytes.
export const BINARY_NODE_SIZE_V3 = 52;
// Default to V3 (current server default)
export const BINARY_NODE_SIZE = BINARY_NODE_SIZE_V3;

// Field offsets (same for V2 and V3)
export const BINARY_NODE_ID_OFFSET = 0;
export const BINARY_POSITION_OFFSET = 4;
export const BINARY_VELOCITY_OFFSET = 16;
export const BINARY_SSSP_DISTANCE_OFFSET = 28;
export const BINARY_SSSP_PARENT_OFFSET = 32;
// V3 analytics offsets
export const BINARY_CLUSTER_ID_OFFSET = 36;
export const BINARY_ANOMALY_SCORE_OFFSET = 40;
export const BINARY_COMMUNITY_ID_OFFSET = 44;
// ADR-031 D2: PageRank centrality (f32) appended at the V3 tail.
export const BINARY_CENTRALITY_OFFSET = 48;

// Node type flag constants (Protocol V2/V3 - must match server)
export const AGENT_NODE_FLAG = 0x80000000;
export const KNOWLEDGE_NODE_FLAG = 0x40000000;
// NODE_ID_MASK: bits 0-25 only (excludes ALL flag bits 26-31: agent, knowledge, ontology type)
// Must match server's NODE_ID_MASK (0x03FFFFFF) to correctly strip ontology type flags
export const NODE_ID_MASK = 0x03FFFFFF;

// Ontology node type flags (bits 26-28)
export const ONTOLOGY_TYPE_MASK = 0x1C000000;
export const ONTOLOGY_CLASS_FLAG = 0x04000000;
export const ONTOLOGY_INDIVIDUAL_FLAG = 0x08000000;
export const ONTOLOGY_PROPERTY_FLAG = 0x10000000;

export enum NodeType {
  Knowledge = 'knowledge',
  Agent = 'agent',
  OntologyClass = 'ontology_class',
  OntologyIndividual = 'ontology_individual',
  OntologyProperty = 'ontology_property',
  Unknown = 'unknown'
}

export function getNodeType(nodeId: number): NodeType {
  if ((nodeId & AGENT_NODE_FLAG) !== 0) {
    return NodeType.Agent;
  } else if ((nodeId & KNOWLEDGE_NODE_FLAG) !== 0) {
    return NodeType.Knowledge;
  } else if ((nodeId & ONTOLOGY_TYPE_MASK) === ONTOLOGY_CLASS_FLAG) {
    return NodeType.OntologyClass;
  } else if ((nodeId & ONTOLOGY_TYPE_MASK) === ONTOLOGY_INDIVIDUAL_FLAG) {
    return NodeType.OntologyIndividual;
  } else if ((nodeId & ONTOLOGY_TYPE_MASK) === ONTOLOGY_PROPERTY_FLAG) {
    return NodeType.OntologyProperty;
  }
  return NodeType.Unknown;
}

export function getActualNodeId(nodeId: number): number {
  return nodeId & NODE_ID_MASK;
}

export function isAgentNode(nodeId: number): boolean {
  return (nodeId & AGENT_NODE_FLAG) !== 0;
}

export function isKnowledgeNode(nodeId: number): boolean {
  return (nodeId & KNOWLEDGE_NODE_FLAG) !== 0;
}

export function isOntologyNode(nodeId: number): boolean {
  return (nodeId & ONTOLOGY_TYPE_MASK) !== 0;
}

/**
 * The records of one V3 or V5 frame, read in place. Iterating yields the SAME object each time,
 * refilled: read what you need and do not keep it. Records whose position or velocity is not
 * finite are left out, and a torn last record is ignored.
 *
 * Every live chunk passes through here twice (the worker for positions, the main thread for
 * analytics and node types), so it copies nothing and allocates nothing per record.
 */
export class PositionFrame implements Iterable<PositionRecord> {
  private readonly view: DataView;

  constructor(
    buffer: ArrayBuffer,
    private readonly start: number,
    /** V5 only: the server's sequence for this chunk, which the acknowledgement names. */
    readonly broadcastSequence?: number,
  ) {
    this.view = new DataView(buffer);
  }

  [Symbol.iterator](): Iterator<PositionRecord> {
    const { view } = this;
    const end = view.byteLength - BINARY_NODE_SIZE_V3;
    const record: PositionRecord = {
      nodeId: 0, x: 0, y: 0, z: 0, vx: 0, vy: 0, vz: 0, ssspDistance: 0, ssspParent: 0,
      clusterId: 0, anomalyScore: 0, communityId: 0, centrality: 0,
    };
    const result = { done: false as boolean, value: record };
    let offset = this.start;
    return {
      next: () => {
        while (offset <= end) {
          const at = offset;
          offset += BINARY_NODE_SIZE_V3;
          record.x = view.getFloat32(at + BINARY_POSITION_OFFSET, true);
          record.y = view.getFloat32(at + BINARY_POSITION_OFFSET + 4, true);
          record.z = view.getFloat32(at + BINARY_POSITION_OFFSET + 8, true);
          record.vx = view.getFloat32(at + BINARY_VELOCITY_OFFSET, true);
          record.vy = view.getFloat32(at + BINARY_VELOCITY_OFFSET + 4, true);
          record.vz = view.getFloat32(at + BINARY_VELOCITY_OFFSET + 8, true);
          // Zero times NaN or infinity is NaN, so the sum is 0 only when all six are finite.
          if (record.x * 0 + record.y * 0 + record.z * 0 + record.vx * 0 + record.vy * 0 + record.vz * 0 !== 0) continue;
          record.nodeId = view.getUint32(at + BINARY_NODE_ID_OFFSET, true);
          record.ssspDistance = view.getFloat32(at + BINARY_SSSP_DISTANCE_OFFSET, true);
          record.ssspParent = view.getInt32(at + BINARY_SSSP_PARENT_OFFSET, true);
          record.clusterId = view.getUint32(at + BINARY_CLUSTER_ID_OFFSET, true);
          record.anomalyScore = view.getFloat32(at + BINARY_ANOMALY_SCORE_OFFSET, true);
          record.communityId = view.getUint32(at + BINARY_COMMUNITY_ID_OFFSET, true);
          record.centrality = view.getFloat32(at + BINARY_CENTRALITY_OFFSET, true);
          return result;
        }
        result.done = true;
        return result;
      },
    };
  }
}

/** V3: [3][records]. V5: [5][u64 LE sequence][records]. */
const V3_HEADER_SIZE = 1;
const V5_HEADER_SIZE = 9;

/**
 * Open a position frame, or null when the buffer is not one. Fails closed (ADR-2057): the server
 * sends V3 and V5 only, and guessing at anything else would place nodes from bytes that are not
 * positions. That covers the retired V2 stride and V4 deltas, and the sibling opcodes, which
 * have their own decoders (ADR-2019).
 */
export function openPositionFrame(buffer: ArrayBuffer): PositionFrame | null {
  // A transferred (detached) buffer also reports no bytes.
  if (!buffer || buffer.byteLength === 0) return null;
  const view = new DataView(buffer);
  const version = view.getUint8(0);
  if (version === PROTOCOL_V3) return new PositionFrame(buffer, V3_HEADER_SIZE);
  if (version === PROTOCOL_V5) {
    if (buffer.byteLength < V5_HEADER_SIZE) return null;
    // Exact up to 2^53, which no session reaches.
    const sequence = view.getUint32(1, true) + view.getUint32(5, true) * 0x100000000;
    return new PositionFrame(buffer, V5_HEADER_SIZE, sequence);
  }
  logger.warn(
    SIBLING_OPCODES.has(version)
      ? `Declining frame for sibling opcode 0x${version.toString(16)}: route it to its own decoder.`
      : `Declining frame with protocol version ${version}: expected V3 (0x03) or the V5 envelope (0x05).`,
  );
  return null;
}

/** Every record as its own object. The wire-format tests compare whole records with this. */
export function parseBinaryNodeData(buffer: ArrayBuffer): BinaryNodeData[] {
  const frame = openPositionFrame(buffer);
  if (!frame) return [];
  return Array.from(frame, (r) => ({
    nodeId: r.nodeId,
    position: { x: r.x, y: r.y, z: r.z },
    velocity: { x: r.vx, y: r.vy, z: r.vz },
    ssspDistance: r.ssspDistance,
    ssspParent: r.ssspParent,
    clusterId: r.clusterId,
    anomalyScore: r.anomalyScore,
    communityId: r.communityId,
    centrality: r.centrality,
  }));
}

/**
 * Create binary node data for sending to server
 * Uses Protocol V3 format (52 bytes per node)
 */
export function createBinaryNodeData(nodes: BinaryNodeData[]): ArrayBuffer {
  // 1 byte version header + nodes * 52 bytes
  const buffer = new ArrayBuffer(1 + nodes.length * BINARY_NODE_SIZE_V3);
  const view = new DataView(buffer);

  // Write version header
  view.setUint8(0, PROTOCOL_V3);

  nodes.forEach((node, i) => {
    const offset = 1 + (i * BINARY_NODE_SIZE_V3);

    // Node ID
    view.setUint32(offset + BINARY_NODE_ID_OFFSET, node.nodeId, true);

    // Position
    view.setFloat32(offset + BINARY_POSITION_OFFSET, node.position.x, true);
    view.setFloat32(offset + BINARY_POSITION_OFFSET + 4, node.position.y, true);
    view.setFloat32(offset + BINARY_POSITION_OFFSET + 8, node.position.z, true);

    // Velocity
    view.setFloat32(offset + BINARY_VELOCITY_OFFSET, node.velocity.x, true);
    view.setFloat32(offset + BINARY_VELOCITY_OFFSET + 4, node.velocity.y, true);
    view.setFloat32(offset + BINARY_VELOCITY_OFFSET + 8, node.velocity.z, true);

    // SSSP data
    view.setFloat32(offset + BINARY_SSSP_DISTANCE_OFFSET, node.ssspDistance ?? Infinity, true);
    view.setInt32(offset + BINARY_SSSP_PARENT_OFFSET, node.ssspParent ?? -1, true);

    // V3 analytics data
    view.setUint32(offset + BINARY_CLUSTER_ID_OFFSET, node.clusterId ?? 0, true);
    view.setFloat32(offset + BINARY_ANOMALY_SCORE_OFFSET, node.anomalyScore ?? 0, true);
    view.setUint32(offset + BINARY_COMMUNITY_ID_OFFSET, node.communityId ?? 0, true);
    view.setFloat32(offset + BINARY_CENTRALITY_OFFSET, node.centrality ?? 0, true);
  });

  return buffer;
}

/**
 * Message type constants (must match server)
 */
export enum MessageType {
  BinaryPositions = 0x00,
  VoiceData = 0x02,
  ControlFrame = 0x03,
  PositionDelta = 0x04,
  BroadcastAck = 0x34,
}
