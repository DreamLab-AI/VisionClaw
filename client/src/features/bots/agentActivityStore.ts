/**
 * What agents have done, newest first: the desktop's record of the 0x23 action stream. It is a store,
 * not panel state, so that actions arriving while the Agent Ops panel is closed are there when it opens.
 * Fed by the one dispatch in `store/websocket/binaryProtocol.ts`; state frames never reach it.
 */
import { create } from 'zustand';
import type { AgentActionEvent } from '../../services/binaryProtocol/frameTypes';
import { toFeedEntry, type AgentActionFeedEntry } from './agentFeedEntry';
import { agentWireId } from './virtualAgents';

export const AGENT_ACTIVITY_LIMIT = 200;

interface AgentActivityState {
  /** `sourceAgentId` is the flagged wire id; `ts` is when the action arrived here. */
  entries: AgentActionFeedEntry[];
  push: (events: AgentActionEvent[], now?: number) => void;
  clear: () => void;
}

let sequence = 0;

export const useAgentActivityStore = create<AgentActivityState>((set) => ({
  entries: [],
  push: (events, now = Date.now()) => {
    if (events.length === 0) return;
    // Wire order is chronological: the batch's newest goes on top.
    const incoming = events
      .map(e => toFeedEntry({ ...e, sourceAgentId: agentWireId(e.sourceAgentId) }, sequence++, now))
      .reverse();
    set(({ entries }) => ({ entries: incoming.concat(entries).slice(0, AGENT_ACTIVITY_LIMIT) }));
  },
  clear: () => set({ entries: [] }),
}));
