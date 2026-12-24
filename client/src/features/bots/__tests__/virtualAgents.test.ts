import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';
import {
  VIRTUAL_AGENT_TTL_MS,
  isVirtualAgentId,
  agentHoverOffset,
  agentWireId,
  agentMarkerColour,
  virtualWireId,
  VIRTUAL_ROLES,
  livePresence,
  agentMarkerRadius,
  worldPerPxAtUnit,
  AGENT_MARKER_RADIUS,
  AGENT_MARKER_MIN_PX,
} from '../virtualAgents';

const FLAG = 0x80000000;

describe('virtual agents (ADR-2142)', () => {
  it('recognises the reserved demo ids with or without the agent flag, and nothing else', () => {
    for (const s of [0xd001, 0xd003, 0xd006, 0xd0ff]) {
      expect(isVirtualAgentId(s)).toBe(true);
      expect(isVirtualAgentId((FLAG | s) >>> 0)).toBe(true);
    }
    for (const id of [0, 1, 0xd000, 0xd100, 0x80000001, 12345]) expect(isVirtualAgentId(id)).toBe(false);
  });

  it('has the six roles, one per reserved id, in the server order', () => {
    expect(VIRTUAL_ROLES.map((r) => r.suffix)).toEqual([0xd001, 0xd002, 0xd003, 0xd004, 0xd005, 0xd006]);
    expect(VIRTUAL_ROLES.map((r) => r.label)).toEqual(['Architect', 'Analyst', 'Coder', 'Reviewer', 'Tester', 'Optimizer']);
  });

  it('hovers each agent at a stable point on a ring around its anchor, from its id hash', () => {
    const a = agentHoverOffset(0x82123456, 20, 8);
    expect(a).toEqual(agentHoverOffset(0x82123456, 20, 8));
    expect(Math.hypot(a.x, a.z)).toBeCloseTo(20, 5);
    expect(a.y).toBe(8);
    // the flag does not matter: the 26-bit id is hashed
    expect(agentHoverOffset(0x02123456, 20, 8)).toEqual(a);
  });

  it('normalises any id form to the flagged unsigned registry key', () => {
    expect(agentWireId(0xd001)).toBe(0x8000d001);
    expect(agentWireId('13')).toBe(0x8000000d);
    expect(agentWireId(0x8200_0007)).toBe(0x82000007);
    expect(agentWireId(0x0200_0007)).toBe(0x82000007);
    expect(agentWireId(0x82000007)).toBeGreaterThan(0);
  });

  it('colours: a demo role keeps its own, a known type takes the type colour, the rest a stable fallback', () => {
    expect(agentMarkerColour(virtualWireId(0xd003))).toBe(VIRTUAL_ROLES[2].colour);
    expect(agentMarkerColour(0x82000001, 'coder', () => '#123456')).toBe('#123456');
    expect(agentMarkerColour(0x82000001)).toBe(agentMarkerColour(0x82000001));
    expect(agentMarkerColour(0x82000001)).toMatch(/^#[0-9a-f]{6}$/);
  });

  it('keeps an agent present for its window after its last action and not a moment longer', () => {
    const seenAt = new Map<number, number>([[0x8000d001, 1000]]);
    expect(livePresence(0x8000d001, seenAt, 1000)).toBe(true);
    expect(livePresence(0x8000d001, seenAt, 1000 + VIRTUAL_AGENT_TTL_MS - 1)).toBe(true);
    expect(livePresence(0x8000d001, seenAt, 1000 + VIRTUAL_AGENT_TTL_MS)).toBe(false);
    expect(livePresence(0x8000d002, seenAt, 1000)).toBe(false); // never seen
  });

  // The last frame can be a whole keep-alive before the rest begins, and a rest sends none.
  // Read from the server's source, so that a longer rest there fails here.
  it('outlasts the longest silence of a resting demo agent, with room for lost frames', () => {
    const director = readFileSync(resolve(__dirname, '../../../../../src/actors/agent_demo_director.rs'), 'utf8');
    const ms = (name: string) => Number(new RegExp(`const ${name}: u64 = ([\\d_]+);`).exec(director)![1].replace(/_/g, ''));
    const silence = ms('REST_MAX_MS') + ms('KEEPALIVE_MS');
    expect(silence).toBe(31_000);
    expect(livePresence(0x8000d001, new Map([[0x8000d001, 1000]]), 1000 + silence + 1000)).toBe(true);
    expect(VIRTUAL_AGENT_TTL_MS).toBe(60_000); // the headset's, ADR-2266
  });
});

describe('marker size', () => {
  it('is its own radius near, and never under the least size on screen far away', () => {
    const perPx = worldPerPxAtUnit(50, 768);
    expect(agentMarkerRadius(100, perPx)).toBe(AGENT_MARKER_RADIUS);
    expect(agentMarkerRadius(5000, perPx) / (5000 * perPx)).toBeCloseTo(AGENT_MARKER_MIN_PX);
    expect(agentMarkerRadius(5000, worldPerPxAtUnit(undefined, 768))).toBe(AGENT_MARKER_RADIUS);
  });
});
