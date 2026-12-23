import React from 'react';
import { usePopulationStore, POPULATION_LABELS } from '../store/usePopulationStore';

/** Shown while part of the graph is not loaded, so a filtered view is never mistaken for all of it. */
export const PopulationChip: React.FC = () => {
  const population = usePopulationStore((s) => s.population);
  const loading = usePopulationStore((s) => s.loading);
  const setPopulation = usePopulationStore((s) => s.setPopulation);
  if (population === 'all') return null;

  return (
    <div
      role="status"
      data-testid="population-chip"
      className="cc-glass flex items-center gap-2 rounded-full px-3 py-1.5 text-xs text-foreground"
    >
      <span>{POPULATION_LABELS[population]} nodes only</span>
      <button
        type="button"
        disabled={loading}
        onClick={() => void setPopulation('all')}
        className="font-medium text-primary underline underline-offset-2 rounded-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
      >
        {loading ? 'Loading…' : 'Show all'}
      </button>
    </div>
  );
};
