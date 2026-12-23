// agents-5: what agents did is kept from the moment it arrives, open panel or not.
import { describe, it, expect, beforeEach } from 'vitest';
import { AgentActionType, type AgentActionEvent } from '@/services/BinaryWebSocketProtocol';
import { useAgentActivityStore, AGENT_ACTIVITY_LIMIT } from '../agentActivityStore';

const DEMO_ARCHITECT = 0x8000d001;
const event = (over: Partial<AgentActionEvent> = {}): AgentActionEvent => ({
  sourceAgentId: DEMO_ARCHITECT, targetNodeId: 7, actionType: AgentActionType.Query,
  // The wire clock is epoch ms modulo u32::MAX: not a time of day.
  timestamp: 1234, durationMs: 0, payload: new TextEncoder().encode('{"intent":"reading"}'), ...over,
});

describe('agent activity store', () => {
  beforeEach(() => useAgentActivityStore.getState().clear());

  it('keeps actions newest first, stamped with the time they arrived', () => {
    useAgentActivityStore.getState().push([event()], 5_000);
    useAgentActivityStore.getState().push([event({ targetNodeId: 8 })], 6_000);
    const { entries } = useAgentActivityStore.getState();
    expect(entries.map(e => [e.targetNodeId, e.ts, e.intent])).toEqual([[8, 6_000, 'reading'], [7, 5_000, 'reading']]);
    expect(entries[0].sourceAgentId).toBe(DEMO_ARCHITECT);
  });

  it('is bounded', () => {
    useAgentActivityStore.getState().push(Array.from({ length: AGENT_ACTIVITY_LIMIT + 5 }, () => event()));
    expect(useAgentActivityStore.getState().entries).toHaveLength(AGENT_ACTIVITY_LIMIT);
  });

  it('forgets the names of agents that are neither listed nor in the record', () => {
    const { remember } = useAgentActivityStore.getState();
    useAgentActivityStore.getState().push([event()]);
    remember([{ wireId: DEMO_ARCHITECT, name: 'Architect' }]);
    for (let i = 0; i < 500; i++) remember([{ wireId: 0x82000000 + i, name: `task ${i}` }]);
    const { names } = useAgentActivityStore.getState();
    expect(names.get(DEMO_ARCHITECT)).toBe('Architect');
    expect(names.size).toBeLessThanOrEqual(2);
  });

  it('never replaces a known name with the bare wire id', () => {
    const { remember } = useAgentActivityStore.getState();
    useAgentActivityStore.getState().push([event({ sourceAgentId: 0x82000005 })]);
    remember([{ wireId: 0x82000005, name: 'Indexer' }]);
    remember([{ wireId: 0x82000005, name: 'agent 0x82000005' }]);
    expect(useAgentActivityStore.getState().names.get(0x82000005)).toBe('Indexer');
  });

  it('clears names with the record', () => {
    useAgentActivityStore.getState().push([event()]);
    useAgentActivityStore.getState().remember([{ wireId: DEMO_ARCHITECT, name: 'Architect' }]);
    useAgentActivityStore.getState().clear();
    expect(useAgentActivityStore.getState().names.size).toBe(0);
  });
});
