/**
 * Shell smoke test (jsdom). Verifies the WP2 composition:
 *  - the dock renders at rest,
 *  - hotkey '4' opens the Layout section (ADR-2189); its 85 controls are all in the DOM once unfolded,
 *  - opening a group triggers ensureLoaded(group.loadPaths),
 *  - Esc closes the panel,
 *  - a `controlcenter:reveal` event opens the group and focuses the target control.
 *
 * Network is fully mocked: settingsApi is stubbed and the store's ensureLoaded is
 * spied to a resolved no-op, so no fetch is attempted. Exhaustive per-field DOM
 * coverage is the browser-automation phase (WP-plan task #7), not this test.
 */

import React from 'react';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { render, screen, fireEvent, waitFor, act, cleanup } from '@testing-library/react';
import { ControlCenter } from '../ControlCenter';
import { useControlCenterUI } from '../state/useControlCenterUI';
import { useSettingsStore } from '../../../store/settingsStore';
import { REGISTRY } from '../registry/settingsRegistry';
import { ADVANCED_SUBSECTIONS, isAdvancedSubsection, subsectionKey } from '../registry/advancedSubsections';
import { exploreStore } from '../../graph/explore/exploreStore';
import { exploreNodes } from '../../graph/explore/__tests__/fixtures';

// settingsApi.getSettingsByPaths is the only network surface the ensure/hydration
// path can reach; stub it so nothing hits the wire even if a spy is bypassed.
vi.mock('../../../api/settingsApi', () => ({
  settingsApi: {
    getSettingsByPaths: vi.fn(async () => ({})),
    updateSettingsByPaths: vi.fn(async () => ({})),
    getAllSettings: vi.fn(async () => ({})),
  },
}));

const LAYOUT = REGISTRY.find((g) => g.id === 'layout')!;
const LAYOUT_BASIC = LAYOUT.fields.filter((f) => !isAdvancedSubsection('layout', f.subgroup)).length;
const REPEL_K_TESTID = 'setting-visualisation.graphs.knowledge.physics.repelK';

/**
 * Count the CANONICAL field controls only. WP1's SettingSlider/NostrAuthControl
 * attach secondary testids (`…-readout`, `…-container`) that also start with
 * `setting-`; those are not fields, so exclude them to get the one-per-field
 * count (§9.1: the canonical field testid is exactly `setting-{path}`).
 */
function countSettings(): number {
  return Array.from(document.querySelectorAll<HTMLElement>('[data-testid^="setting-"]'))
    .map((el) => el.getAttribute('data-testid') ?? '')
    .filter((id) => !id.endsWith('-readout') && !id.endsWith('-container') && !id.endsWith('-scope')).length;
}

