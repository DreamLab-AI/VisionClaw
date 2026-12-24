/** State frames (ADR-2142 / ADR-2135, real swarm agents): presence plus state, no beam, no heat, no drift credit. */
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { useAgentTargetStore } from '../agentTargetStore';
import { VIRTUAL_AGENT_TTL_MS } from '../../features/bots/virtualAgents';
import { useTransientBeamStore } from '../transientBeamStore';
import { AgentActionType, type AgentActionEvent } from '../../services/binaryProtocol/frameTypes';
import { decodeFrame } from '../../features/bots/__tests__/realAgentFrames';

const store = () => useAgentTargetStore.getState();
const enc = (o: object) => new TextEncoder().encode(JSON.stringify(o));
const stateFrame = (src: number, state: string, target = 0, name = 'agent x'): AgentActionEvent => ({
  sourceAgentId: src, targetNodeId: target, actionType: AgentActionType.Query, timestamp: 0, durationMs: 0, payload: enc({ intent: 'i', name, state }),
});
const action = (src: number, target: number): AgentActionEvent => ({
  sourceAgentId: src, targetNodeId: target, actionType: AgentActionType.Update, timestamp: 0, durationMs: 1500, payload: enc({ intent: 'edit' }),
});
const ID = 0x82000007;

beforeEach(() => { vi.useFakeTimers({ toFake: ['Date'] }); vi.setSystemTime(50_000); store().clear(); useTransientBeamStore.getState().clear(); });

describe('registry state', () => {
  it('a working state frame registers the agent with its name, and adds a target only when it names one', () => {
    store().pushActions([stateFrame(ID, 'working')]);
    expect(store().agents.get(ID)).toMatchObject({ state: 'working', name: 'agent x' });
    expect(store().targets.has(ID)).toBe(false);
    store().pushActions([stateFrame(ID, 'working', 42)]);
    expect(store().targets.get(ID)).toBe(42);
  });

  it('done is explicit, and any ordinary action clears it', () => {
    store().pushActions([stateFrame(ID, 'done', 5)]);
    expect(store().agents.get(ID)?.state).toBe('done');
    store().pushActions([action(ID, 6)]);
    expect(store().agents.get(ID)?.state).toBe('working');
  });

  it('notes when an agent last acted, which a state frame is not', () => {
    store().pushActions([action(ID, 5)], 1000);
    store().pushActions([stateFrame(ID, 'working', 5)], 2000);
    expect(store().actedAt.get(ID)).toBe(1000);
    store().retire(ID);
    expect(store().actedAt.has(ID)).toBe(false);
  });

  it('retired removes everything at once; retire(id) does the same', () => {
    store().pushActions([stateFrame(ID, 'working', 5)]);
    store().pushActions([stateFrame(ID, 'retired')]);
    for (const m of [store().agents, store().targets, store().seenAt]) expect(m.has(ID)).toBe(false);
    store().pushActions([action(ID, 5)]);
    store().retire(ID);
    for (const m of [store().agents, store().targets, store().seenAt]) expect(m.has(ID)).toBe(false);
  });

  it('the flagged and the bare form of an id are one agent', () => {
    store().pushActions([action(1003, 5), action((0x80000000 | 1003) >>> 0, 6)]);
    expect(store().seenAt.size).toBe(1);
  });

  it('entries past the presence window are pruned on the next push', () => {
    store().pushActions([action(ID, 5)]);
    vi.setSystemTime(50_000 + VIRTUAL_AGENT_TTL_MS);
    store().pushActions([action(ID + 1, 5)]);
    expect(store().seenAt.has(ID)).toBe(false);
    expect(store().seenAt.has(ID + 1)).toBe(true);
  });

  it('the real fixture frames drive it: spawn registers, done marks done, retired removes', () => {
    store().pushActions(decodeFrame('spawn'));
    const id = decodeFrame('spawn')[0].sourceAgentId;
    expect(store().agents.get(id)).toMatchObject({ state: 'working', name: 'agent task-1' });
    store().pushActions(decodeFrame('done'));
    expect(store().agents.get(id)?.state).toBe('done');
    store().pushActions(decodeFrame('retired'));
    expect(store().agents.has(id)).toBe(false);
  });
});

