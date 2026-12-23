import React from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Toaster } from '../../../features/design-system/components/Toast';
import { useSettingsStore } from '../../settingsStore';
import { offerSharedFilter } from '../sharedFilterOffer';

const mine = { enabled: false, qualityThreshold: 0.4, filterMode: 'or' };
const theirs = { ...mine, enabled: true, qualityThreshold: 0.9 };
const TITLE = 'A colleague changed the shared filter';
const current = () => useSettingsStore.getState().settings?.nodeFilter;

const before = useSettingsStore.getState().settings;
beforeEach(() => {
  useSettingsStore.setState({ settings: { ...before, nodeFilter: mine } as never });
  render(<Toaster />);
});
afterEach(() => {
  cleanup();
  useSettingsStore.setState({ settings: before });
});

describe("a colleague's filter change", () => {
  it('leaves this view alone until Apply is pressed', async () => {
    act(() => offerSharedFilter(theirs));
    expect(await screen.findByText(TITLE)).toBeInTheDocument();
    expect(current()).toEqual(mine);

    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(current()).toEqual(theirs);
  });

  it('offers only the newest change', async () => {
    act(() => offerSharedFilter(theirs));
    act(() => offerSharedFilter({ ...theirs, qualityThreshold: 0.7 }));
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Apply' })).toHaveLength(1));
    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(current()).toMatchObject({ qualityThreshold: 0.7 });
  });

  it('says nothing when it matches this view, and withdraws an older offer', async () => {
    act(() => offerSharedFilter(theirs));
    act(() => offerSharedFilter({ ...mine }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Apply' })).toBeNull());
    expect(current()).toEqual(mine);
  });

  it('is taken at once when no filter is loaded here yet', () => {
    useSettingsStore.setState({ settings: { ...before, nodeFilter: undefined } as never });
    act(() => offerSharedFilter(theirs));
    expect(current()).toEqual(theirs);
  });
});
