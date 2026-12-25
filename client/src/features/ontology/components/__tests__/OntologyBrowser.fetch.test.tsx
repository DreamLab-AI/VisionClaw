import React from 'react';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

const get = vi.hoisted(() => vi.fn());
vi.mock('../../../../services/api/UnifiedApiClient', async (original) => {
  const real = await original<typeof import('../../../../services/api/UnifiedApiClient')>();
  Object.assign(real.unifiedApiClient, { get });
  return real;
});

import { OntologyBrowser } from '../OntologyBrowser';
import { useOntologyContributionStore } from '../../hooks/useOntologyStore';

/** Both lists, once. */
const ONCE = 2;
const settle = () => act(async () => { await new Promise((done) => setTimeout(done, 50)); });
const show = async () => { render(<OntologyBrowser />); await settle(); };

describe('the ontology browser asks for the ontology', () => {
  beforeEach(() => {
    get.mockReset();
    useOntologyContributionStore.getState().reset();
  });
  afterEach(cleanup);

  it('once, also when it is empty', async () => {
    get.mockResolvedValue({ data: { success: true, data: [] } });
    await show();
    expect(get).toHaveBeenCalledTimes(ONCE);
  });

  it('once, also when that fails, and again when told to', async () => {
    get.mockRejectedValue(new Error('graph_loading'));
    await show();
    expect(get).toHaveBeenCalledTimes(ONCE);
    expect(screen.getByText('graph_loading')).toBeTruthy();

    get.mockResolvedValue({ data: { success: true, data: [] } });
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    await settle();
    expect(get).toHaveBeenCalledTimes(2 * ONCE);
    expect(screen.queryByText('graph_loading')).toBeNull();
  });

  it.each(['empty', 'failed'])('once more when opened again after it was %s, and not when it has classes', async (first) => {
    if (first === 'empty') get.mockResolvedValue({ data: { success: true, data: [] } });
    else get.mockRejectedValue(new Error('graph_loading'));
    await show();
    cleanup();

    get.mockResolvedValue({ data: { success: true, data: [{ iri: 'urn:t:A', label: 'A' }] } });
    await show();
    expect(get).toHaveBeenCalledTimes(2 * ONCE);
    expect(useOntologyContributionStore.getState()).toMatchObject({ error: null, classes: [{ iri: 'urn:t:A' }] });
    cleanup();

    await show();
    expect(get).toHaveBeenCalledTimes(2 * ONCE);
  });
});
