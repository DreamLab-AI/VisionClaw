/** The halo batch as mounted: when the ring is rebuilt, what it holds, and that it grows. */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

type FrameSub = { cb: React.MutableRefObject<() => void>; prio: number };
const frameSubs = new Set<FrameSub>();
vi.mock('@react-three/fiber', () => ({
  useThree: () => ({ size: { width: 1280, height: 900 } }),
  useFrame: (cb: () => void, prio = 0) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => {
      const sub = { cb: ref, prio };
      frameSubs.add(sub);
      return () => { frameSubs.delete(sub); };
    }, [prio]);
  },
}));
const geometries: THREE.InstancedBufferGeometry[] = [];
vi.mock('../../../../rendering/materials/OverviewNodeMaterial', async (orig) => {
  const real = await orig<typeof import('../../../../rendering/materials/OverviewNodeMaterial')>();
  return {
    ...real,
    createTslOverviewNodeMaterial: async (_u: unknown, geometry: THREE.InstancedBufferGeometry) => {
      geometries.push(geometry);
      return new THREE.MeshBasicMaterial();
    },
  };
});
vi.mock('../useRenderFaultWatch', () => ({ useRenderFaultWatch: () => {} }));

import { OverviewNodes } from '../OverviewNodes';
import { setOverviewPositions } from '../overviewLive';
import { NodePositionTexture } from '../nodePositionTexture';
import { highlightMask, HIGHLIGHT_SELECTED, HIGHLIGHT_FOCUS_NEIGHBOUR } from '../../state/highlightMask';
import type { GemNodesHandle } from '../../components/GemNodes';

const ids = new Map(Array.from({ length: 200 }, (_, i) => [String(i), i]));
function population(from: number, to: number) {
  const state = { count: to - from, memberVersion: 1 };
  const renderIndex = Int32Array.from({ length: to - from }, (_, i) => from + i);
  const colors = new Float32Array((to - from) * 3).fill(0.5);
  const ref = { current: { getOverviewSource: () => ({ renderIndex, colors, count: state.count, colorVersion: 1, memberVersion: state.memberVersion }) } as unknown as GemNodesHandle };
  return { ref, state, renderIndex };
}
const style = { spriteSizePx: 6, nodeSize: 1, greyoutOpacity: 0.1, background: '#000000', halo: true };
const tick = () => act(() => { for (const s of [...frameSubs].sort((a, b) => a.prio - b.prio)) s.cb.current(); });
const settle = () => act(async () => { await Promise.resolve(); });
const halo = () => geometries.filter((g) => g.getAttribute('aIndex').count < 4096).at(-1)!;
const column = (name: string, per = 1) => [...(halo().getAttribute(name).array as Float32Array).slice(0, halo().instanceCount * per)];

describe('the halo batch', () => {
  beforeEach(() => {
    geometries.length = 0; frameSubs.clear(); setOverviewPositions(true);
    highlightMask.clearAll(); highlightMask.setIndexResolver(() => ids);
  });
  afterEach(() => { cleanup(); setOverviewPositions(false); highlightMask.clearAll(); });

  async function mount(props: Partial<React.ComponentProps<typeof OverviewNodes>> = {}) {
    const sprites = population(0, 100);
    const others = population(100, 120);
    const positions = new NodePositionTexture();
    const el = (s: typeof style) => <OverviewNodes positions={positions} sourceRef={sprites.ref} otherSourceRefs={[others.ref]} style={s} {...props} />;
    const view = render(el(style));
    await settle(); tick();
    return { sprites, others, restyle: async (s: typeof style) => { view.rerender(el(s)); await settle(); tick(); } };
  }

  it('drops the glow at once when it is switched off, keeping a black ring-only entry', async () => {
    const { restyle } = await mount();
    act(() => { highlightMask.setEmphasis('sel', HIGHLIGHT_SELECTED, ['3']); highlightMask.setEmphasis('near', HIGHLIGHT_FOCUS_NEIGHBOUR, ['4']); });
    tick();
    expect(column('aIndex')).toEqual([3, 4]);
    expect(column('aSize').every((v) => v > 0)).toBe(true);
    await restyle({ ...style, halo: false });
    expect(column('aIndex')).toEqual([3]);
    expect(column('aSize')).toEqual([0]);
    expect(column('aColor', 3)).toEqual([0, 0, 0]);
  });

  it('forgets the ring of a gem node that is no longer drawn', async () => {
    const { others } = await mount();
    act(() => highlightMask.setEmphasis('sel', HIGHLIGHT_SELECTED, ['119']));
    tick();
    expect(column('aIndex')).toEqual([119]);
    others.state.count = 19;
    tick();
    expect(column('aIndex')).toEqual([]);
  });

  it('follows the members of a population that change at the same count', async () => {
    const { others } = await mount();
    act(() => highlightMask.setEmphasis('sel', HIGHLIGHT_SELECTED, ['119']));
    tick();
    expect(column('aIndex')).toEqual([119]);
    others.renderIndex[19] = 150;
    others.state.memberVersion++;
    tick();
    expect(column('aIndex')).toEqual([]);
  });

  it('grows past its first 64 and then holds every entry', async () => {
    await mount();
    const first = halo();
    act(() => highlightMask.setEmphasis('near', HIGHLIGHT_FOCUS_NEIGHBOUR, Array.from({ length: 90 }, (_, i) => String(i))));
    tick();
    // The batch that is too small is never asked to draw more than it holds.
    expect(first.instanceCount).toBeLessThanOrEqual(first.getAttribute('aIndex').count);
    await settle(); tick(); await settle(); tick();
    expect(halo().getAttribute('aIndex').count).toBe(128);
    expect(halo().instanceCount).toBe(90);
    expect(column('aIndex').at(-1)).toBe(89);
  });
});
