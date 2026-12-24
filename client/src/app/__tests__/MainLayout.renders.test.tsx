/** A slider drag or a graph load must not commit MainLayout: it holds the whole page. */
import React from 'react';
import { describe, it, expect, afterEach, vi } from 'vitest';
import { act, cleanup, render, screen, within } from '@testing-library/react';

const empty = vi.hoisted(() => () => null);
vi.mock('../../features/graph/components/GraphCanvasWrapper', () => ({ default: empty }));
vi.mock('../../features/graph/components/NodeContextMenu', () => ({ NodeContextMenu: empty }));
vi.mock('../../features/control-center/agents/AgentOpsSurface', () => ({ AgentOpsSurface: empty }));
vi.mock('../../features/control-center/governance/AcspCaseQueue', () => ({ AcspCaseQueue: empty }));
vi.mock('../../features/control-center/governance/HeadsetSignerPairing', () => ({ HeadsetSignerPairing: empty }));
vi.mock('../../features/control-center/kpi/KpiPanel', () => ({ KpiPanel: () => <button>KPIs</button> }));
vi.mock('../../features/room-presence/RoomStrip', () => ({ RoomStrip: () => <button>Room</button> }));
/** Rendered once per MainLayout commit, because it takes no props and holds no state. */
const commits = vi.hoisted(() => ({ count: 0 }));
vi.mock('../../features/control-center', () => ({
  ControlCenter: () => { commits.count++; return null; },
  StatusSurface: () => <button>Status</button>,
}));
vi.mock('../../features/bots/contexts/BotsDataContext', () => ({ useBotsData: () => ({ botsData: null }) }));

import MainLayout from '../MainLayout';
import { applySettingWrites } from '../../features/control-center/state/settingWrites';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';

afterEach(cleanup);

describe('MainLayout render count', () => {
  it('a slider drag does not commit it', () => {
    render(<MainLayout />);
    const before = commits.count;
    for (let i = 0; i < 20; i++) {
      act(() => applySettingWrites([{ path: 'visualisation.graphs.knowledge.physics.scalingRatio', value: 0.1 + i / 100 }]));
    }
    expect(commits.count).toBe(before);
  });

  it('a graph change does not commit it', async () => {
    render(<MainLayout />);
    const before = commits.count;
    await act(async () => {
      await graphDataManager.setGraphData({ nodes: [{ id: '1', label: 'a', position: { x: 0, y: 0, z: 0 } }], edges: [] } as never);
    });
    expect(commits.count).toBe(before);
  });
});

// The row was drawn reversed, so Tab went right to left through it.
it('the right-hand chips are in the order they are seen', () => {
  render(<MainLayout />);
  const corner = within(screen.getByTestId('corner-right'));
  expect(corner.getAllByRole('button').map((b) => b.textContent)).toEqual(['Room', 'KPIs', 'Status']);
});
