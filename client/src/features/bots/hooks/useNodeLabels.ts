/** The label of a loaded graph node by wire id, or undefined when the node is not on screen. */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { graphDataManager, type GraphData } from '../../graph/managers/graphDataManager';
import { getActualNodeId } from '../../../types/binaryProtocol';

export function useNodeLabels(): (nodeId: number) => string | undefined {
  const [data, setData] = useState<GraphData | null>(() => graphDataManager.getLastGraphData());
  useEffect(() => graphDataManager.onGraphDataChange(setData), []);
  const labels = useMemo(() => new Map((data?.nodes ?? []).map(n => [String(n.id), n.label || String(n.id)])), [data]);
  // The same raw-then-masked lookup the camera focus and the beams use.
  return useCallback((id: number) => labels.get(String(id)) ?? labels.get(String(getActualNodeId(id))), [labels]);
}
