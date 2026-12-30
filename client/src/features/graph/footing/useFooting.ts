/** Works out what the asked-for page rests on whenever the graph changes; forgets the question when another node is chosen or the switch goes off. */
import { useEffect } from 'react';
import { pageIdFrom, type GraphIndex } from '../utils/graphIndex';
import { footingOf } from './footing';
import { useSettingsStore } from '../../../store/settingsStore';
import { askFooting, pageKey, useFootingStore, type Named, type NamedFooting } from './footingStore';

function namedFooting(index: GraphIndex, id: string): NamedFooting | null {
  const footing = footingOf(index, id);
  if (!footing) return null;
  const named = (other: string): Named => {
    const node = index.nodeById.get(other);
    const label = node?.label || other;
    return { id: other, page: pageKey(pageIdFrom(node), label), label };
  };
  return {
    told: footing.told,
    known: footing.known.map(named),
    suggested: footing.suggested.map((s) => ({ ...named(s.id), because: s.because.map((b) => named(b).label) })),
  };
}

export function useFooting(index: GraphIndex, selectedNodeId: string | null): void {
  const askedFor = useFootingStore((s) => s.askedFor);
  const offered = useSettingsStore((s) => s.settings?.provenance?.showFooting ?? false);
  useEffect(() => {
    if (askedFor === null) return;
    if (!offered || askedFor !== selectedNodeId) { askFooting(null); return; }
    useFootingStore.setState({ footing: namedFooting(index, askedFor) });
  }, [index, askedFor, selectedNodeId, offered]);
}
