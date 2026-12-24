import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { render, screen, within, act, fireEvent } from '@testing-library/react';
import type { GraphData } from '../../managers/graphDataManager';
import { exploreNodes } from './fixtures';

let explore: Record<string, unknown> = {};
vi.mock('../../../../store/settingsStore', () => {
  const state = () => ({ settings: { nodeFilter: { includeLinkedPages: false }, visualisation: { graphView: { explore }, graphs: { knowledge: { nodes: { colorScheme: scheme } } } } } });
  const useSettingsStore = (sel: (s: unknown) => unknown) => sel(state());
  useSettingsStore.getState = state;
  return { useSettingsStore };
});
const fetchLabels = vi.hoisted(() => vi.fn());
vi.mock('../../utils/communityLabels', async (orig) => ({
  ...(await orig<typeof import('../../utils/communityLabels')>()), fetchCommunityLabels: fetchLabels,
}));
let scheme = 'type';
let emit: ((d: GraphData) => void) | null = null;
vi.mock('../../managers/graphDataManager', () => ({
  graphDataManager: { onGraphDataChange: (l: (d: GraphData) => void) => { emit = l; return () => { emit = null; }; } },
}));

import { GraphLegend, LegendView } from '../GraphLegend';
import { exploreStore } from '../exploreStore';
import { isFilteredOut } from '../filterRegistry';
import { highlightMask } from '../../state/highlightMask';
import { relationVisibility } from '../../state/relationVisibility';
import { communityColours } from '../../state/groupColours';
import { nodeAnalyticsStore } from '../../../analytics/store/nodeAnalyticsStore';
import { nodeEncoding, DEFAULT_NODE_ENCODER } from '../../state/nodeEncoding';