describe('transientBeamStore skips state frames', () => {
  it('admits ordinary actions and drops state frames in the same batch', () => {
    useTransientBeamStore.getState().pushBeams([stateFrame(ID, 'working', 9), action(ID, 9), stateFrame(ID, 'done', 9)]);
    expect(useTransientBeamStore.getState().beams).toHaveLength(1);
  });
});

describe('quiet_s: the server still names the agent, but it has done nothing for a minute or more', () => {
  const quiet = (s: unknown, state = 'working'): AgentActionEvent => ({
    ...stateFrame(ID, state, 5), payload: enc({ state, name: 'agent x', quiet_s: s }),
  });

  it('is kept with the agent, which stays present at its node; an action clears it at once', () => {
    store().pushActions([quiet(720)]);
    expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x', quietS: 720 });
    expect(store().targets.get(ID)).toBe(5);
    expect(store().seenAt.has(ID)).toBe(true);
    store().pushActions([action(ID, 6)]);
    expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x' });
  });

  it('a state frame without the key clears it too, and a finished agent is finished', () => {
    store().pushActions([quiet(720)]);
    store().pushActions([stateFrame(ID, 'working', 5)]);
    expect(store().agents.get(ID)?.quietS).toBeUndefined();
    store().pushActions([quiet(720, 'done')]);
    expect(store().agents.get(ID)).toEqual({ state: 'done', name: 'agent x' });
  });

  it('takes 0, and ignores what is not a number of seconds within a day', () => {
    store().pushActions([quiet(0)]);
    expect(store().agents.get(ID)?.quietS).toBe(0);
    store().pushActions([quiet(86_400)]);
    expect(store().agents.get(ID)?.quietS).toBe(86_400);
    for (const bad of [-1, 86_401, '720', null, true, {}]) {
      store().pushActions([quiet(bad)]);
      expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x' });
    }
    const huge = new TextEncoder().encode('{"state":"working","name":"agent x","quiet_s":1e999}');
    store().pushActions([{ ...quiet(0), payload: huge }]);
    expect(store().agents.get(ID)?.quietS).toBeUndefined();
  });

  it('makes no beam and ends the one its last action left, and only that one', () => {
    const beams = () => useTransientBeamStore.getState().beams.map(b => b.sourceAgentId);
    useTransientBeamStore.getState().pushBeams([action(ID, 5), action(0x82000008, 5)]);
    useTransientBeamStore.getState().pushBeams([stateFrame(ID, 'working', 5)]);
    expect(beams()).toEqual([ID, 0x82000008]);
    useTransientBeamStore.getState().pushBeams([quiet(60)]);
    expect(beams()).toEqual([0x82000008]);
  });
});

describe('blocked: the agent has said that it cannot go on without its user', () => {
  // As the server sends it (agent_roster_feed.rs, heard_event): no intent, no quiet_s, a duration of 0.
  const keepAlive = (more: object = { blocked: true }, state = 'working'): AgentActionEvent => ({
    ...stateFrame(ID, state, 5), payload: enc({ state, name: 'agent x', ...more }),
  });

  it('holds over every keep-alive that says so, and ends with the next action', () => {
    store().pushActions([action(ID, 5)]);
    for (let i = 0; i < 4; i++) {
      store().pushActions([keepAlive()]);
      expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x', blocked: true });
    }
    expect(store().targets.get(ID)).toBe(5);
    store().pushActions([action(ID, 6)]);
    expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x' });
  });

  it('ends with a keep-alive that no longer says so, and is never said of a finished agent', () => {
    store().pushActions([keepAlive()]);
    store().pushActions([keepAlive({})]);
    expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x' });
    store().pushActions([keepAlive({ blocked: true }, 'done')]);
    expect(store().agents.get(ID)).toEqual({ state: 'done', name: 'agent x' });
  });

  it('takes nothing but true', () => {
    for (const bad of [false, 'true', 1, null, {}, []]) {
      store().pushActions([keepAlive({ blocked: bad })]);
      expect(store().agents.get(ID)).toEqual({ state: 'working', name: 'agent x' });
    }
  });

  it('makes no beam and ends the one its last action left, and only that one', () => {
    useTransientBeamStore.getState().pushBeams([action(ID, 5), action(0x82000008, 5)]);
    useTransientBeamStore.getState().pushBeams([keepAlive()]);
    expect(useTransientBeamStore.getState().beams.map(b => b.sourceAgentId)).toEqual([0x82000008]);
  });
});
