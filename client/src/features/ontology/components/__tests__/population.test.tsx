import React from 'react';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

const manager = vi.hoisted(() => {
  let filter: string | null = null;
  return {
    setGraphTypeFilter: vi.fn((f: string | null) => { filter = f; }),
    getGraphTypeFilter: () => filter,
    fetchInitialData: vi.fn(async () => ({ nodes: [], edges: [] })),
  };
});
vi.mock('../../../graph/managers/graphDataManager', () => ({ graphDataManager: manager }));

import { OntologyExplorationControls } from '../OntologyExplorationControls';
import { PopulationChip } from '../PopulationChip';
import { usePopulationStore } from '../../store/usePopulationStore';
import { useOntologyContributionStore } from '../../hooks/useOntologyStore';

const IRI = 'http://example.org/onto#C042';
const controls = <OntologyExplorationControls showClassTree onShowClassTreeChange={() => {}} />;
const click = (name: string) => act(async () => { fireEvent.click(screen.getByRole('button', { name })); });

beforeEach(() => {
  manager.fetchInitialData.mockReset().mockResolvedValue({ nodes: [], edges: [] });
  manager.setGraphTypeFilter(null);
  usePopulationStore.setState({ population: 'all', loading: false, error: null });
  useOntologyContributionStore.setState({ classes: [{ iri: IRI, label: 'Autonomous Agent' }], selectedNode: IRI });
});
afterEach(cleanup);

describe('population filter', () => {
  it('stays visible outside the tab, and "Show all" there loads everything again', async () => {
    const tab = render(controls);
    render(<PopulationChip />);
    expect(screen.queryByTestId('population-chip')).toBeNull();
    await click('Knowledge');
    tab.unmount();
    expect(screen.getByTestId('population-chip')).toHaveTextContent('Knowledge nodes only');
    await click('Show all');
    expect(manager.setGraphTypeFilter).toHaveBeenLastCalledWith('all');
    expect(screen.queryByTestId('population-chip')).toBeNull();
  });

  it('a control mounted later shows the active population', async () => {
    await usePopulationStore.getState().setPopulation('ontology');
    render(controls);
    expect(screen.getByRole('button', { name: 'Ontology' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('a failed load keeps the old population and says so', async () => {
    manager.fetchInitialData.mockRejectedValue(new Error('offline'));
    render(controls);
    await click('Agent');
    expect(manager.getGraphTypeFilter()).toBe('all');
    expect(screen.getByRole('alert')).toHaveTextContent('Could not load Agent');
    expect(screen.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'true');
  });
});

describe('selected class', () => {
  it('is named by its label, and focused by it', () => {
    const queries: unknown[] = [];
    const onSearch = (e: Event) => queries.push((e as CustomEvent).detail.query);
    window.addEventListener('visionclaw:search', onSearch);
    render(controls);
    expect(screen.getByText('Autonomous Agent')).toHaveAttribute('title', IRI);
    expect(screen.queryByText(IRI)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Focus' }));
    window.removeEventListener('visionclaw:search', onSearch);
    expect(queries).toEqual(['Autonomous Agent']);
  });

  it('falls back to the end of the IRI for a class that is not loaded', () => {
    useOntologyContributionStore.setState({ classes: [] });
    render(controls);
    expect(screen.getByText('C042')).toBeInTheDocument();
  });
});
