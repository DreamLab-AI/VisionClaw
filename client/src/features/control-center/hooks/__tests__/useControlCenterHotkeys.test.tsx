/**
 * useControlCenterHotkeys — Escape scoping (defect-2).
 *
 * Pressing Escape while a Radix Select dropdown (a popper-positioned overlay) is
 * open must dismiss only the dropdown, not the whole SettingsPanel. The hook now
 * bails out of its close-panel branch when a [data-radix-popper-content-wrapper]
 * or [role="listbox"] is mounted, leaving Escape for Radix's own handler.
 */

import React from 'react';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { render, fireEvent, cleanup, act } from '@testing-library/react';
import { useControlCenterHotkeys } from '../useControlCenterHotkeys';
import { useControlCenterUI } from '../../state/useControlCenterUI';

const Harness: React.FC = () => {
  useControlCenterHotkeys();
  return null;
};

beforeEach(() => {
  useControlCenterUI.setState({ openPanel: true, activeGroup: 'quality' });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  document.body.innerHTML = '';
});

describe('Escape scoping with an open popover (defect-2)', () => {
  it('does NOT close the panel when a Radix popper wrapper is open', () => {
    render(<Harness />);
    const popper = document.createElement('div');
    popper.setAttribute('data-radix-popper-content-wrapper', '');
    document.body.appendChild(popper);

    act(() => {
      fireEvent.keyDown(window, { key: 'Escape' });
    });

    expect(useControlCenterUI.getState().openPanel).toBe(true);
  });

  it('does NOT close the panel when a role="listbox" is open', () => {
    render(<Harness />);
    const listbox = document.createElement('div');
    listbox.setAttribute('role', 'listbox');
    document.body.appendChild(listbox);

    act(() => {
      fireEvent.keyDown(window, { key: 'Escape' });
    });

    expect(useControlCenterUI.getState().openPanel).toBe(true);
  });

  it('DOES close the panel on Escape when no popover is open', () => {
    render(<Harness />);

    act(() => {
      fireEvent.keyDown(window, { key: 'Escape' });
    });

    expect(useControlCenterUI.getState().openPanel).toBe(false);
  });
});

describe('Escape in a corner panel', () => {
  const Corner = () => (
    <div data-corner-item="governance">
      <div className="cc-corner-panel"><button aria-expanded={false}>A case</button><textarea aria-label="Reason" /></div>
      <button aria-expanded>Governance</button>
    </div>
  );
  beforeEach(() => useControlCenterUI.setState({ openPanel: true, cornerPanel: { left: 'governance', right: 'kpi' } }));
  afterEach(() => useControlCenterUI.setState({ openPanel: false, cornerPanel: { left: null, right: null } }));

  it('closes that panel only, and gives the focus back to its chip', () => {
    const { getByText, getByLabelText } = render(<><Harness /><Corner /></>);
    act(() => { fireEvent.keyDown(getByLabelText('Reason'), { key: 'Escape' }); });
    expect(useControlCenterUI.getState().cornerPanel).toEqual({ left: null, right: 'kpi' });
    expect(useControlCenterUI.getState().openPanel).toBe(true);
    expect(document.activeElement).toBe(getByText('Governance'));
  });

  it('leaves an open list in the panel its Escape, and nobody else hears an Escape that closed a panel', () => {
    const heard = vi.fn();
    window.addEventListener('keydown', heard);
    const { getByLabelText } = render(<><Harness /><Corner /></>);
    const list = document.body.appendChild(document.createElement('div'));
    list.setAttribute('role', 'listbox');
    act(() => { fireEvent.keyDown(getByLabelText('Reason'), { key: 'Escape' }); });
    expect(useControlCenterUI.getState().cornerPanel.left).toBe('governance');
    expect(heard).toHaveBeenCalledTimes(1);
    list.remove();
    const below = vi.fn();
    document.body.addEventListener('keydown', below);
    act(() => { fireEvent.keyDown(getByLabelText('Reason'), { key: 'Escape' }); });
    expect(useControlCenterUI.getState().cornerPanel.left).toBeNull();
    expect(below).not.toHaveBeenCalled();
    window.removeEventListener('keydown', heard);
    document.body.removeEventListener('keydown', below);
  });

  it('leaves corner panels alone when the focus is elsewhere', () => {
    render(<Harness />);
    act(() => { fireEvent.keyDown(window, { key: 'Escape' }); });
    expect(useControlCenterUI.getState().cornerPanel.left).toBe('governance');
    expect(useControlCenterUI.getState().openPanel).toBe(false);
  });
});
