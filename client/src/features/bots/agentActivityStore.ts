/**
 * What agents have done, newest first: the desktop's record of the 0x23 action stream. It is a store,
 * not panel state, so that actions arriving while the Agent Ops panel is closed are there when it opens.
 * Fed by the one dispatch in `store/websocket/binaryProtocol.ts`; state frames never reach it.
 */
import { create } from 'zustand';
import type { AgentActionEvent } from '../../services/binaryProtocol/frameTypes';
import { toFeedEntry, type AgentActionFeedEntry } from './agentFeedEntry';
import { nameplateText } from './agentNames';
import { agentWireId } from './virtualAgents';

export const AGENT_ACTIVITY_LIMIT = 200;

interface AgentActivityState {
  /** `sourceAgentId` is the flagged wire id; `ts` is when the action arrived here. */
  entries: AgentActionFeedEntry[];
  push: (events: AgentActionEvent[], now?: number) => void;
  /** Wire id → the last name the agent was listed under, so its lines keep it after it leaves. */
  names: ReadonlyMap<number, string>;
  remember: (agents: ReadonlyArray<{ wireId?: number; name: string }>) => void;
  /** Drop every line that names a page, and the words of the others. */
  forgetWords: () => void;
  /** Drop the lines whose target `gone` says has left the graph. */
  forgetPages: (gone: (targetNodeId: number) => boolean) => void;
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
  names: new Map(),
  remember: (agents) => set((state) => {
    // Names are kept for whoever is listed now or still has a line; anyone else would pile up for ever.
    const names = new Map<number, string>();
    for (const e of state.entries) {
      const held = state.names.get(e.sourceAgentId);
      if (held !== undefined) names.set(e.sourceAgentId, held);
    }
    for (const { wireId, name } of agents) {
      if (wireId === undefined) continue;
      // A bare wire id is the lack of a name, so it never replaces one.
      const held = state.names.get(wireId);
      names.set(wireId, held !== undefined && name === nameplateText(wireId, undefined, undefined) ? held : name);
    }
    const same = names.size === state.names.size && [...names].every(([id, name]) => state.names.get(id) === name);
    return same ? state : { names };
  }),
  forgetWords: () => set(({ entries }) => (entries.length === 0 ? {} : {
    entries: entries.filter(e => e.targetNodeId === 0).map(e => ({ ...e, intent: undefined, verification: undefined })),
  })),
  forgetPages: (gone) => set(({ entries }) => {
    const kept = entries.filter(e => e.targetNodeId === 0 || !gone(e.targetNodeId));
    return kept.length === entries.length ? {} : { entries: kept };
  }),
  clear: () => set({ entries: [], names: new Map() }),
}));
