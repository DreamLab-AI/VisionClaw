import React from 'react';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: h.get } }));

import { CornerPanel, useCornerPanel } from '../CornerPanel';
import { useControlCenterUI, type CornerSide } from '../../state/useControlCenterUI';
import { KpiPanel } from '../../kpi/KpiPanel';

const Chip: React.FC<{ side: CornerSide; id: string }> = ({ side, id }) => {
  const { open, toggle, offer } = useCornerPanel(side, id);
  return (
    <>
      <button onClick={toggle}>{id}</button>
      <button onClick={offer}>offer {id}</button>
      {open && <CornerPanel side={side} aria-label={id}>body</CornerPanel>}
    </>
  );
};
const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const open = () => screen.queryAllByRole('region').map((r) => r.getAttribute('aria-label'));

beforeEach(() => {
  h.get.mockReset();
  useControlCenterUI.setState({ cornerPanel: { left: null, right: null }, drawerTab: null });
});

describe('the panels of the corner chips', () => {
  it('has one open per side, and a panel that opens by itself takes nobody\'s place', () => {
    render(<><Chip side="left" id="a" /><Chip side="left" id="b" /><Chip side="right" id="c" /></>);
    press('a');
    press('c');
    expect(open()).toEqual(['a', 'c']);
    press('b');
    expect(open()).toEqual(['b', 'c']);
    press('offer a');
    expect(open()).toEqual(['b', 'c']);
    press('b');
    press('offer a');
    expect(open()).toEqual(['a', 'c']);
  });

  it('gives its place back when its chip goes', () => {
    const { unmount } = render(<Chip side="right" id="c" />);
    press('c');
    expect(useControlCenterUI.getState().cornerPanel.right).toBe('c');
    unmount();
    expect(useControlCenterUI.getState().cornerPanel.right).toBeNull();
  });

  it('is pinned to its edge, and beside the drawer at the right only', () => {
    render(<><Chip side="left" id="a" /><Chip side="right" id="c" /></>);
    press('a');
    press('c');
    const [left, right] = screen.getAllByRole('region');
    expect([left.style.position, right.style.position]).toEqual(['fixed', 'fixed']);
    expect(left.className).toContain('cc-corner-panel');
    expect(right.hasAttribute('data-scene-occluder')).toBe(true);
    expect(right.style.right).not.toContain('drawer');
    act(() => useControlCenterUI.setState({ drawerTab: 'explore' }));
    expect(right.style.right).toContain('--cc-drawer-width');
    expect(left.style.left).not.toContain('drawer');
  });
});

describe('the KPIs without an answer', () => {
  it('says that they could not be loaded', async () => {
    h.get.mockRejectedValue(new Error('404'));
    render(<KpiPanel />);
    fireEvent.click(screen.getByTestId('kpi-indicator'));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('could not be loaded'));
  });
});