describe('<GraphLegend/> (ADR-2184 D4)', () => {
  beforeEach(() => { explore = { colorBy: 'scheme', sizeBy: 'none', showLegend: true }; scheme = 'type'; fetchLabels.mockReset().mockResolvedValue(null); });

  it('renders categorical swatches with counts, other and no-value rows', () => {
    render(<LegendView legend={{ entries: [{
      channel: 'color', kind: 'categorical', column: 'domain', other: 3, nulls: 2,
      swatches: [{ value: 'robotics', color: '#FFB74D', count: 1234 }],
    }] }} />);
    const legend = screen.getByRole('group', { name: 'Graph legend' });
    expect(legend).toHaveAttribute('data-scene-occluder');
    expect(within(legend).getByText('Colour: Domain')).toBeInTheDocument();
    expect(within(legend).getByText('robotics')).toBeInTheDocument();
    expect(within(legend).getByText('1,234')).toBeInTheDocument();
    expect(within(legend).getByText('Other')).toBeInTheDocument();
    expect(within(legend).getByText('No value')).toBeInTheDocument();
  });

  it('renders a numeric ramp with min and max', () => {
    render(<LegendView legend={{ entries: [{ channel: 'color', kind: 'sequential', column: 'quality_score', temporal: false, min: 0.1, max: 0.95, nulls: 0 }] }} />);
    expect(screen.getByRole('img', { name: 'Quality score from 0.1 to 0.95' })).toBeInTheDocument();
  });

  it('renders nothing for the default encoding', () => {
    const { container } = render(<GraphLegend />);
    expect(container).toBeEmptyDOMElement();
  });

  it('installs the column encoder from the settings and reflects the graph load', async () => {
    explore = { colorBy: 'domain', sizeBy: 'quality_score', showLegend: true };
    render(<GraphLegend />);
    await act(async () => { emit!({ nodes: exploreNodes(), edges: [] } as GraphData); await Promise.resolve(); });
    expect(screen.getByTestId('legend-color')).toHaveTextContent('robotics');
    expect(screen.getByTestId('legend-size')).toHaveTextContent('Size: Quality score');
    expect(nodeEncoding.getEncoder().color).not.toBe(DEFAULT_NODE_ENCODER.color);
    expect(nodeEncoding.getEncoder().size).not.toBe(DEFAULT_NODE_ENCODER.size);
  });

  it('with showLegend off still encodes but renders nothing', async () => {
    explore = { colorBy: 'domain', sizeBy: 'none', showLegend: false };
    const { container, unmount } = render(<GraphLegend />);
    await act(async () => { emit!({ nodes: exploreNodes(), edges: [] } as GraphData); await Promise.resolve(); });
    expect(container).toBeEmptyDOMElement();
    expect(nodeEncoding.getEncoder().color).not.toBe(DEFAULT_NODE_ENCODER.color);
    unmount();
    expect(nodeEncoding.getEncoder()).toBe(DEFAULT_NODE_ENCODER);
  });

  describe('communities', () => {
    // nodes 1-4 in community 5, 5-7 in community 9, the rest unassigned
    let communityOf: (i: number) => number;
    beforeEach(() => {
      communityOf = (i) => (i < 4 ? 5 : i < 7 ? 9 : 0);
      scheme = 'community';
      communityColours.setCounts(new Map([[5, 4], [9, 3]]));
      vi.spyOn(nodeAnalyticsStore, 'getIndexedBuffer').mockImplementation((map) => {
        const a = new Float32Array(map.size * 5);
        for (let i = 0; i < map.size; i++) a[i * 5 + 2] = communityOf(i);
        return a;
      });
      fetchLabels.mockResolvedValue({
        generation: 1,
        communities: [{ communityId: 5, stableId: 77, size: 4, coreSize: 0, coreIds: [], label: 'Robot arms', terms: [], domainMix: [{ domain: 'robotics', share: 1 }], crossDomain: false, exemplars: [], hasHull: false }],
        lastRun: { algorithm: 'leiden', resolution: 1, modularity: 0.62, accepted: true, communityCount: 2 },
      });
    });

    const show = async () => {
      const view = render(<GraphLegend />);
      await act(async () => { emit!({ nodes: exploreNodes(), edges: [] } as GraphData); await Promise.resolve(); });
      await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
      return view;
    };

    it('shows names with counts, the domain mix as a tooltip, and one provenance line', async () => {
      await show();
      const row = screen.getByRole('button', { name: /Robot arms/ });
      expect(row).toHaveTextContent('4');
      expect(row.closest('li')).toHaveAttribute('title', 'Robot arms: robotics 100%');
      expect(screen.getByRole('button', { name: /Community 9/ })).toBeInTheDocument();
      expect(screen.getByText('Leiden, res 1.0, Q 0.62, 2 groups')).toBeInTheDocument();
      expect(fetchLabels).toHaveBeenCalledTimes(1);
    });

    it('has no provenance line when the server reports no run', async () => {
      fetchLabels.mockResolvedValue({ generation: 1, communities: [] });
      await show();
      expect(screen.queryByText(/res 1\.0|Q 0/)).toBeNull();
    });

    it('a click isolates the community, a second click releases it; hover highlights', async () => {
      await show();
      const row = screen.getByRole('button', { name: /Robot arms/ });
      fireEvent.mouseEnter(row);
      expect(highlightMask.activeSources()).toContain('emph:legend');
      fireEvent.mouseLeave(row);
      expect(highlightMask.activeSources()).not.toContain('emph:legend');
      fireEvent.click(row);
      expect(row).toHaveAttribute('aria-pressed', 'true');
      expect([isFilteredOut('1'), isFilteredOut('5'), isFilteredOut('9')]).toEqual([false, true, true]);
      fireEvent.click(screen.getByRole('button', { name: /Community 9/ }), { shiftKey: true });
      expect([isFilteredOut('1'), isFilteredOut('5'), isFilteredOut('9')]).toEqual([false, false, true]);
      fireEvent.click(row);
      fireEvent.click(row);
      expect(row).toHaveAttribute('aria-pressed', 'false');
      expect(isFilteredOut('5')).toBe(false);
    });

    /** A detection run that swaps the ids of the two communities, seen on the next table build. */
    const renumber = async () => {
      communityOf = (i) => (i < 4 ? 9 : i < 7 ? 5 : 0);
      await act(async () => { emit!({ nodes: exploreNodes(), edges: [] } as GraphData); await Promise.resolve(); });
    };

    it('a pick stays on its community when a new run gives the id to another', async () => {
      await show();
      fireEvent.click(screen.getByRole('button', { name: /Robot arms/ }));
      await renumber();
      expect([isFilteredOut('1'), isFilteredOut('5'), isFilteredOut('9')]).toEqual([false, true, true]);
      expect(screen.getByRole('button', { pressed: true })).toHaveTextContent('Community 94');
    });

    it('does not put a name from the previous run on the community that now has its id', async () => {
      const labels = await fetchLabels();
      labels.communities[0].exemplars = [{ id: 1, label: 'Node 1' }, { id: 2, label: 'Node 2' }];
      fetchLabels.mockResolvedValue(labels);
      await show();
      expect(screen.getByRole('button', { name: /Robot arms/ })).toBeInTheDocument();
      await renumber();
      expect(screen.queryByText('Robot arms')).toBeNull();
      expect(screen.queryByText(/Leiden/)).toBeNull();
    });

    it('the Other row says which communities it holds and what they are about', async () => {
      // twelve larger groups elsewhere take the whole palette
      communityColours.setCounts(new Map(Array.from({ length: 12 }, (_, i): [number, number] => [100 + i, 50])));
      await show();
      const row = screen.getByRole('button', { name: /Other/ });
      expect(row.closest('li')).toHaveAttribute('title', 'Other:\nRobot arms: robotics 100%');
    });

    it('lets go of the pick when the legend goes away', async () => {
      const { unmount } = await show();
      fireEvent.click(screen.getByRole('button', { name: /Robot arms/ }));
      expect(exploreStore.activeCount()).toBe(1);
      unmount();
      expect(exploreStore.activeCount()).toBe(0);
    });
  });

  it('restores dimmed relations when the legend is switched off or goes away', () => {
    relationVisibility.publish([{ type: 'hierarchical', count: 1200 }]);
    const { rerender, unmount } = render(<GraphLegend />);
    const dim = () => fireEvent.click(screen.getByRole('button', { name: /Hierarchical/ }));
    dim();
    expect(relationVisibility.isDimmed('hierarchical')).toBe(true);
    explore = { ...explore, showLegend: false };
    rerender(<GraphLegend />);
    expect(relationVisibility.isDimmed('hierarchical')).toBe(false);
    explore = { ...explore, showLegend: true };
    rerender(<GraphLegend />);
    dim();
    unmount();
    expect(relationVisibility.isDimmed('hierarchical')).toBe(false);
    relationVisibility.publish([]);
  });

  it('lists relations with colour and count; a click dims the type and leaves node filters alone', () => {
    relationVisibility.publish([{ type: 'hierarchical', count: 1200 }, { type: 'domain_member', count: 3 }]);
    const { unmount } = render(<GraphLegend />);
    const row = screen.getByRole('button', { name: /Hierarchical/ });
    expect(row).toHaveTextContent('1,200');
    expect(row).toHaveAccessibleName('Hierarchical, 1,200 links');
    expect(screen.getByRole('button', { name: /Domain member/ })).toBeInTheDocument();
    const filters = exploreStore.activeCount();
    fireEvent.click(row);
    expect(row).toHaveAttribute('aria-pressed', 'false');
    expect([relationVisibility.isDimmed('hierarchical'), relationVisibility.isDimmed('domain_member')]).toEqual([true, false]);
    expect(exploreStore.activeCount()).toBe(filters);
    fireEvent.click(row);
    expect(relationVisibility.isDimmed('hierarchical')).toBe(false);
    unmount();
    relationVisibility.publish([]);
  });

  describe('long lists fold (ADR-2243)', () => {
    const swatches = (n: number) => Array.from({ length: n }, (_, i) => ({ value: `v${i}`, color: '#abcdef', count: 100 - i }));
    const view = (n: number, picked: string[] = []) => (
      <LegendView legend={{ entries: [{ channel: 'color', kind: 'categorical', column: 'domain', other: 5, nulls: 0, swatches: swatches(n) }] }}
        actions={{ picked: () => picked, pick: () => {}, preview: () => {} }} />
    );

    it('shows the largest rows and Other; the button names the rest, shows their colours and unfolds them', () => {
      render(view(19));
      expect(screen.queryByText('v4')).toBeInTheDocument();
      expect(screen.queryByText('v5')).toBeNull();
      expect(screen.getByText('Other')).toBeInTheDocument();
      const more = screen.getByRole('button', { name: '14 more' });
      expect(more.title.split('\n')).toHaveLength(14);
      expect(more.querySelectorAll('[aria-hidden] > span')).toHaveLength(14);
      fireEvent.click(more);
      expect(screen.getByText('v18')).toBeInTheDocument();
      fireEvent.click(screen.getByRole('button', { name: 'Show fewer' }));
      expect(screen.queryByText('v18')).toBeNull();
    });

    it('never folds a row that is in use, nor a list one row too long', () => {
      const { unmount } = render(view(19, ['v15']));
      expect(screen.getByRole('button', { name: /v15/ })).toHaveAttribute('aria-pressed', 'true');
      expect(screen.getByRole('button', { name: '13 more' })).toBeInTheDocument();
      unmount();
      render(view(6));
      expect(screen.queryByRole('button', { name: /more/ })).toBeNull();
    });

    it('a dimmed relation stays in view so it can be brought back', () => {
      relationVisibility.publish(Array.from({ length: 11 }, (_, i) => ({ type: `rel${i}`, count: 50 - i })));
      relationVisibility.toggle('rel9');
      const { unmount } = render(<GraphLegend />);
      expect(screen.getByRole('button', { name: /Rel9/ })).toHaveAttribute('aria-pressed', 'false');
      expect(screen.getByRole('button', { name: '7 more' })).toBeInTheDocument();
      unmount();
      relationVisibility.restoreAll();
      relationVisibility.publish([]);
    });
  });
});
