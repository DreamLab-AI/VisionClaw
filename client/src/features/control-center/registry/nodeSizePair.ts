/**
 * "Node size: ontology and agents" is one control over two stored numbers. Which one acts depends on
 * the graph (`nodeScaling.NodeSizes`): the control shows that one, and whoever writes one of them
 * moves the other in the same proportion, so ontology and agent nodes always grow together, on this
 * graph and on the next.
 */
import type { RegistryField } from './types';
import type { GraphVisualMode } from '../../graph/hooks/useGraphVisualState';
import { DEFAULT_NODES_SETTINGS } from '../../../api/settings/defaults';

const NODES = 'visualisation.graphs.knowledge.nodes.';
export const NODE_SIZE_PATH = `${NODES}nodeSize`;
export const LARGEST_SET_SIZE_PATH = `${NODES}largestSetSize`;

/** `field` over the number that acts; every other field is returned as it is. */
export function actingField<F extends Pick<RegistryField, 'path' | 'min' | 'max' | 'step'>>(field: F, largest: GraphVisualMode | null): F {
  if (field.path !== NODE_SIZE_PATH || (largest !== 'ontology' && largest !== 'agent')) return field;
  return { ...field, path: LARGEST_SET_SIZE_PATH, min: 0.25, max: 2.5, step: 0.125 };
}

const isSize = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v > 0;

/** `writes`, with the other number of the pair when only one of them is written. */
export function withNodeSizePair<W extends { path: string; value: unknown }>(
  writes: readonly W[], get: (path: string) => unknown,
): Array<W | { path: string; value: number }> {
  const one = writes.filter((w) => w.path === NODE_SIZE_PATH || w.path === LARGEST_SET_SIZE_PATH);
  if (one.length !== 1 || !isSize(one[0].value)) return [...writes];
  const stored = (path: string): number => {
    const v = get(path);
    if (isSize(v)) return v;
    return path === NODE_SIZE_PATH ? DEFAULT_NODES_SETTINGS.nodeSize : DEFAULT_NODES_SETTINGS.largestSetSize;
  };
  const other = one[0].path === NODE_SIZE_PATH ? LARGEST_SET_SIZE_PATH : NODE_SIZE_PATH;
  const value = Number((stored(other) * (one[0].value / stored(one[0].path))).toPrecision(9));
  return [...writes, { path: other, value }];
}
