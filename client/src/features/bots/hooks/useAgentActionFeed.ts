import { useCallback, useEffect, useRef, useState } from 'react';
import { useWebSocketStore } from '@/store/websocketStore';
import type { AgentActionEvent } from '@/services/BinaryWebSocketProtocol';
import { isAgentStateFrame } from '@/services/binaryProtocol/agentActionPayload';
import { toFeedEntry, type AgentActionFeedEntry } from '../agentFeedEntry';

export { AGENT_ACTION_VERBS, agentActionVerb, type AgentActionFeedEntry } from '../agentFeedEntry';

const DEFAULT_LIMIT = 200;

export interface UseAgentActionFeedOptions {
  /** Ring-buffer cap; oldest entries are dropped past this (default 200). */
  limit?: number;
  /** Subscribe to the live stream (default true). */
  enabled?: boolean;
}

export interface UseAgentActionFeedReturn {
  /** Newest first. */
  entries: AgentActionFeedEntry[];
  clear: () => void;
}

/**
 * Live feed of 0x23 AGENT_ACTION events decoded off the binary WebSocket
 * (store/websocket/binaryProtocol.ts → emit('agent-action')). Holds a bounded,
 * newest-first ring buffer so panels can render the real action stream rather
 * than synthesising lines from polled status snapshots.
 */
export function useAgentActionFeed(
  options: UseAgentActionFeedOptions = {},
): UseAgentActionFeedReturn {
  const { limit = DEFAULT_LIMIT, enabled = true } = options;
  const [entries, setEntries] = useState<AgentActionFeedEntry[]>([]);
  const seqRef = useRef(0);
  const wsOn = useWebSocketStore(state => state.on);

  const clear = useCallback(() => {
    setEntries([]);
  }, []);

  useEffect(() => {
    if (!enabled) return;

    const unsubscribe = wsOn('agent-action', (data: unknown) => {
      const actions = data as AgentActionEvent[];
      if (!Array.isArray(actions) || actions.length === 0) return;

      // Wire order is chronological; reverse so the batch's newest lands first.
      // State frames are presence, not activity: the registry takes them, the transcript does not.
      const incoming = actions
        .filter(action => !isAgentStateFrame(action))
        .map(action => toFeedEntry(action, seqRef.current++))
        .reverse();

      if (incoming.length === 0) return;
      setEntries(prev => {
        const merged = incoming.concat(prev);
        return merged.length > limit ? merged.slice(0, limit) : merged;
      });
    });

    return unsubscribe;
  }, [enabled, wsOn, limit]);

  // Trim in place when the cap shrinks between renders.
  useEffect(() => {
    setEntries(prev => (prev.length > limit ? prev.slice(0, limit) : prev));
  }, [limit]);

  return { entries, clear };
}

export default useAgentActionFeed;
