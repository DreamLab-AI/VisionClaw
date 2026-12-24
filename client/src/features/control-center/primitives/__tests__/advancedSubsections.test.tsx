import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { GroupSection } from '../GroupSection';
import { ADVANCED_SUBSECTIONS, isAdvancedSubsection, subsectionKey } from '../../registry/advancedSubsections';
import { GROUP_BY_ID, REGISTRY, testIdFor } from '../../registry/settingsRegistry';
import { REVEAL_EVENT, useRevealSetting } from '../../hooks/useRevealSetting';
import { useControlCenterUI } from '../../state/useControlCenterUI';
import { useSettingsStore } from '../../../../store/settingsStore';

const BOUNDS = subsectionKey('layout', 'Simulation › Bounds');
const layout = GROUP_BY_ID.layout;
const boundsFields = layout.fields.filter((f) => f.subgroup === 'Simulation › Bounds');

beforeEach(() => {
  window.localStorage.clear();
  useControlCenterUI.setState({ unfoldedSubsections: [], openPanel: false, activeGroup: null });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('advanced subsections', () => {
  it('names only subsections that exist and hold settings', () => {
    for (const [section, names] of Object.entries(ADVANCED_SUBSECTIONS)) {
      for (const name of names ?? []) {
        expect(GROUP_BY_ID[section].fields.some((f) => f.subgroup === name), `${section} › ${name}`).toBe(true);
      }
    }
  });

  it('leaves something showing in every section', () => {
    for (const section of REGISTRY) {
      expect(section.fields.some((f) => !isAdvancedSubsection(section.id, f.subgroup)), section.id).toBe(true);
    }
  });

  it('starts folded, says how many settings are inside, and unfolds on request', () => {
    render(<GroupSection group={layout} />);
    const header = screen.getByTestId(`subsection-${BOUNDS}`);
    expect(header).toHaveAttribute('aria-expanded', 'false');
    expect(header).toHaveTextContent(`${boundsFields.length} hidden`);
    expect(screen.queryByTestId(testIdFor(boundsFields[0], 'layout'))).toBeNull();

    fireEvent.click(header);
    expect(header).toHaveAttribute('aria-expanded', 'true');
    for (const f of boundsFields) expect(screen.getByTestId(testIdFor(f, 'layout'))).toBeInTheDocument();
    expect(JSON.parse(window.localStorage.getItem('controlCenter.unfoldedSubsections') ?? '[]')).toEqual([BOUNDS]);

    fireEvent.click(header);
    expect(screen.queryByTestId(testIdFor(boundsFields[0], 'layout'))).toBeNull();
  });

  it('jumping to a setting unfolds the subsection it is in', () => {
    vi.spyOn(useSettingsStore.getState(), 'ensureLoaded').mockResolvedValue(undefined);
    // The hook focuses the control a frame later, by when this test's window is gone.
    vi.spyOn(window, 'requestAnimationFrame').mockReturnValue(0);
    renderHook(() => useRevealSetting());
    act(() => {
      window.dispatchEvent(
        new CustomEvent(REVEAL_EVENT, { detail: { group: 'layout', testid: testIdFor(boundsFields[0], 'layout') } }),
      );
    });
    expect(useControlCenterUI.getState().unfoldedSubsections).toEqual([BOUNDS]);
  });
});
