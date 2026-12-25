/**
 * InstancedLabels on hand-driven frames (ADR-2186): what is drawn at overview,
 * for a selected node, and while the camera moves.
 */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const subs = new Set<React.MutableRefObject<() => void>>();
const camera = new THREE.PerspectiveCamera(50, 1600 / 900, 0.1, 1e5);
vi.mock('@react-three/fiber', () => ({
  useThree: () => ({ camera, size: { width: 1600, height: 900 }, gl: { domElement: document.createElement('canvas') } }),
  useFrame: (cb: () => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { subs.add(ref); return () => { subs.delete(ref); }; }, []);
  },
}));

const live = vi.hoisted(() => ({ geometry: null as unknown }));
vi.mock('../../../../rendering/text/createTextMaterial', () => ({
  createTextUniforms: () => ({ uAtlas: { value: null }, uCamRight: { value: new THREE.Vector3() }, uCamUp: { value: new THREE.Vector3() } }),
  createTslTextMaterial: async (_u: unknown, geometry: unknown) => { live.geometry = geometry; return new THREE.MeshBasicMaterial(); },
}));
// jsdom has no 2D canvas: every glyph half an em wide, its char code as the u coordinate.
vi.mock('../../../../rendering/text/GlyphAtlas', () => ({
  createGlyphAtlas: () => ({
    texture: null, lineHeight: 1.1,
    metrics: { get: (c: string) => ({ u: c.codePointAt(0), v: 0, w: 0.02, h: 0.05, emW: 0.4, emH: 1.1, advance: 0.5, xOffset: 0, yOffset: 0 }) },
  }),
}));

// Under react-dom the mesh ref is an element without userData.
vi.mock('../../../../rendering/renderFaults', async (orig) => ({
  ...(await orig<typeof import('../../../../rendering/renderFaults')>()), onRenderFault: () => {}, onPipelineError: () => {},
}));

const reserved = vi.hoisted(() => ({ box: null as null | { left: number; right: number; top: number; bottom: number }, agents: false, labels: [] as number[][], layouts: 0 }));
vi.mock('../../../bots/nameplateTier', () => ({
  reserveFocusLabel: (b: typeof reserved.box) => { reserved.box = b; },
  nameplatesStand: () => reserved.agents,
  reserveLabelsBegin: () => { reserved.labels = []; },
  reserveLabel: (...b: number[]) => { reserved.labels.push(b); },
  reserveLabelsEnd: () => { reserved.layouts++; },
}));

import { InstancedLabels, buildLabelLines, titleColor } from '../InstancedLabels';
import { groupNames } from '../../overview/groupNames';
import { highlightMask, HIGHLIGHT_SELECTED } from '../../state/highlightMask';
import type { Node as GraphNode } from '../../managers/graphDataManager';

const NODES = [-60, 0, 60].map((x, i) => ({
  id: String(i), label: `Title${i}`, position: { x, y: 0, z: 0 }, metadata: { source_domain: 'robotics', quality: 0.8 },
}) as unknown as GraphNode);
const indexMap = new Map(NODES.map((n, i) => [String(n.id), i]));
const positions = { current: Float32Array.from([-60, 0, 0, 0, 0, 0, 60, 0, 0]) };
let now = 1000;

function drawn(): string {
  const g = live.geometry as THREE.InstancedBufferGeometry;
  const uv = g.getAttribute('aUVRect');
  let out = '';
  for (let i = 0; i < g.instanceCount; i++) out += String.fromCodePoint(uv.getX(i));
  return out;
}
const tick = (ms = 300) => { now += ms; act(() => { subs.forEach((s) => s.current()); }); };

async function mount(enableLabels = true): Promise<void> {
  await act(async () => {
    render(
      <InstancedLabels
        nodes={NODES} nodeIdToIndexMap={indexMap} nodePositionsRef={positions} labelPositionsRef={{ current: [] }}
        settings={{ visualisation: { graphs: { knowledge: { labels: { enableLabels, showMetadata: true } } } } }}
        graphMode="knowledge_graph" perNodeVisualModeMap={new Map()} connectionCountMap={new Map()} hierarchyMap={new Map()}
        graphTypeVisuals={undefined} nodeSizes={{ shared: 0.4, largestSet: 1, largestMode: null }} distances={null}
      />,
    );
  });
  tick(); tick();
}

