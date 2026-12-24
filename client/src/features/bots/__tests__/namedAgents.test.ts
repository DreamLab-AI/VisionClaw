/** Who keeps a name when there are too many agents to name them all. */
import { describe, expect, it } from 'vitest';
import { chooseNamedAgents, RECENT_ACTION_MS, type NamingInput } from '../namedAgents';

const NOW = 1_000_000;
const ids = Array.from({ length: 50 }, (_, i) => i + 1);
const input = (over: Partial<NamingInput> = {}): NamingInput => ({
  ids, agents: new Map(ids.map(id => [id, { state: 'working' as const }])), actedAt: new Map(), records: new Map(), now: NOW, ...over,
});
const none = new Set<number>();
const sorted = (s: Iterable<number>) => [...s].sort((a, b) => a - b);

describe('chooseNamedAgents', () => {
  it('names everyone while there are few', () => {
    expect(chooseNamedAgents(input({ ids: ids.slice(0, 8) }), none).size).toBe(8);
  });

  it('gives the places to the selected agent and those that acted last', () => {
    const actedAt = new Map(ids.map(id => [id, NOW - 1000 * (51 - id)]));
    expect(sorted(chooseNamedAgents(input({ actedAt, selected: 3 }), none))).toEqual([3, 44, 45, 46, 47, 48, 49, 50]);
  });

  it('puts an agent at work before a finished or a silent one, whoever acted last', () => {
    const agents = new Map(ids.map(id => [id, id > 40 ? { state: 'done' as const } : id > 8 ? { state: 'working' as const, quietS: 90 } : { state: 'working' as const }]));
    const actedAt = new Map([[50, NOW], [20, NOW]]);
    expect(sorted(chooseNamedAgents(input({ agents, actedAt }), none))).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  });

  it('gives a blocked agent a place before those that act', () => {
    const agents = new Map(ids.map(id => [id, id === 40 ? { state: 'working' as const, blocked: true as const } : { state: 'working' as const }]));
    const actedAt = new Map(ids.map(id => [id, id === 40 ? 0 : NOW]));
    expect(sorted(chooseNamedAgents(input({ agents, actedAt, selected: 50 }), new Set([1, 2, 3, 4, 5, 6, 7, 8])))).toEqual([1, 2, 3, 4, 5, 6, 40, 50]);
  });

  it('holds its choice while others act, and lets go of one that has stopped acting', () => {
    const actedAt = new Map(ids.map(id => [id, NOW - 1000 * id]));
    const first = chooseNamedAgents(input({ actedAt }), none);
    expect(sorted(first)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    for (let id = 9; id <= 50; id++) actedAt.set(id, NOW + id);
    expect(chooseNamedAgents(input({ actedAt, now: NOW + 100 }), first)).toEqual(first);
    actedAt.set(1, NOW + 100 - RECENT_ACTION_MS);
    const later = chooseNamedAgents(input({ actedAt, now: NOW + 100 }), first);
    expect(sorted(later)).toEqual([2, 3, 4, 5, 6, 7, 8, 50]);
  });
});
