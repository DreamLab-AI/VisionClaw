/**
 * What the graph view hands on: the scene's edge to the agents' markers (measured only while there
 * are agents) and the largest set of the graph to the settings panel.
 */
import React, { useEffect } from 'react';
import { it, expect, vi, afterEach } from 'vitest';
import { render, cleanup } from '@testing-library/react';
import * as THREE from 'three';

type Frame = (state: unknown, delta: number) => void;
const seen = vi.hoisted(() => ({
  frame: null as null | ((state: unknown, delta: number) => void),
  positions: new Float32Array([1, 2, 3, 4, 5, 6]),
  measure: vi.fn((..._args: unknown[]) => ({ centre: [0, 0, 0], radius: 10 })),
  nodes: [{ id: '1' }, { id: '2' }],
  modes: new Map<string, string>(),
}));
const none = vi.hoisted(() => () => null);

vi.mock('@react-three/fiber', () => {
  const state = { camera: null as unknown, size: { width: 100, height: 100 }, gl: { domElement: null as unknown }, controls: null };
  return {
    useFrame: (cb: Frame, prio = 0) => { if (prio === -2) seen.frame = cb; },
    useThree: (select?: (s: typeof state) => unknown) => {
      state.camera ??= new THREE.PerspectiveCamera();
      state.gl.domElement ??= document.createElement('canvas');
      return select ? select(state) : state;
    },
  };
});
vi.mock('../../managers/graphWorkerProxy', () => ({ graphWorkerProxy: { getPositionsSync: () => seen.positions } }));
vi.mock('../GemNodes', () => ({ GemNodes: none }));
vi.mock('../../overview/OverviewLayer', async (orig) => ({
  ...await orig<typeof import('../../overview/OverviewLayer')>(), OverviewLayer: none,
}));
vi.mock('../../hooks/useCameraAutoFit', async (orig) => ({
  ...await orig<typeof import('../../hooks/useCameraAutoFit')>(), useCameraAutoFit: () => ({ tickFit: () => {}, holdCamera: () => {} }),
}));
vi.mock('../../utils/sceneFitBounds', async (orig) => ({
  ...await orig<typeof import('../../utils/sceneFitBounds')>(), sceneFitBounds: seen.measure,
}));
vi.mock('../GlassEdges', () => ({ GlassEdges: none }));
vi.mock('../InferredEdges', () => ({ InferredEdges: none }));
vi.mock('../KnowledgeRings', () => ({ KnowledgeRings: none }));
vi.mock('../ClusterHulls', () => ({ ClusterHulls: none }));
vi.mock('../InstancedLabels', () => ({ InstancedLabels: none }));
vi.mock('../../../visualisation/components/TransientBeamsLayer', () => ({ TransientBeamsLayer: none }));
vi.mock('../../../visualisation/components/VirtualAgentMarkers', () => ({ VirtualAgentMarkers: none }));
vi.mock('../../../room-presence/RoomMarks', () => ({ RoomMarks: none }));
vi.mock('../../hooks/useGraphDataSubscription', () => ({
  useGraphDataSubscription: ({ onGraphData }: { onGraphData: (d: unknown) => void }) =>
    useEffect(() => onGraphData({ nodes: seen.nodes, edges: [] }), [onGraphData]),
}));
vi.mock('../../hooks/usePlacedOnceLayout', () => ({ usePlacedOnceLayout: () => {} }));
vi.mock('../../hooks/useEdgeBufferComputation', () => ({ useEdgeBufferComputation: () => ({ plan: null }) }));
vi.mock('../../overview/useNodeEncodingSync', () => ({ useNodeEncodingSync: () => {} }));
vi.mock('../../hooks/useGraphVisualState', () => ({
  useGraphVisualState: () => ({ perNodeVisualModeMap: seen.modes, hierarchyMap: new Map(), connectionCountMap: new Map(), dominantMode: 'knowledge_graph' }),
}));
vi.mock('../../hooks/useGraphFiltering', () => ({
  useGraphFiltering: ({ nodes }: { nodes: { id: string }[] }) => (
    { visibleNodes: nodes, nodeIdToIndexMap: new Map(nodes.map((n, i) => [n.id, i])), expansionState: { toggleExpansion: () => {} } }),
}));

import GraphManager from '../GraphManager';
import { VIRTUAL_AGENT_TTL_MS } from '../../../bots/virtualAgents';
import { agentMarkers } from '../../../bots/agentMarkerPass';
import { useAgentTargetStore } from '../../../../store/agentTargetStore';
import { largestSet } from '../../state/largestSet';
import { useSettingsStore } from '../../../../store/settingsStore';

afterEach(() => { cleanup(); useAgentTargetStore.getState().clear(); });

it('measures the scene only while there are agents, and hands the edge to their markers', () => {
  const markers = vi.spyOn(agentMarkers, 'step');
  render(<GraphManager />);
  const frames = (n: number) => { for (let i = 0; i < n; i++) seen.frame!({ clock: { elapsedTime: i / 60 } }, 1 / 60); };

  frames(90);
  expect(markers, 'the frames ran as far as the markers').toHaveBeenCalledTimes(90);
  expect(seen.measure).not.toHaveBeenCalled();
  expect(markers.mock.lastCall![0].edge).toBeNull();

  useAgentTargetStore.setState({ seenAt: new Map([[7, Date.now()]]) });
  frames(1);
  expect(seen.measure).toHaveBeenCalledTimes(1);
  expect(seen.measure.mock.lastCall!.slice(0, 2)).toEqual([seen.positions, 2]);
  expect(markers.mock.lastCall![0].edge).toMatchObject({ centre: [0, 0, 0], radius: 10 });
  frames(30);
  expect(seen.measure).toHaveBeenCalledTimes(2);

  // Silent for longer than an agent is taken to be there, and still on the list.
  useAgentTargetStore.setState({ seenAt: new Map([[7, Date.now() - VIRTUAL_AGENT_TTL_MS]]) });
  frames(60);
  expect(seen.measure).toHaveBeenCalledTimes(2);
  expect(markers.mock.lastCall![0].edge).toBeNull();
});

it('publishes the largest set of the whole graph, shown or not', () => {
  const nodes = seen.nodes;
  seen.nodes = Array.from({ length: 1200 }, (_, i) => ({ id: String(i) }));
  seen.modes = new Map(seen.nodes.map((n, i) => [n.id, i < 1100 ? 'ontology' : 'knowledge_graph']));
  const before = useSettingsStore.getState().settings;
  useSettingsStore.setState({
    settings: { ...before, visualisation: { ...before?.visualisation, graphs: { knowledge: { nodes: { nodeTypeVisibility: { ontology: false } } } } } } as never,
  });
  try {
    render(<GraphManager />);
    expect(largestSet()).toBe('ontology');
  } finally {
    useSettingsStore.setState({ settings: before });
    seen.nodes = nodes;
    seen.modes = new Map();
  }
});
