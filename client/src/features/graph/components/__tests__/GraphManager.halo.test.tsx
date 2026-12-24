/** The wiring between the populations and the halo: every population that has no sprites must reach it. */
import React, { useImperativeHandle } from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, cleanup } from '@testing-library/react';
import * as THREE from 'three';

type Handle = { mode: string };
const seen = vi.hoisted(() => ({
  overview: null as null | { spriteGemRef: { current: unknown }; otherGemRefs: readonly { current: unknown }[] },
  population: { knowledge_graph: 0, ontology: 0, agent: 0 } as Record<string, number>,
}));
const none = vi.hoisted(() => () => null);

vi.mock('@react-three/fiber', () => {
  const state = { camera: null as unknown, size: { width: 100, height: 100 }, gl: { domElement: null as unknown }, controls: null };
  return {
    useFrame: () => {},
    useThree: (select?: (s: typeof state) => unknown) => {
      state.camera ??= new THREE.PerspectiveCamera();
      state.gl.domElement ??= document.createElement('canvas');
      return select ? select(state) : state;
    },
  };
});
vi.mock('../../managers/graphWorkerProxy', () => ({ graphWorkerProxy: { getPositionsSync: () => null } }));
vi.mock('../GemNodes', () => ({
  GemNodes: ({ ref, forceMode }: { ref: React.Ref<Handle>; forceMode: string }) => {
    useImperativeHandle(ref, () => ({ mode: forceMode }), [forceMode]);
    return null;
  },
}));
vi.mock('../../overview/OverviewLayer', async (orig) => ({
  ...await orig<typeof import('../../overview/OverviewLayer')>(),
  OverviewLayer: (props: NonNullable<typeof seen.overview>) => { seen.overview = props; return null; },
}));
vi.mock('../GlassEdges', () => ({ GlassEdges: none }));
vi.mock('../InferredEdges', () => ({ InferredEdges: none }));
vi.mock('../KnowledgeRings', () => ({ KnowledgeRings: none }));
vi.mock('../ClusterHulls', () => ({ ClusterHulls: none }));
vi.mock('../InstancedLabels', () => ({ InstancedLabels: none }));
vi.mock('../../../visualisation/components/TransientBeamsLayer', () => ({ TransientBeamsLayer: none }));
vi.mock('../../../visualisation/components/VirtualAgentMarkers', () => ({ VirtualAgentMarkers: none }));
vi.mock('../../../room-presence/RoomMarks', () => ({ RoomMarks: none }));
vi.mock('../../hooks/useGraphDataSubscription', () => ({ useGraphDataSubscription: () => {} }));
vi.mock('../../hooks/usePlacedOnceLayout', () => ({ usePlacedOnceLayout: () => {} }));
vi.mock('../../hooks/useEdgeBufferComputation', () => ({ useEdgeBufferComputation: () => ({ plan: null }) }));
vi.mock('../../overview/useNodeEncodingSync', () => ({ useNodeEncodingSync: () => {} }));
vi.mock('../../hooks/useGraphVisualState', () => ({
  useGraphVisualState: () => {
    const modes = new Map(Object.entries(seen.population).flatMap(([mode, n]) => Array.from({ length: n }, (_, i) => [`${mode}-${i}`, mode] as const)));
    return { perNodeVisualModeMap: modes, hierarchyMap: new Map(), connectionCountMap: new Map(), dominantMode: 'knowledge_graph' };
  },
}));
vi.mock('../../hooks/useGraphFiltering', () => ({
  useGraphFiltering: () => {
    const nodes = Object.entries(seen.population).flatMap(([mode, n]) => Array.from({ length: n }, (_, i) => ({ id: `${mode}-${i}`, label: mode })));
    return { visibleNodes: nodes, nodeIdToIndexMap: new Map(nodes.map((n, i) => [n.id, i])), expansionState: { toggleExpansion: () => {} } };
  },
}));

import GraphManager from '../GraphManager';

afterEach(cleanup);
const mode = (ref: { current: unknown }) => (ref.current as Handle | null)?.mode;

describe('GraphManager and the halo', () => {
  it.each([
    [{ knowledge_graph: 3, ontology: 2, agent: 1 }],
    [{ knowledge_graph: 2, ontology: 5000, agent: 1 }],
  ])('hands over every population drawn as gems beside the sprites (%o)', (population) => {
    seen.population = population;
    render(<GraphManager />);
    const { spriteGemRef, otherGemRefs } = seen.overview!;
    const all = ['agent', 'knowledge_graph', 'ontology'];
    expect(all).toContain(mode(spriteGemRef));
    expect([spriteGemRef, ...otherGemRefs].map(mode).sort()).toEqual(all);
  });
});
