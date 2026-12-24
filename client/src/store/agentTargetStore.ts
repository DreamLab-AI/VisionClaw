/**
 * agentTargetStore — the client agent registry (ADR-2142, ADR-2135).
 *
 * Fed from the one 0x23 AGENT_ACTION dispatch (store/websocket/binaryProtocol.ts). Every wire id with live
 * evidence is an agent, whatever its range: the six demo roles, real swarm agents (0x8200_0000..), or an
 * agentbox id nothing else knows. Per agent it keeps its most recent work node (`targets`), when it was last
 * heard (`seenAt`, presence for node-less agents) and its lifecycle (`agents`: state and name).
 *
 * A *state frame* (payload `state`: working | done | retired) is presence plus lifecycle: it never makes a
 * beam. `retired` removes the agent at once; the 60 s presence window (`VIRTUAL_AGENT_TTL_MS`) is only the
 * backstop. An ordinary action frame means the agent is working. The marker pass reads this registry and is
 * the only writer of an agent's drawn position.
 */

import { create } from 'zustand';
import type { AgentActionEvent } from '../services/binaryProtocol/frameTypes';
import { parseActionPayload } from '../services/binaryProtocol/agentActionPayload';
import { isVirtualAgentId, agentWireId, VIRTUAL_AGENT_TTL_MS } from '../features/bots/virtualAgents';

export interface AgentInfo {
  /** `done` only on an explicit done state frame; any ordinary action clears it. */
  state: 'working' | 'done';
  /** Display name from the last state frame that carried one. */
  name?: string;
  /** Seconds without an action, from the last keep-alive that said so; any other frame clears it. */
  quietS?: number;
  /** It waits for its user, by the last keep-alive; any frame that does not say so clears it. */
  blocked?: true;
}

interface AgentTargetState {
  /** agent wire id → most recent target KG node wire id. */
  targets: Map<number, number>;
  /** agent wire id → wall-clock ms of its most recent frame (presence). */
  seenAt: Map<number, number>;
  /** agent wire id → lifecycle state and name. */
  agents: Map<number, AgentInfo>;
  /** agent wire id → wall-clock ms of its last action (a state frame is none). */
  actedAt: Map<number, number>;
  /** Ingest a batch of 0x23 events (action and state frames); `now` is wall-clock ms. */
  pushActions: (events: AgentActionEvent[], now?: number) => void;
  /** Take the page numbers of agents that are still here. */
  setTargets: (targets: ReadonlyMap<number, number>) => void;
  /** Forget the pages that `gone` picks, or all: numbers of a graph that has changed. The next keep-alive names them anew. */
  forgetTargets: (gone?: (targetNodeId: number) => boolean) => void;
  /** Remove an agent at once (a `retired` state frame, or a despawn). */
  retire: (agentId: number) => void;
  /** Drop the shared-demo agents (reserved ids) when the demo stops. */
  clearVirtual: () => void;
  clear: () => void;
}

export const useAgentTargetStore = create<AgentTargetState>((set) => ({
  targets: new Map(),
  seenAt: new Map(),
  agents: new Map(),
  actedAt: new Map(),

  pushActions: (events, now = Date.now()) => {
    if (events.length === 0) return;
    set((state) => {
      const targets = new Map(state.targets);
      const seen = new Map(state.seenAt);
      const agents = new Map(state.agents);
      const acted = new Map(state.actedAt);
      // Backstop: forget whoever has not been heard from within the presence window.
      for (const [id, t] of seen) {
        if (now - t >= VIRTUAL_AGENT_TTL_MS) { seen.delete(id); targets.delete(id); agents.delete(id); acted.delete(id); }
      }
      for (const e of events) {
        if (!Number.isFinite(e.sourceAgentId)) continue;
        const id = agentWireId(e.sourceAgentId);
        const p = parseActionPayload(e.payload);
        if (p.state === 'retired') {
          seen.delete(id); targets.delete(id); agents.delete(id); acted.delete(id);
          continue;
        }
        seen.set(id, now);
        if (p.state === undefined) acted.set(id, now);
        if (e.targetNodeId > 0) targets.set(id, e.targetNodeId);
        const prev = agents.get(id);
        const name = p.name ?? prev?.name;
        const info: AgentInfo = { state: p.state ?? 'working' };
        if (name !== undefined) info.name = name;
        if (p.state === 'working' && p.quietS !== undefined) info.quietS = p.quietS;
        if (p.state === 'working' && p.blocked) info.blocked = true;
        agents.set(id, info);
      }
      return { targets, seenAt: seen, agents, actedAt: acted };
    });
  },

  setTargets: (named) => set((state) => {
    const here = [...named].filter(([id]) => state.seenAt.has(id));
    return here.length === 0 ? state : { targets: new Map([...state.targets, ...here]) };
  }),

  forgetTargets: (gone = () => true) => set((state) => {
    const kept = [...state.targets].filter(([, target]) => !gone(target));
    return kept.length === state.targets.size ? state : { targets: new Map(kept) };
  }),

  retire: (agentId) => {
    const id = agentWireId(agentId);
    set((state) => {
      if (!state.targets.has(id) && !state.seenAt.has(id) && !state.agents.has(id)) return state;
      const targets = new Map(state.targets); targets.delete(id);
      const seen = new Map(state.seenAt); seen.delete(id);
      const agents = new Map(state.agents); agents.delete(id);
      const acted = new Map(state.actedAt); acted.delete(id);
      return { targets, seenAt: seen, agents, actedAt: acted };
    });
  },

  clearVirtual: () => {
    set((state) => {
      const keep = <V,>(m: Map<number, V>) => new Map([...m].filter(([id]) => !isVirtualAgentId(id)));
      return { targets: keep(state.targets), seenAt: keep(state.seenAt), agents: keep(state.agents), actedAt: keep(state.actedAt) };
    });
  },

  clear: () => set({ targets: new Map(), seenAt: new Map(), agents: new Map(), actedAt: new Map() }),
}));
