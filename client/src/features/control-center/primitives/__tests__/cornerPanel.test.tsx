import React from 'react';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: h.get } }));

vi.mock('../../kpi/kpiSummary', async (original) => ({ ...await original<object>(), normaliseKpiSummary: vi.fn(() => []) }));
import { normaliseKpiSummary } from '../../kpi/kpiSummary';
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

  it('closing one leaves the other of its side open', () => {
    const Closer = () => { const { setOpen } = useCornerPanel('left', 'a'); return <button onClick={() => setOpen(false)}>close a</button>; };
    render(<><Chip side="left" id="b" /><Closer /></>);
    press('b');
    press('close a');
    expect(open()).toEqual(['b']);
  });

  it('is pinned to its edge, and beside what is open there', () => {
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
    expect(left.style.left).toBe('var(--cc-edge)');
    act(() => useControlCenterUI.setState({ openPanel: true, panelWidth: 412 }));
    expect(left.style.left).toContain('412px');
    // Never out of a narrow window.
    for (const edge of [left.style.left, right.style.right]) expect(edge).toMatch(/^min\(.*100vw - var\(--cc-corner-panel-width\)/);
    act(() => useControlCenterUI.setState({ openPanel: false }));
  });
});

describe('the KPIs without an answer', () => {
  it('says that they could not be loaded', async () => {
    h.get.mockRejectedValue(new Error('404'));
    render(<KpiPanel />);
    fireEvent.click(screen.getByTestId('kpi-indicator'));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('could not be loaded'));
  });

  it('says that older figures are out of date', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      h.get.mockResolvedValueOnce({ kpis: [] }).mockRejectedValue(new Error('down'));
      vi.mocked(normaliseKpiSummary).mockReturnValue([{ kpi: 'mesh_velocity', label: 'Mesh', computed: false, awaitingText: 'awaiting', source: 's' } as never]);
      render(<KpiPanel />);
      fireEvent.click(screen.getByTestId('kpi-indicator'));
      await screen.findByTestId('kpi-tile');
      expect(screen.queryByRole('status')).toBeNull();
      await act(async () => { await vi.advanceTimersByTimeAsync(61_000); });
      expect(screen.getByRole('status').textContent).toContain('Not up to date');
      expect(screen.getByTestId('kpi-tile')).toBeTruthy();
    } finally { vi.useRealTimers(); }
  });
});