describe('InstancedLabels', () => {
  beforeEach(() => {
    now = 1000;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
    camera.position.set(0, 0, 200); camera.lookAt(0, 0, 0); camera.updateMatrixWorld();
    highlightMask.setIndexResolver(() => indexMap);
    highlightMask.clearAll();
  });
  afterEach(() => { cleanup(); groupNames.set([]); vi.restoreAllMocks(); subs.clear(); });

  it('draws titles only at overview', async () => {
    await mount();
    expect(drawn().match(/Title\d/g)?.sort()).toEqual(['Title0', 'Title1', 'Title2']);
    expect(drawn()).not.toContain('link');
    expect(drawn()).not.toContain('robotics');
  });

  it('adds the metadata lines to a selected node only', async () => {
    await mount();
    highlightMask.setEmphasis('selection', HIGHLIGHT_SELECTED, ['1']);
    tick();
    expect(drawn().match(/link/g)).toHaveLength(1);
    expect(drawn().startsWith('Title1')).toBe(true);
  });

  it('keeps the lowest detail line of a selected node above the node', async () => {
    await mount();
    highlightMask.setEmphasis('selection', HIGHLIGHT_SELECTED, ['1']);
    tick();
    const g = live.geometry as THREE.InstancedBufferGeometry;
    const nodeY = positions.current[1];
    const n = drawn().indexOf('Title', 1) > 0 ? drawn().indexOf('Title', 1) : g.instanceCount;
    const bottoms = Array.from({ length: n }, (_, i) => g.getAttribute('aLabelPos').getY(i) + g.getAttribute('aLocalOffset').getY(i));
    expect(Math.min(...bottoms)).toBeGreaterThan(nodeY);
  });

  it('reserves the space of the selected node\'s block, also while the camera moves', async () => {
    await mount();
    expect(reserved.box).toBeNull();
    highlightMask.setEmphasis('selection', HIGHLIGHT_SELECTED, ['1']);
    tick();
    const still = { ...reserved.box! };
    expect((still.left + still.right) / 2).toBeCloseTo(800);
    expect(still.bottom).toBeLessThan(450); // the node stands at 800, 450
    expect(still.bottom - still.top).toBeGreaterThan(20);
    camera.position.set(30, 0, 100); camera.updateMatrixWorld();
    tick(16); // no new layout yet
    expect((reserved.box!.left + reserved.box!.right) / 2).toBeLessThan(700);
    expect(reserved.box!.bottom - reserved.box!.top).toBeCloseTo((still.bottom - still.top) * 200 / Math.hypot(30, 100), -1);
    highlightMask.clearAll();
    tick(); tick();
    expect(reserved.box).toBeNull();
  });

  it('tells the agents\' names where its labels stand, once a layout and only while there are any', async () => {
    reserved.layouts = 0; reserved.labels = [];
    await mount();
    expect(reserved.layouts).toBe(0);
    reserved.agents = true;
    tick();
    expect(reserved.layouts).toBe(1);
    expect(reserved.labels.length).toBeGreaterThan(0);
    for (const [x0, y0, x1, y1] of reserved.labels) { expect(x1).toBeGreaterThan(x0); expect(y1).toBeGreaterThan(y0); }
    tick(16); // no new layout yet
    expect(reserved.layouts).toBe(1);
    reserved.agents = false;
  });

  it('keeps one object for the space it reserves', async () => {
    await mount();
    highlightMask.setEmphasis('selection', HIGHLIGHT_SELECTED, ['1']);
    tick();
    const first = reserved.box;
    tick(16);
    expect(first).not.toBeNull();
    expect(reserved.box).toBe(first);
    highlightMask.clearAll();
  });

  it('keeps the glyphs drawn, on their nodes, through a camera move', async () => {
    await mount();
    const g = live.geometry as THREE.InstancedBufferGeometry;
    const before = g.instanceCount;
    expect(before).toBeGreaterThan(0);
    for (let i = 0; i < 20; i++) {
      camera.position.x += 5;
      positions.current[0] = -60 - i;
      tick(16);
      expect(g.instanceCount).toBe(before);
    }
    const at = Array.from({ length: before }, (_, i) => g.getAttribute('aLabelPos').getX(i));
    expect(at).toContain(-79);
    positions.current[0] = -60;
  });

  it('draws community names in their colour, with node labels on or off', async () => {
    groupNames.set([{ id: 7, text: 'Robotics', color: '#ff0000', x: 0, y: 40, z: 0 }]);
    await mount(false);
    expect(drawn()).toBe('Robotics');
    expect((live.geometry as THREE.InstancedBufferGeometry).getAttribute('aColor').getX(0)).toBe(1);
    cleanup();
    await mount(true);
    expect(drawn()).toContain('Robotics');
    expect(drawn()).toContain('Title1');
  });

  it('draws the line under a community name when it has one', async () => {
    groupNames.set([{ id: 7, text: 'Robotics', detail: 'AI 60%', color: '#ff0000', x: 0, y: 40, z: 0 }]);
    await mount(false);
    expect(drawn()).toBe('RoboticsAI 60%');
  });

  it('titles are near-white unless the user picked a colour', () => {
    expect(titleColor(undefined)).toBe('#F2F5F8');
    expect(titleColor('#676565')).toBe('#F2F5F8');
    expect(titleColor('#ff0000')).toBe('#ff0000');
  });
});

describe('the lines under an ontology name', () => {
  const lines = (metadata: object) => buildLabelLines(
    { id: '1', label: 'Robot', position: { x: 0, y: 0, z: 0 }, metadata } as unknown as GraphNode,
    'ontology', 'Robot', '#fff', 1, 0.5, true, new Map(), new Map(), null,
  ).map((l) => l.text);
  it('gives depth and instances only when the server sent them', () => {
    expect(lines({}).join(' ')).not.toMatch(/Depth|instance/);
    expect(lines({ depth: 2 })).toContain('↳ Depth 2');
    expect(lines({ depth: 0, instanceCount: 1 })).toContain('↳ Depth 0 · 1 instance');
  });
});

describe('the lines under an agent name', () => {
  const lines = (metadata: object) => buildLabelLines(
    { id: '1', label: 'Coder', position: { x: 0, y: 0, z: 0 }, metadata } as unknown as GraphNode,
    'agent', 'Coder', '#fff', 1, 0.5, true, new Map(), new Map(), null,
  ).map((l) => l.text);
  it('gives health, tokens and tasks only when the server sent them', () => {
    expect(lines({ agentType: 'coder', status: 'active' })).toEqual(['CODER', '\u25CF Active']);
    expect(lines({ agentType: 'coder', status: 'active', health: 90, tokenRate: 0, tasksActive: 1 }))
      .toEqual(['CODER', '\u25CF Active  \u2665 90%', '\u26A1 0 tok/min \u00B7 1 task']);
  });
});
