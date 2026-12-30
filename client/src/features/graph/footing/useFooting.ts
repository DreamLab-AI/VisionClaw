/** Works out what the asked-for page rests on whenever the graph changes; forgets the question when another node is chosen. */
import { useEffect } from 'react';
import { pageIdFrom, type GraphIndex } from '../utils/graphIndex';
import { footingOf } from './footing';
import { askFooting, useFootingStore, type Named, type NamedFooting } from './footingStore';

function namedFooting(index: GraphIndex, id: string): NamedFooting | null {
  const footing = footingOf(index, id);
  if (!footing) return null;
  const named = (other: string): Named => {
    const node = index.nodeById.get(other);
    return { id: other, page: pageIdFrom(node) ?? other, label: node?.label || other };
  };
  return {
    known: footing.known.map(named),
    suggested: footing.suggested.map((s) => ({ ...named(s.id), because: s.because.map((b) => named(b).label) })),
  };
}

export function useFooting(index: GraphIndex, selectedNodeId: string | null): void {
  const askedFor = useFootingStore((s) => s.askedFor);
  useEffect(() => {
    if (askedFor === null) return;
    if (askedFor !== selectedNodeId) { askFooting(null); return; }
    useFootingStore.setState({ footing: namedFooting(index, askedFor) });
  }, [index, askedFor, selectedNodeId]);
}
