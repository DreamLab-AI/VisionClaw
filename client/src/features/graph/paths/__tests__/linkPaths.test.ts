/** Distance is counted in links, whatever their weight or direction. */
import { describe, it, expect } from 'vitest';
import type { GraphData, Node } from '../../managers/graphDataManager';
import { buildEdgesByNode, buildNodeById, type GraphIndex } from '../../utils/graphIndex';
import { linkDistances, shortestPath } from '../linkPaths';

type Link = [from: number, to: number, relation?: string, provenance?: string, weight?: number];
export function graphOf(ids: number[], links: Link[]): GraphIndex {
  const nodes = ids.map((id) => ({ id: String(id), label: `N${id}` })) as unknown as Node[];
  // Numeric ends, as the server sends them.
  const edges = links.map(([source, target, edgeType, provenance, weight = 1], i) =>
    ({ id: `e${i}`, source, target, edgeType, provenance, weight })) as unknown as GraphData['edges'];
  return { nodeById: buildNodeById(nodes), edgesByNode: buildEdgesByNode(edges) };
}
const walk = (g: GraphIndex, a: number, b: number) => shortestPath(g, String(a), String(b))?.map((l) => l.id);

describe('linkDistances', () => {
  it('counts links both ways, leaves out what nothing joins, and ignores weight', () => {
    const g = graphOf([1, 2, 3, 4, 5], [[2, 1, 'a', 'asserted', 50], [2, 3, 'a', 'asserted', 0.01], [3, 3]]);
    expect([...linkDistances(g, '1')!]).toEqual([['1', 0], ['2', 1], ['3', 2]]);
  });
  it('is null for a node that is not there, and skips edges to missing nodes', () => {
    const g = graphOf([1, 2], [[1, 9], [9, 2]]);
    expect(linkDistances(g, '9')).toBeNull();
    expect([...linkDistances(g, '1')!.keys()]).toEqual(['1']);
    expect(shortestPath(g, '1', '2')).toBeNull();
  });
});

describe('shortestPath', () => {
  it('takes the fewest links even when a longer way is lighter', () => {
    const g = graphOf([1, 2, 3, 4], [[1, 2, 'a', 'asserted', 0.1], [2, 3, 'a', 'asserted', 0.1], [3, 4, 'a', 'asserted', 0.1], [1, 4, 'a', 'asserted', 99]]);
    expect(walk(g, 1, 4)).toEqual(['4']);
  });
  it('goes round a hub when another way is as short, whichever is listed first', () => {
    const spokes: Link[] = [11, 12, 13, 14].map((s) => [2, s]);
    for (const order of [[2, 3], [3, 2]]) {
      const g = graphOf([1, 2, 3, 4, 11, 12, 13, 14], [...order.flatMap((m): Link[] => [[1, m], [m, 4]]), ...spokes]);
      expect(walk(g, 1, 4)).toEqual(['3', '4']);
    }
  });
  it('names each link by its best record and keeps its direction', () => {
    const g = graphOf([1, 2, 3], [[1, 2], [1, 2, 'relatedTo', 'derived'], [1, 2, 'partOf', 'asserted'], [3, 2, 'uses', 'inferred']]);
    expect(shortestPath(g, '1', '3')).toEqual([
      { id: '2', label: 'N2', relation: 'partOf', direction: 'outgoing', provenance: 'asserted' },
      { id: '3', label: 'N3', relation: 'uses', direction: 'incoming', provenance: 'inferred' },
    ]);
  });
  it('is empty from a node to itself', () => expect(walk(graphOf([1], []), 1, 1)).toEqual([]));

  it('agrees with a plain search on random graphs', () => {
    let seed = 7;
    const rnd = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    for (let round = 0; round < 30; round++) {
      const ids = Array.from({ length: 40 }, (_, i) => i);
      const g = graphOf(ids, Array.from({ length: 55 }, (): Link => [rnd(40), rnd(40)]));
      const d = linkDistances(g, '0')!;
      for (const id of ids) {
        const p = shortestPath(g, '0', String(id));
        expect(p?.length).toBe(d.get(String(id)));
        let at = '0';
        for (const l of p ?? []) { expect((g.edgesByNode.get(at) ?? []).some((e) => [String(e.source), String(e.target)].includes(l.id))).toBe(true); at = l.id; }
      }
    }
  });
});
