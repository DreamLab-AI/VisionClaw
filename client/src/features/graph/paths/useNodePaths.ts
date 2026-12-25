/** Works out the asked-for distances and path whenever the graph or the selection changes. */
import { useEffect, useMemo, useRef } from 'react';
import { idOfPage, pageIdFrom, type GraphIndex } from '../utils/graphIndex';
import { linkDistances, shortestPath } from './linkPaths';
import { usePathStore, type NodeDistances, type NodePath } from './pathStore';

function distancesOf(index: GraphIndex, sourceId: string): NodeDistances | null {
  const hops = linkDistances(index, sourceId);
  if (!hops) return null;
  const counts: number[] = [];
  for (const h of hops.values()) counts[h] = (counts[h] ?? 0) + 1;
  return {
    sourceId, sourceLabel: index.nodeById.get(sourceId)?.label || sourceId,
    hops, counts, unreachable: index.nodeById.size - hops.size,
  };
}

/** The path to draw, or null when there is none. */
export function useNodePaths(index: GraphIndex, selectedNodeId: string | null): NodePath | null {
  const distanceFrom = usePathStore((s) => s.distanceFrom);
  const pathFrom = usePathStore((s) => s.pathFrom);

  const distances = useMemo(() => (distanceFrom === null ? null : distancesOf(index, distanceFrom)), [index, distanceFrom]);
  const path = useMemo<NodePath | null>(() => {
    if (pathFrom === null || selectedNodeId === null || pathFrom === selectedNodeId) return null;
    const from = index.nodeById.get(pathFrom);
    if (!from || !index.nodeById.has(selectedNodeId)) return null;
    return { fromId: pathFrom, fromLabel: from.label || pathFrom, toId: selectedNodeId, links: shortestPath(index, pathFrom, selectedNodeId) };
  }, [index, pathFrom, selectedNodeId]);

  const shown = selectedNodeId === null ? null : distances;
  useEffect(() => { usePathStore.setState({ distances: shown, path }); }, [shown, path]);
  // A start node that has left the graph is forgotten, not brought back by a later load. One whose page
  // has another number now is followed.
  const before = useRef(index);
  useEffect(() => {
    if (index.nodeById.size === 0) return;
    const nowIs = (id: string | null) => id && idOfPage(index.nodeById, id, pageIdFrom(before.current.nodeById.get(id)));
    const next = { distanceFrom: nowIs(distanceFrom), pathFrom: nowIs(pathFrom) };
    before.current = index;
    if (next.distanceFrom !== distanceFrom || next.pathFrom !== pathFrom) { usePathStore.setState(next); return; }
    if (distanceFrom !== null && !index.nodeById.has(distanceFrom)) usePathStore.setState({ distanceFrom: null });
    if (pathFrom !== null && !index.nodeById.has(pathFrom)) usePathStore.setState({ pathFrom: null });
  }, [index, distanceFrom, pathFrom]);

  return path;
}
