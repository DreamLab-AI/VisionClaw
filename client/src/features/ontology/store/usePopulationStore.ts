/**
 * Which population of the graph is loaded (all, knowledge, ontology or agent).
 *
 * The filter itself lives in graphDataManager and is applied by the server. This
 * store makes it subscribable, so every control and the "Show all" chip agree, and
 * the filter stays visible after the Ontology tab is closed.
 */
import { create } from 'zustand';
import { sessionEpoch } from '../../../services/session';
import { graphDataManager } from '../../graph/managers/graphDataManager';
import type { GraphTypeFilter } from '../../graph/managers/dataManager/restClient';
import { createLogger } from '../../../utils/loggerConfig';

const logger = createLogger('usePopulationStore');

export type Population = Exclude<GraphTypeFilter, null>;

export const POPULATION_LABELS: Record<Population, string> = {
  all: 'All',
  knowledge: 'Knowledge',
  ontology: 'Ontology',
  agent: 'Agent',
};

interface PopulationState {
  population: Population;
  loading: boolean;
  error: string | null;
  /** Load one population. Resolves false, with the old one kept, when the load fails. */
  setPopulation: (population: Population) => Promise<boolean>;
}

export const usePopulationStore = create<PopulationState>((set, get) => ({
  population: graphDataManager.getGraphTypeFilter() ?? 'all',
  loading: false,
  error: null,

  setPopulation: async (population) => {
    if (get().loading) return false;
    const previous = get().population;
    // The next person starts with the whole graph, however this load ends.
    const epoch = sessionEpoch();
    set({ loading: true, error: null });
    graphDataManager.setGraphTypeFilter(population);
    try {
      await graphDataManager.fetchInitialData();
      if (epoch !== sessionEpoch()) return false;
      set({ population, loading: false });
      return true;
    } catch (err) {
      if (epoch !== sessionEpoch()) return false;
      // The graph on screen is still the previous one, so the filter must be too.
      graphDataManager.setGraphTypeFilter(previous);
      logger.warn('Population load failed:', err);
      set({ loading: false, error: `Could not load ${POPULATION_LABELS[population]}. The graph is unchanged.` });
      return false;
    }
  },
}));
