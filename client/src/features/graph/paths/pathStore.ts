/**
 * What the user asked about distance: "colour by distance from here" and "find a path
 * from here". It is this user's own view: nothing is sent or stored.
 *
 * useNodePaths keeps the answers in step with the graph and the selection; the node
 * panel (PathControls) and the renderers read them.
 */
import * as THREE from 'three';
import { create } from 'zustand';
import type { NodeConnection } from '../utils/graphIndex';
import { rampColor } from '../state/analyticColours';

export interface NodeDistances {
  sourceId: string;
  sourceLabel: string;
  /** Links from the source; a node nothing joins to it is absent. */
  hops: ReadonlyMap<string, number>;
  /** Nodes at each number of links, from 0. */
  counts: readonly number[];
  /** Nodes no chain of links reaches. */
  unreachable: number;
}

export interface NodePath {
  fromId: string;
  fromLabel: string;
  toId: string;
  /** The links walked, in order; null when nothing joins the two nodes. */
  links: readonly NodeConnection[] | null;
}

/** The nodes along the path, both ends included; null when nothing joins them. */
export const pathNodeIds = (p: NodePath): string[] | null => (p.links ? [p.fromId, ...p.links.map((l) => l.id)] : null);

interface PathState {
  distanceFrom: string | null;
  pathFrom: string | null;
  /** Null while nothing is selected, so the picture never shows colours nobody explains. */
  distances: NodeDistances | null;
  path: NodePath | null;
}

export const usePathStore = create<PathState>()(() => ({ distanceFrom: null, pathFrom: null, distances: null, path: null }));

export const showDistancesFrom = (id: string | null) => usePathStore.setState({ distanceFrom: id });
export const startPathFrom = (id: string | null) => usePathStore.setState({ pathFrom: id });

export const SOURCE_COLOUR = '#00FFFF';
export const UNREACHABLE_COLOUR = '#666666';

/** Near is bright, far is dark; a node with no way to the source is grey. */
export function distanceColour(d: Pick<NodeDistances, 'hops' | 'counts'>, id: string, out: THREE.Color): THREE.Color {
  const h = d.hops.get(id);
  return h === undefined ? out.set(UNREACHABLE_COLOUR) : hopColour(h, d.counts.length - 1, out);
}

export function hopColour(hops: number, furthest: number, out: THREE.Color): THREE.Color {
  if (hops === 0) return out.set(SOURCE_COLOUR);
  return rampColor(furthest <= 1 ? 1 : 1 - (hops - 1) / (furthest - 1), out);
}

/** "1 link", "3 links". */
export const linkWords = (n: number) => `${n} ${n === 1 ? 'link' : 'links'}`;
