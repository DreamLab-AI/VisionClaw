/** Who keeps a name when there are too many agents to name them all. */
import { describe, expect, it } from 'vitest';
import { chooseNamedAgents, HOLD_MS, type NamingInput } from '../namedAgents';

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

  it('holds the names of a busy crowd, silent between two actions or not, and yields at once to a blocked or selected agent', () => {
    // Everyone acts every 63 to 117 s; after 60 s without an action the server calls an agent quiet.
    let seed = 7;
    const random = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
    for (const count of [20, 50]) {
      const crowd = Array.from({ length: count }, (_, i) => i + 1);
      const actedAt = new Map<number, number>();
      const due = new Map(crowd.map(id => [id, random() * 90_000]));
      let named: Set<number> = new Set(), swaps = 0;
      const at = (now: number, over: Partial<NamingInput> = {}) => chooseNamedAgents({
        ids: crowd, actedAt, records: new Map(), now,
        agents: new Map(crowd.map(id => {
          const quietS = Math.floor((now - (actedAt.get(id) ?? now)) / 1000);
          return [id, quietS >= 60 ? { state: 'working' as const, quietS } : { state: 'working' as const }];
        })), ...over,
      }, named);
      for (let now = 0; now <= 1_200_000; now += 1000) {
        for (const id of crowd) if (due.get(id)! <= now) { actedAt.set(id, now); due.set(id, now + 63_000 + random() * 54_000); }
        const next = at(now);
        if (now > 120_000) swaps += [...next].filter(id => !named.has(id)).length;
        named = next;
      }
      expect(swaps, `${count} agents, 18 minutes`).toBe(0);
      const outside = crowd.filter(id => !named.has(id));
      const agents = new Map(crowd.map(id => [id, id === outside[0] ? { state: 'working' as const, blocked: true as const } : { state: 'working' as const }]));
      const now = at(1_200_000, { agents, selected: outside[1] });
      expect(now.has(outside[0]) && now.has(outside[1])).toBe(true);
    }
  });

  it('holds its choice while others act, and lets go of one that has stopped acting', () => {
    const actedAt = new Map(ids.map(id => [id, NOW - 1000 * id]));
    const first = chooseNamedAgents(input({ actedAt }), none);
    expect(sorted(first)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    for (let id = 9; id <= 50; id++) actedAt.set(id, NOW + id);
    expect(chooseNamedAgents(input({ actedAt, now: NOW + 100 }), first)).toEqual(first);
    actedAt.set(1, NOW + 100 - HOLD_MS);
    const later = chooseNamedAgents(input({ actedAt, now: NOW + 100 }), first);
    expect(sorted(later)).toEqual([2, 3, 4, 5, 6, 7, 8, 50]);
  });
});