let ensureSpy: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  useControlCenterUI.setState({
    unfoldedSubsections: [],
    drawerTab: null,
    previousDrawerTab: null,
    shortcutSheetOpen: false,
    openPanel: false,
    activeGroup: null,
    dockCollapsed: false,
    echoPulseEnabled: false,
  });
  ensureSpy = vi
    .spyOn(useSettingsStore.getState(), 'ensureLoaded')
    .mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe('ControlCenter shell', () => {
  it('renders the dock at rest with no settings surfaced', () => {
    render(<ControlCenter />);
    expect(screen.getByTestId('control-center-dock')).toBeInTheDocument();
    expect(screen.getByTestId('macro-bar')).toBeInTheDocument();
    // The status surface is no longer part of ControlCenter's composition — it
    // mounts as a sibling badge in MainLayout (see StatusSurface).
    // At rest the panel body is not rendered → zero setting controls in the DOM.
    expect(countSettings()).toBe(0);
  });

  it('hotkey "4" opens Layout and renders its 85 controls, ensureLoaded fired for its paths', async () => {
    render(<ControlCenter />);

    act(() => {
      fireEvent.keyDown(window, { key: '4' });
    });

    // Advanced subsections start folded; unfolding them all shows every control.
    await waitFor(() => expect(countSettings()).toBe(LAYOUT_BASIC));
    expect(LAYOUT_BASIC).toBe(28); // the hierarchy's five more are not folded, so that its notice is seen (ADR-2272)
    act(() => {
      for (const name of ADVANCED_SUBSECTIONS.layout ?? []) {
        useControlCenterUI.getState().setSubsectionUnfolded(subsectionKey('layout', name), true);
      }
    });
    await waitFor(() => expect(countSettings()).toBe(LAYOUT.fields.length));
    expect(LAYOUT.fields.length).toBe(85); // + Rest When Settled (ADR-2169 item 16), the four repulsion factors (ADR-2272), the two ontology-constraint keys (ADR-2192)
    expect(useControlCenterUI.getState().activeGroup).toBe('layout');
    expect(ensureSpy).toHaveBeenCalledWith(LAYOUT.loadPaths);
  });

  it('Esc closes the open panel', async () => {
    render(<ControlCenter />);

    act(() => {
      fireEvent.keyDown(window, { key: '4' });
    });
    await waitFor(() => expect(countSettings()).toBe(LAYOUT_BASIC));

    act(() => {
      fireEvent.keyDown(window, { key: 'Escape' });
    });
    await waitFor(() => expect(countSettings()).toBe(0));
    expect(useControlCenterUI.getState().openPanel).toBe(false);
  });

  it('reveal event opens the target group and focuses the control', async () => {
    render(<ControlCenter />);

    act(() => {
      window.dispatchEvent(
        new CustomEvent('controlcenter:reveal', {
          detail: { group: 'layout', testid: REPEL_K_TESTID },
        }),
      );
    });

    await waitFor(() => {
      expect(document.querySelector(`[data-testid="${REPEL_K_TESTID}"]`)).not.toBeNull();
    });
    expect(ensureSpy).toHaveBeenCalledWith(LAYOUT.loadPaths);

    await waitFor(() => {
      expect(document.activeElement?.getAttribute('data-testid')).toBe(REPEL_K_TESTID);
    });
  });

  it('every advertised hotkey opens its section (ADR-2189: no dead key)', () => {
    render(<ControlCenter />);
    const advertised = Array.from(document.querySelectorAll<HTMLElement>('[data-testid^="dock-group-"]'));
    expect(advertised).toHaveLength(7);
    for (const btn of advertised) {
      const key = btn.getAttribute('aria-keyshortcuts')!;
      expect(btn.getAttribute('aria-label')).toContain(`(${key})`);
      act(() => {
        fireEvent.keyDown(window, { key });
      });
      expect(useControlCenterUI.getState().activeGroup).toBe(btn.getAttribute('data-testid')!.replace('dock-group-', ''));
    }
  });

  it('"?" opens the shortcut sheet, which lists the seven section keys', async () => {
    render(<ControlCenter />);
    act(() => {
      fireEvent.keyDown(window, { key: '?' });
    });
    const sheet = await screen.findByTestId('shortcut-sheet');
    for (const g of REGISTRY) expect(sheet.textContent).toContain(`Open ${g.label}`);
  });

  it('the palette command "show-keyboard-shortcuts" also opens the sheet', async () => {
    render(<ControlCenter />);
    act(() => {
      window.dispatchEvent(new CustomEvent('show-keyboard-shortcuts'));
    });
    expect(await screen.findByTestId('shortcut-sheet')).toBeInTheDocument();
  });

  it('"/" opens the explore panel drawer, and Esc closes it', () => {
    render(<ControlCenter />);
    act(() => {
      fireEvent.keyDown(window, { key: '/' });
    });
    expect(useControlCenterUI.getState().drawerTab).toBe('explore');
    expect(screen.getByTestId('right-drawer')).toBeVisible();
    expect(screen.getByTestId('explore-panel')).toBeInTheDocument();
    act(() => {
      fireEvent.keyDown(window, { key: 'Escape' });
    });
    expect(useControlCenterUI.getState().drawerTab).toBeNull();
  });

  it('"/" focuses the search box, also when it appears only after the graph has loaded', async () => {
    render(<ControlCenter />);
    act(() => {
      fireEvent.keyDown(window, { key: '/' });
    });
    expect(screen.queryByRole('searchbox')).toBeNull(); // no graph yet: "Waiting for the graph to load…"
    const nodes = exploreNodes();
    act(() => {
      exploreStore.setTable({
        nodes,
        indexMap: new Map(nodes.map((n, i) => [String(n.id), i])),
        nodeFilter: { includeLinkedPages: false },
      });
    });
    const search = screen.getByRole('searchbox', { name: 'Search' });
    await waitFor(() => expect(document.activeElement).toBe(search));
  });

  it('a pending "/" does not take focus from a field the user moved to', async () => {
    render(
      <>
        <input aria-label="elsewhere" />
        <ControlCenter />
      </>,
    );
    act(() => {
      fireEvent.keyDown(window, { key: '/' });
    });
    screen.getByLabelText('elsewhere').focus();
    await act(async () => { await new Promise((r) => setTimeout(r, 250)); });
    expect(document.activeElement).toBe(screen.getByLabelText('elsewhere'));
  });

  it('a collapsed dock is inert (out of the tab order), not only aria-hidden', () => {
    useControlCenterUI.setState({ dockCollapsed: true });
    render(<ControlCenter />);
    const body = document.getElementById('control-center-dock')!;
    expect(body.hasAttribute('inert')).toBe(true);
  });

  it('dials announce what they set (aria-valuetext) and mark the shared ones', () => {
    render(<ControlCenter />);
    const spread = screen.getByTestId('macro-density');
    expect(spread.getAttribute('aria-label')).toBe('Spread');
    expect(spread.getAttribute('aria-valuetext')).toMatch(/repulsion .*Changes the layout for everyone/);
    expect(screen.getByTestId('macro-luminosity').getAttribute('aria-valuetext')).toMatch(/Saved on the server for every viewer/);
    expect(screen.getByTestId('macro-luminosity').getAttribute('aria-label')).toBe('Glow');
    expect(screen.getByTestId('macro-focus').getAttribute('aria-label')).toBe('Labels');
    expect(screen.getByTestId('macro-focus').getAttribute('aria-valuetext')).toMatch(/labels/);
    expect(screen.queryByTestId('macro-luminosity-shared')).toBeNull();
    expect(screen.getByTestId('macro-density-shared')).toBeInTheDocument();
  });

  it('Fit asks the camera for the stored scope; Legend and Explore are wired to the lane components', () => {
    render(<ControlCenter />);
    const onFit = vi.fn();
    window.addEventListener('visionclaw:camera-fit', onFit);
    // The default leaves the ontology and the cloud out, so the control says what it frames.
    expect(screen.getByTestId('dock-fit')).toHaveTextContent('Fit knowledge');
    fireEvent.click(screen.getByTestId('dock-fit'));
    window.removeEventListener('visionclaw:camera-fit', onFit);
    expect(onFit).toHaveBeenCalledTimes(1);
    // no target in the event = the stored graphView.fitTarget (ADR-2180)
    expect((onFit.mock.calls[0][0] as CustomEvent).detail).toEqual({});
    // the legend host is always mounted (GraphLegend installs the encoder)
    expect(screen.getByTestId('legend-slot')).toBeInTheDocument();
    fireEvent.click(screen.getByTestId('dock-explore'));
    expect(screen.getByTestId('explore-panel')).toBeInTheDocument();
    fireEvent.click(screen.getByTestId('right-drawer-close'));
    expect(screen.getByTestId('right-drawer')).not.toBeVisible();
    expect(screen.getByTestId('dock-legend')).toBeInTheDocument();
  });


  it('while a filter is on, Fit frames what passes it; its menu still has the whole', () => {
    render(<ControlCenter />);
    const nodes = ['xylem', 'root'].map((label, i) => ({ id: String(i), label, position: { x: 0, y: 0, z: 0 }, metadata: { type: 'page' } }));
    act(() => {
      exploreStore.setTable({ nodes, indexMap: new Map(nodes.map((n, i) => [n.id, i])) } as never);
      exploreStore.setClause('search', { kind: 'search', query: 'nothing has this' });
    });
    expect(screen.getByTestId('dock-fit')).toBeDisabled();
    expect(screen.getByTestId('dock-fit').title).toBe('No node passes the filters');
    act(() => exploreStore.setClause('search', { kind: 'search', query: 'xylem' }));
    const onFit = vi.fn();
    window.addEventListener('visionclaw:camera-fit', onFit);
    expect(screen.getByTestId('dock-fit')).toHaveTextContent('Fit matches');
    fireEvent.click(screen.getByTestId('dock-fit'));
    act(() => exploreStore.clearAll());
    expect(screen.getByTestId('dock-fit')).toHaveTextContent('Fit knowledge');
    fireEvent.click(screen.getByTestId('dock-fit'));
    window.removeEventListener('visionclaw:camera-fit', onFit);
    expect(onFit.mock.calls.map(([e]) => (e as CustomEvent).detail)).toEqual([{ target: 'matches' }, {}]);
  });

  it('the legend steps aside for a corner panel at the right', () => {
    render(<ControlCenter />);
    const slot = screen.getByTestId('legend-slot');
    expect(slot.style.right).not.toContain('corner-panel');
    act(() => useControlCenterUI.getState().setCornerPanel('right', 'status'));
    expect(slot.style.right).toContain('--cc-corner-panel-width');
    expect(slot.className).not.toContain('cc-legend-third');
    act(() => useControlCenterUI.getState().openDrawer('explore'));
    expect(slot.className).toContain('cc-legend-third');
  });

  it('Esc inside the drawer closes only the drawer tab, once, and leaves the settings panel open', () => {
    render(<ControlCenter />);
    act(() => {
      useControlCenterUI.getState().openGroup('encode');
      useControlCenterUI.getState().openDrawer('explore');
    });
    act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
        detail: { nodeId: '1', label: 'Loom', connectionCount: 0, neighbors: [] },
      }));
    });
    expect(useControlCenterUI.getState().drawerTab).toBe('node');
    const nodeTab = screen.getByRole('tab', { name: 'Node' });
    nodeTab.focus();
    act(() => {
      fireEvent.keyDown(nodeTab, { key: 'Escape' });
    });
    // node tab closed back to explore — not closed twice, panel untouched
    expect(useControlCenterUI.getState().drawerTab).toBe('explore');
    expect(useControlCenterUI.getState().openPanel).toBe(true);
    // Esc with focus outside the drawer still closes the settings panel first
    act(() => {
      fireEvent.keyDown(document.body, { key: 'Escape' });
    });
    expect(useControlCenterUI.getState().openPanel).toBe(false);
    expect(useControlCenterUI.getState().drawerTab).toBe('explore');
  });
});

