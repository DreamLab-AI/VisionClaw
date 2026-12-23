/** role="img" hides its children from assistive technology, so only the canvas may sit inside it. */
import React from 'react';
import { describe, it, expect, vi } from 'vitest';
import { render, screen } from '@testing-library/react';

const none = vi.hoisted(() => () => null);
vi.mock('@react-three/fiber', () => ({ Canvas: () => <canvas data-testid="canvas" />, useThree: none }));
vi.mock('@react-three/drei', () => ({ OrbitControls: none, Stats: none }));
vi.mock('../../../../rendering/StudioEnvironment', () => ({ StudioEnvironment: none }));
vi.mock('../../../../rendering/rendererFactory', () => ({ createGemRenderer: none }));
vi.mock('../../../../rendering/GemPostProcessing', () => ({ GemPostProcessing: none }));
vi.mock('../GraphManager', () => ({ default: none }));
vi.mock('../../../bots/components', () => ({ AgentOverlay: none }));
vi.mock('../../../visualisation/components/SpacePilotSimpleIntegration', () => ({ default: none }));
vi.mock('../../../visualisation/components/HeadTrackedParallaxController', () => ({ HeadTrackedParallaxController: none }));
vi.mock('../../../visualisation/components/WasmSceneEffects', () => ({ default: none }));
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
