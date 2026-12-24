/** role="img" hides its children from assistive technology, so only the canvas may sit inside it. */
import React from 'react';
import { describe, it, expect, vi } from 'vitest';
import { act, render, screen } from '@testing-library/react';

const none = vi.hoisted(() => () => null);
const release = vi.hoisted(() => vi.fn(async () => undefined));
const drawn = vi.hoisted(() => vi.fn());
vi.mock('@react-three/fiber', () => ({
  Canvas: ({ children }: { children?: React.ReactNode }) => { drawn(children); return <canvas data-testid="canvas" />; },
  useThree: none,
}));
vi.mock('@react-three/drei', () => ({ OrbitControls: none, Stats: none }));
vi.mock('../../../../rendering/StudioEnvironment', () => ({ StudioEnvironment: none }));
vi.mock('../../../../rendering/rendererFactory', () => ({ createGemRenderer: none, releaseRenderer: release }));
vi.mock('../../../../rendering/GemPostProcessing', () => ({ GemPostProcessing: none }));
vi.mock('../GraphManager', () => ({ default: none }));
vi.mock('../../../bots/components', () => ({ AgentOverlay: none }));
vi.mock('../../../visualisation/components/SpacePilotSimpleIntegration', () => ({ default: none }));
const effects = vi.hoisted(() => () => null);
vi.mock('../../../visualisation/components/WasmSceneEffects', () => ({ default: effects }));
vi.mock('../../../visualisation/components/EmbeddingCloudLayer', () => ({ default: none }));
vi.mock('../../../control-center/echo/EchoPulseLayer', () => ({ default: none }));
vi.mock('../TimelineScrubber', () => ({ default: () => <button>Scrub</button> }));
vi.mock('../../../control-center/integrationSlots', () => ({ OverviewEdgeNotice: () => <p>Edges truncated</p> }));
vi.mock('../../../splats', () => ({ SplatScene: none, SplatInfoPanel: () => <button>Leave splat</button> }));
vi.mock('../../../../store/settingsStore', () => {
  const state = { settings: { provenance: { enableTimeline: true } } };
  return { useSettingsStore: (sel: (s: typeof state) => unknown) => sel(state) };
});
vi.mock('../../managers/graphDataManager', () => ({
  graphDataManager: {
    onGraphDataChange: (cb: (d: unknown) => void) => { cb({ nodes: [1, 2], edges: [1] }); return () => {}; },
    getGraphData: () => new Promise(() => {}),
  },
}));

import GraphCanvas from '../GraphCanvas';
import { setEffectsReduction } from '../../state/effectsReduction';

describe('GraphCanvas accessibility', () => {
  it('the image is the canvas alone; notices, timeline, splat controls and counts stay reachable', async () => {
    render(<GraphCanvas />);
    const image = screen.getByRole('img', { name: 'Interactive 3D graph visualization' });
    expect(image).toContainElement(screen.getByTestId('canvas'));
    for (const el of [
      screen.getByRole('button', { name: 'Scrub' }), screen.getByRole('button', { name: 'Leave splat' }),
      screen.getByText('Edges truncated'), await screen.findByText('3D graph with 2 nodes and 1 edges'),
    ]) expect(image).not.toContainElement(el);
  });
});

/** The props the canvas was last given for the scene effects. */
function effectsProps(): Record<string, unknown> {
  const find = (node: React.ReactNode): Record<string, unknown> | undefined => {
    for (const child of React.Children.toArray(node)) {
      if (!React.isValidElement<{ children?: React.ReactNode }>(child)) continue;
      if (child.type === effects) return child.props as Record<string, unknown>;
      const inner = find(child.props.children);
      if (inner) return inner;
    }
    return undefined;
  };
  return find(drawn.mock.lastCall?.[0]) ?? {};
}

it('draws fewer scene effects while the frame rate is low', () => {
  render(<GraphCanvas />);
  expect(effectsProps()).toMatchObject({ enabled: true, particleCount: 256 });
  act(() => setEffectsReduction(2));
  expect(effectsProps()).toMatchObject({ enabled: true, particleCount: 64, wispsEnabled: false });
  act(() => setEffectsReduction(0));
});

it('lets go of the renderer after it has gone, once React Three Fiber has cleaned up', () => {
  vi.useFakeTimers();
  try {
    const { unmount } = render(<GraphCanvas />);
    const canvas = screen.getByTestId('canvas');
    unmount();
    vi.advanceTimersByTime(500);
    expect(release).not.toHaveBeenCalled();
    vi.advanceTimersByTime(500);
    expect(release).toHaveBeenCalledExactlyOnceWith(canvas);
  } finally { vi.useRealTimers(); }
});
