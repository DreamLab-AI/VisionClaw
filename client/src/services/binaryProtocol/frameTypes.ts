/**
 * Tags and types of the frames that are not position frames. The live socket carries only
 * unframed messages: a bare version byte (0x03 or 0x05, types/binaryProtocol.ts) or a bare tag
 * from the enum below. The registry of reserved numbers is docs/PROTOCOL-registry.md.
 */
export enum MessageType {
  AGENT_ACTION = 0x23,  // server to client
  BROADCAST_ACK = 0x34, // client to server
}

// Agent action types for ephemeral connection visualization
export enum AgentActionType {
  Query = 0,      // Agent querying data node (blue)
  Update = 1,     // Agent updating data node (yellow)
  Create = 2,     // Agent creating data node (green)
  Delete = 3,     // Agent deleting data node (red)
  Link = 4,       // Agent linking nodes (purple)
  Transform = 5,  // Agent transforming data (cyan)
}

// Agent action event for visualization
export interface AgentActionEvent {
  sourceAgentId: number;    // 4 bytes - ID of the acting agent
  targetNodeId: number;     // 4 bytes - ID of the target data node
  actionType: AgentActionType; // 1 byte
  timestamp: number;        // 4 bytes - Event timestamp (ms)
  durationMs: number;       // 2 bytes - Animation duration hint
  payload?: Uint8Array;     // Variable - Optional metadata
}

// Color mapping for action types (used by visualization layer)
export const AGENT_ACTION_COLORS: Record<AgentActionType, string> = {
  [AgentActionType.Query]: '#3b82f6',     // Blue
  [AgentActionType.Update]: '#eab308',    // Yellow
  [AgentActionType.Create]: '#22c55e',    // Green
  [AgentActionType.Delete]: '#ef4444',    // Red
  [AgentActionType.Link]: '#a855f7',      // Purple
  [AgentActionType.Transform]: '#06b6d4', // Cyan
};

// Wire format size for agent action header
export const AGENT_ACTION_HEADER_SIZE = 15;
