/**
 * The mark of the open question: what it consists of, that it adds nothing to the graph, and that it
 * costs nothing while no question is open. Nothing here runs on a graphics card.
 */
import React from 'react';
import { act, cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as THREE from 'three';
import type { CandidateQuestion } from '../../../types/generated/candidates';

const frames = vi.hoisted(() => ({ hooked: 0 }));
vi.mock('@react-three/fiber', () => ({
  useThree: (pick: (s: unknown) => unknown) => pick({ size: { width: 800, height: 600 }, invalidate: () => {} }),
  useFrame: () => { frames.hooked += 1; },
}));
const worker = vi.hoisted(() => ({ created: 0, messages: 0 }));
vi.stubGlobal('Worker', class {
  constructor() { worker.created += 1; }
  postMessage() { worker.messages += 1; }
  addEventListener() {}
  removeEventListener() {}
  terminate() {}
});

import graphManagerSource from '../../graph/components/GraphManager.tsx?raw';
import relations from '../../graph/relations.generated.json';
import { graphDataManager } from '../../graph/managers/graphDataManager';
import { graphWorkerProxy } from '../../graph/managers/graphWorkerProxy';
import { INFERRED_COLOR } from '../../graph/components/InferredEdges';
import { NodePositionTexture } from '../../graph/overview/nodePositionTexture';
import { OverviewTextureContext } from '../../graph/overview/OverviewLayer';
import { setOverviewPositions } from '../../graph/overview/overviewLive';
import { PERSON_COLOURS } from '../../room-presence/personLook';
import { CandidateMark } from '../CandidateMark';
import { setDimming } from '../dimming';
import {
  DOTS_PER_SIDE, instanceCount, layoutMark, SHAPE_ASK, SHAPE_DOT, SHAPE_RING, SHAPE_VEIL, writeInstances,
} from '../candidateMarkLayout';
import { markQuestion, markRoomQuestion, useMarkStore } from '../markStore';
import { createQuestionMarkGeometry, createQuestionMarkMaterial, QUESTION_COLOUR } from '../questionMarkMaterial';

const relation = { name: 'heats', symmetric: false };
const link: CandidateQuestion = { kind: 'missing-link', pages: ['kettle', 'teapot'], relation };
const at = (drawn: Record<string, number>) => (page: string) => drawn[page];

describe('what the mark consists of', () => {
  const abc = at({ kettle: 0, stove: 1, teapot: 2 });

  it.each<[string, CandidateQuestion, object]>([
    ['a missing link: a row between the ends', link,
      { rings: [0, 2], rows: [{ from: 0, to: 2, beside: false }], asks: [] }],
    ['an open chain: a row between its ends only', { kind: 'open-chain', pages: ['kettle', 'stove', 'teapot'], relation },
      { rings: [0, 1, 2], rows: [{ from: 0, to: 2, beside: false }], asks: [] }],
    ['a missing step with a page: a row on either side of it', { kind: 'missing-step', pages: ['kettle', 'stove', 'teapot'], relation },
      { rings: [0, 1, 2], rows: [{ from: 0, to: 1, beside: false }, { from: 1, to: 2, beside: false }], asks: [] }],
    ['a missing step without one: a row beside the recorded link', { kind: 'missing-step', pages: ['kettle', 'teapot'], relation },
      { rings: [0, 2], rows: [{ from: 0, to: 2, beside: true }], asks: [] }],
    ['a recorded link in question: no row, only the "?" beside it', { kind: 'unexpected-link', pages: ['kettle', 'teapot'], relation },
      { rings: [0, 2], rows: [], asks: [{ from: 0, to: 2, beside: true }] }],
    ['a conflict: rings, those of the claim too',
      { kind: 'conflicting-evidence', pages: ['stove'], claim: { form: 'relation', subject: 'kettle', relation, object: 'teapot' } },
      { rings: [1, 0, 2], rows: [], asks: [] }],
  ])('%s', (_name, question, expected) => {
    expect(layoutMark(question, abc)).toEqual({ ...expected, notInView: new Set() });
  });

  it('leaves the half of a missing step that is recorded to the graph', () => {
    const step = (...paths: [string, string, string][]) => layoutMark({
      kind: 'missing-step', pages: ['kettle', 'stove', 'teapot'], relation,
      paths: paths.map(([from, name, to]) => [{ from, relation: name, to }]),
    }, abc).rows;
    const whole: [string, string, string] = ['kettle', 'heats', 'teapot'];
    const first: [string, string, string] = ['kettle', 'heats', 'stove'];
    const second: [string, string, string] = ['stove', 'heats', 'teapot'];
    const [before, after] = [{ from: 0, to: 1, beside: false }, { from: 1, to: 2, beside: false }];
    expect(step(whole, first), 'the first is recorded').toEqual([after]);
    expect(step(whole, second), 'the second is recorded').toEqual([before]);
    // Neither, both, and links that are not the half: another relation, or the other way round.
    expect(step(whole)).toEqual([before, after]);
    expect(step(whole, first, second)).toEqual([before, after]);
    expect(step(whole, ['kettle', 'near', 'stove'])).toEqual([before, after]);
    expect(step(whole, ['stove', 'heats', 'kettle'])).toEqual([before, after]);
  });

  it('is drawn only between nodes that are shown, and says which are not', () => {
    const layout = layoutMark(link, at({ kettle: 4 }));
    expect(layout).toEqual({ rings: [4], rows: [], asks: [], notInView: new Set(['teapot']) });
  });

  it('writes a row as dots on both sides of one "?"', () => {
    const layout = layoutMark(link, abc);
    const n = instanceCount(layout, false);
    const out = { ends: new Float32Array(n * 2), look: new Float32Array(n * 4) };
    expect(writeInstances(layout, false, (i) => i + 0.5, out)).toBe(n);
    const shapes = Array.from({ length: n }, (_, i) => out.look[i * 4]);
    expect(shapes.filter((s) => s === SHAPE_RING)).toHaveLength(2);
    expect(shapes.filter((s) => s === SHAPE_ASK)).toHaveLength(1);
    const slots = shapes.flatMap((s, i) => (s === SHAPE_DOT ? [out.look[i * 4 + 1]] : []));
    expect(slots.filter((s) => s < 0)).toHaveLength(DOTS_PER_SIDE);
    expect(slots.filter((s) => s > 0)).toHaveLength(DOTS_PER_SIDE);
    expect(out.look[2]).toBe(0.5);
  });

  it('dims the rest under everything else it draws, and not without a page to see', () => {
    const layout = layoutMark(link, abc);
    const n = instanceCount(layout, true);
    expect(n).toBe(instanceCount(layout, false) + 1);
    const out = { ends: new Float32Array(n * 2), look: new Float32Array(n * 4) };
    expect(writeInstances(layout, true, () => 0.5, out)).toBe(n);
    expect(out.look[0]).toBe(SHAPE_VEIL);
    expect(out.look[4]).toBe(SHAPE_RING);
    expect(instanceCount(layoutMark(link, at({})), true)).toBe(0);
  });

  it('has a colour that no link, selection or person has', () => {
    const others = [...Object.values(relations.colours), relations.defaultColour, INFERRED_COLOR, '#00FFFF', ...PERSON_COLOURS];
    const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
    const [r, g, b] = channels(QUESTION_COLOUR);
    const FAR_APART = 80;
    for (const other of others) {
      const [r2, g2, b2] = channels(other);
      expect(Math.hypot(r - r2, g - g2, b - b2), other).toBeGreaterThan(FAR_APART);
    }
  });

  it('builds a flat material that hides nothing and is not hidden', async () => {
    const texture = new THREE.DataTexture(new Float32Array(16), 4, 1, THREE.RGBAFormat, THREE.FloatType);
    const uniforms = { uPos: { value: texture }, uTexWidth: { value: 4 }, uResolution: { value: new THREE.Vector2(800, 600) } };
    const material = await createQuestionMarkMaterial(uniforms, createQuestionMarkGeometry(4)) as THREE.Material & { vertexNode?: unknown; colorNode?: unknown };
    expect(material.vertexNode).toBeTruthy();
    expect(material.colorNode).toBeTruthy();
    expect([material.transparent, material.depthTest, material.depthWrite]).toEqual([true, false, false]);
  });
});

describe('the mark in the graph view', () => {
  const nodes = [
    { id: '7', label: 'Kettle', metadataId: 'kettle', position: { x: 0, y: 0, z: 0 } },
    { id: '8', label: 'Teapot', metadataId: 'teapot', position: { x: 1, y: 0, z: 0 } },
  ];
  const indices = new Map([['7', 0], ['8', 1]]);
  const positions = new NodePositionTexture();
  const view = (shown = nodes) => (
    <OverviewTextureContext.Provider value={positions}>
      <CandidateMark nodes={shown} nodeIdToIndexMap={indices} />
    </OverviewTextureContext.Provider>
  );
  const drawn = (container: HTMLElement) => container.querySelectorAll('primitive').length;

  beforeEach(() => {
    frames.hooked = 0;
    setOverviewPositions(true);
    // The fibre elements are not DOM elements, and React says so.
    vi.spyOn(console, 'error').mockImplementation(() => {});
  });
  afterEach(() => {
    cleanup();
    markQuestion(null);
    markRoomQuestion(null);
    setOverviewPositions(false);
    vi.restoreAllMocks();
  });

  it('is not there without a question, and has no work per frame with one', async () => {
    const { container } = render(view());
    expect(container.innerHTML).toBe('');
    act(() => markQuestion(link));
    await waitFor(() => expect(drawn(container)).toBe(1));
    expect(frames.hooked).toBe(0);
    act(() => markQuestion(null));
    expect(container.innerHTML).toBe('');
  });

  it('marks what somebody shows the room while no question is open here', async () => {
    const { container } = render(view());
    act(() => markRoomQuestion(link));
    await waitFor(() => expect(drawn(container)).toBe(1));
    expect(frames.hooked).toBe(0);
    act(() => markQuestion({ ...link, pages: ['kettle', 'stove'] }));
    await waitFor(() => expect(useMarkStore.getState().notInView).toEqual(new Set(['stove'])));
    act(() => { markQuestion(null); markRoomQuestion(null); });
    expect(container.innerHTML).toBe('');
  });

  it('dims the rest for one\'s own question, not for the room\'s, and not when that is turned off', async () => {
    const { container } = render(view());
    /** The first shape that is drawn: the dark layer is under everything else. */
    const first = (): number => {
      const element = container.querySelector('primitive') as unknown as Record<string, { object: THREE.Mesh }>;
      const props = Object.keys(element).find((key) => key.startsWith('__reactProps$')) as string;
      return element[props].object.geometry.getAttribute('aLook').getX(0);
    };
    act(() => markRoomQuestion(link));
    await waitFor(() => expect(drawn(container)).toBe(1));
    expect(first()).toBe(SHAPE_RING);
    act(() => markQuestion(link));
    await waitFor(() => expect(first()).toBe(SHAPE_VEIL));
    act(() => setDimming(false));
    await waitFor(() => expect(first()).toBe(SHAPE_RING));
    act(() => setDimming(true));
    await waitFor(() => expect(first()).toBe(SHAPE_VEIL));
    localStorage.clear();
  });

  it('adds nothing to the graph and sends nothing to its worker', async () => {
    const graph = { nodes: [...nodes], edges: [{ id: 'e', source: '7', target: '8' }] };
    const before = structuredClone(graph);
    const written = [
      vi.spyOn(graphDataManager, 'setGraphData'),
      vi.spyOn(graphDataManager, 'addNode'),
      vi.spyOn(graphDataManager, 'addEdge'),
      vi.spyOn(graphWorkerProxy, 'setGraphData'),
    ];
    const uploads = positions.version;
    const messages = worker.messages;
    const { container, unmount } = render(view(graph.nodes));
    act(() => markQuestion(link));
    await waitFor(() => expect(drawn(container)).toBe(1));
    unmount();
    expect(graph).toEqual(before);
    expect([graph.nodes.length, graph.edges.length]).toEqual([2, 1]);
    for (const write of written) expect(write).not.toHaveBeenCalled();
    expect(worker.messages).toBe(messages);
    expect(positions.version).toBe(uploads);
  });

  it('tells the panel which pages are not in view, and follows the nodes drawn', () => {
    const { rerender } = render(view());
    act(() => markQuestion(link));
    expect(useMarkStore.getState().notInView).toEqual(new Set());
    rerender(view(nodes.slice(0, 1)));
    expect(useMarkStore.getState().notInView).toEqual(new Set(['teapot']));
  });

  it('is mounted where the overview keeps the positions, with the nodes that are drawn', () => {
    const layer = /<OverviewLayer[\s\S]*<\/OverviewLayer>/.exec(graphManagerSource)?.[0];
    expect(layer).toContain('<CandidateMark nodes={typeFilteredNodes} nodeIdToIndexMap={nodeIdToIndexMap} />');
  });

  it('cannot be picked, and leaves nothing behind', async () => {
    const geometryGone = vi.spyOn(THREE.BufferGeometry.prototype, 'dispose');
    const materialGone = vi.spyOn(THREE.Material.prototype, 'dispose');
    const { container, unmount } = render(view());
    act(() => markQuestion(link));
    await waitFor(() => expect(drawn(container)).toBe(1));
    unmount();
    expect(geometryGone).toHaveBeenCalled();
    expect(materialGone).toHaveBeenCalled();
    expect(useMarkStore.getState().notInView).toBeNull();
  });
});
