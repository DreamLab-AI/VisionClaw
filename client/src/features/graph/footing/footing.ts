/**
 * "What does this rest on?" (ADR-2283): the pages a page is recorded to need, and up to three it may
 * need as well, worked out from the links of the graph held here. No model, no request, nothing stored.
 *
 * A page may also need what its neighbours, and the pages that share most neighbours with it, need.
 * The numbers were fixed by the offline test the record describes; change them only with a new test.
 */
import type { GraphIndex } from '../utils/graphIndex';

/** Pages with most neighbours in common that are asked. */
const ALIKE = 20;
/** What a neighbour's need counts, next to 1 for the page most alike. */
const NEIGHBOUR = 0.3;
/** Keeps pages few others need from winning by that alone. */
const CALM = 5;
/** What being needed by many counts. */
const POPULAR = 0.3;
export const SUGGESTIONS = 3;
const REASONS = 3;

/** `requires` and `depends-on`. The edge type will not do: "dependency" also covers `enables`, which points the other way. */
const NEEDS = /[#/](requires|dependsOn)$/;
/** Types under which a need travels when the exact relation is missing. */
const UNCLEAR = new Set(['dependency', 'requires', 'depends_on', 'dependsOn']);
/** Links the import or the reasoner made say nothing an author said. */
const MADE = new Set(['co_citation', 'domain_member', 'inferred', 'namespace', 'chain_payment']);

export interface Suggestion {
  id: string;
  /** Pages like this one, or next to it, that need it: the reason to show. */
  because: string[];
}
export interface Footing {
  known: string[];
  suggested: Suggestion[];
  /** 'no': there are links that may be needs, and none says so. 'partly': some links of this page do not. */
  told: 'yes' | 'partly' | 'no';
}

interface Links {
  /** Pages joined to a page by any authored link, either way. */
  near: Map<string, Set<string>>;
  /** Pages a page is recorded to need. */
  needs: Map<string, Set<string>>;
  /** How many pages need a page. */
  neededBy: Map<string, number>;
  popularTop: number;
  /** Whether any link says its exact relation: a graph sent over the socket comes without. */
  told: boolean;
  /** Per page, the ends of its "dependency" links that nothing says are needs or not. */
  unclear: Map<string, Set<string>>;
}

const prepared = new WeakMap<GraphIndex['edgesByNode'], Links>();
const NONE: ReadonlySet<string> = new Set();

function linksOf(index: GraphIndex): Links {
  const held = prepared.get(index.edgesByNode);
  if (held) return held;
  const near = new Map<string, Set<string>>();
  const needs = new Map<string, Set<string>>();
  const neededBy = new Map<string, number>();
  const unclear = new Map<string, Set<string>>();
  /** "source target" of the links that say their relation: an expansion can add the same link again without. */
  const said = new Set<string>();
  let told = false;
  const add = (to: Map<string, Set<string>>, a: string, b: string) => {
    const s = to.get(a);
    if (s) s.add(b); else to.set(a, new Set([b]));
  };
  for (const [id, edges] of index.edgesByNode) {
    for (const e of edges) {
      const source = String(e.source);
      if (source !== id) continue;
      const target = String(e.target);
      const { owlPropertyIri, provenance } = e as { owlPropertyIri?: unknown; provenance?: unknown };
      if (target === source || provenance === 'derived' || provenance === 'inferred' || MADE.has(e.edgeType ?? '')) continue;
      if (!index.nodeById.has(source) || !index.nodeById.has(target)) continue;
      add(near, source, target);
      add(near, target, source);
      if (typeof owlPropertyIri === 'string' && owlPropertyIri) {
        told = true;
        said.add(`${source} ${target}`);
        if (NEEDS.test(owlPropertyIri)) add(needs, source, target);
      } else if (UNCLEAR.has(e.edgeType ?? '')) add(unclear, source, target);
    }
  }
  for (const all of needs.values()) for (const id of all) neededBy.set(id, (neededBy.get(id) ?? 0) + 1);
  for (const [source, targets] of unclear) {
    for (const target of targets) if (said.has(`${source} ${target}`)) targets.delete(target);
    if (targets.size === 0) unclear.delete(source);
  }
  const links = { near, needs, neededBy, popularTop: topMean([...neededBy.values()].map(Math.log1p)), told, unclear };
  prepared.set(index.edgesByNode, links);
  return links;
}

/** Mean of the ten largest: puts the parts of the score on one scale. */
function topMean(values: Iterable<number>): number {
  const ten = [...values].sort((a, b) => b - a).slice(0, 10);
  return ten.reduce((a, b) => a + b, 0) / 10 + 1e-9;
}

/** What `id` rests on, or null when it is not in the graph. */
export function footingOf(index: GraphIndex, id: string): Footing | null {
  if (!index.nodeById.has(id)) return null;
  const { near, needs, neededBy, popularTop, told, unclear } = linksOf(index);
  if (!told && unclear.size > 0 && near.has(id)) return { known: [], suggested: [], told: 'no' };
  const mine = near.get(id) ?? NONE;
  const known = [...(needs.get(id) ?? NONE)];

  // Neighbours in common; a neighbour with few links says more than a hub.
  const shared = new Map<string, number>();
  for (const a of mine) {
    const theirs = near.get(a) ?? NONE;
    const weight = 1 / Math.log(2 + theirs.size);
    for (const b of theirs) shared.set(b, (shared.get(b) ?? 0) + weight);
  }
  const alike = new Map([...shared].filter(([b]) => b !== id).map(([b, s]) => [b, s / Math.sqrt(1 + (near.get(b)?.size ?? 0))] as const));
  const most = [...alike].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).slice(0, ALIKE);
  const best = most[0]?.[1] || 1;

  const votes = new Map<string, number>();
  const witnesses = new Map<string, Set<string>>();
  const vote = (from: string, weight: number) => {
    for (const b of needs.get(from) ?? NONE) {
      votes.set(b, (votes.get(b) ?? 0) + weight);
      const w = witnesses.get(b);
      if (w) w.add(from); else witnesses.set(b, new Set([from]));
    }
  };
  for (const [a, s] of most) vote(a, s / best);
  for (const a of mine) vote(a, NEIGHBOUR);
  for (const [b, v] of votes) votes.set(b, v / Math.sqrt(CALM + (neededBy.get(b) ?? 0)));

  const voteTop = topMean(votes.values());
  const sharedTop = topMean(shared.values());
  // Only what some page near this one needs: a suggestion without a reason is not shown.
  const suggested = [...votes]
    .filter(([b]) => b !== id && !mine.has(b))
    .map(([b, v]) => ({ b, score: v / voteTop + (shared.get(b) ?? 0) / sharedTop + POPULAR * (Math.log1p(neededBy.get(b) ?? 0) / popularTop) }))
    .sort((x, y) => y.score - x.score || (x.b < y.b ? -1 : 1))
    .slice(0, SUGGESTIONS)
    .map(({ b }) => ({ id: b, because: [...witnesses.get(b)!].filter((w) => w !== id).sort((x, y) => (alike.get(y) ?? 0) - (alike.get(x) ?? 0) || (x < y ? -1 : 1)).slice(0, REASONS) }));
  return { known, suggested, told: unclear.has(id) ? 'partly' : 'yes' };
}
