import React from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const { fetchInitialData, population } = vi.hoisted(() => ({
  fetchInitialData: vi.fn(), population: { value: null as string | null },
}));
vi.mock('../../managers/graphDataManager', () => ({
  graphDataManager: { fetchInitialData, getGraphTypeFilter: () => population.value },
}));

import { GraphLoadOverlay } from '../GraphLoadOverlay';
import { setGraphLoadStatus } from '../../managers/graphLoadStatus';
import { useControlCenterUI } from '../../../control-center/state/useControlCenterUI';

describe('GraphLoadOverlay', () => {
  beforeEach(() => {
    fetchInitialData.mockReset().mockRejectedValue(new Error('still down'));
    population.value = null;
    act(() => setGraphLoadStatus({ phase: 'idle' }));
  });

  it('shows nothing once a graph is on screen', () => {
    const { container } = render(<GraphLoadOverlay />);
    act(() => setGraphLoadStatus({ phase: 'ready' }));
    expect(container.textContent).toBe('');
  });

  it('alerts on a failure, says why, and retries', () => {
    render(<GraphLoadOverlay />);
    act(() => setGraphLoadStatus({ phase: 'failed', reason: 'The server could not be reached.' }));
    expect(screen.getByRole('alert').textContent).toContain('The server could not be reached.');
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(fetchInitialData).toHaveBeenCalledTimes(1);
  });

  it('says the server is still loading, without calling it a failure', () => {
    render(<GraphLoadOverlay />);
    act(() => setGraphLoadStatus({ phase: 'server-loading' }));
    expect(screen.getByRole('status').textContent).toContain('still loading');
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('explains an empty graph and opens Layers', () => {
    population.value = 'ontology';
    render(<GraphLoadOverlay />);
    act(() => setGraphLoadStatus({ phase: 'empty' }));
    expect(screen.getByRole('status').textContent).toContain('ontology population');
    fireEvent.click(screen.getByRole('button', { name: 'Open Layers' }));
    expect(useControlCenterUI.getState()).toMatchObject({ openPanel: true, activeGroup: 'layers' });
  });
});
