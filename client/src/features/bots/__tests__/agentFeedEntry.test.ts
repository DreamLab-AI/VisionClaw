import { describe, it, expect } from 'vitest';
import { toFeedEntry } from '../agentFeedEntry';
import { AgentActionType, type AgentActionEvent } from '../../../services/binaryProtocol/frameTypes';

const entry = (event: Partial<AgentActionEvent>) => toFeedEntry(
  { sourceAgentId: 1, targetNodeId: 2, actionType: AgentActionType.Query, timestamp: 1000, durationMs: 0, ...event }, 0, 5000);
const bytes = (text: string) => new TextEncoder().encode(text);

describe('a line of the agent activity record', () => {
  it('names the action and leaves out a duration of zero', () => {
    expect(entry({ actionType: AgentActionType.Create })).toMatchObject({ actionTypeName: 'Create', durationMs: undefined, ts: 5000 });
  });

  it('reads intent and verification from a JSON payload, and a bare string as the intent', () => {
    const said = JSON.stringify({ intent: 'refactor auth module', verification: 'tests green' });
    expect(entry({ payload: bytes(said) })).toMatchObject({ intent: 'refactor auth module', verification: 'tests green' });
    expect(entry({ payload: bytes('gathering context') })).toMatchObject({ intent: 'gathering context', verification: undefined });
  });
});
