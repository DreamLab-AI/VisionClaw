/** Edge Reflection sets the tubes' index of refraction, also on the mesh that replaces a full one. */
import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render } from '@testing-library/react';
import type * as THREE from 'three';

vi.mock('@react-three/fiber', () => ({ useFrame: () => {} }));
const made = vi.hoisted(() => ({ materials: [] as unknown[] }));
vi.mock('../../../../rendering/materials/GlassEdgeMaterial', async (orig) => {
  const real = await orig<typeof import('../../../../rendering/materials/GlassEdgeMaterial')>();
  return { ...real, createGlassEdgeMaterial: (...a: Parameters<typeof real.createGlassEdgeMaterial>) => {
    const result = real.createGlassEdgeMaterial(...a);
    made.materials.push(result.material);
    return result;
  } };
});

import { GlassEdges, type GlassEdgesHandle } from '../GlassEdges';
import { useSettingsStore } from '../../../../store/settingsStore';

const newest = () => made.materials[made.materials.length - 1] as THREE.MeshPhysicalMaterial;
const setIor = (ior: number) => act(() => {
  const s = useSettingsStore.getState();
  const settings = { ...s.settings, visualisation: { ...s.settings.visualisation, gemMaterial: { ior } } };
  useSettingsStore.setState({ settings, partialSettings: settings, loadedPaths: new Set(['visualisation.gemMaterial', 'visualisation.gemMaterial.ior']) } as never);
});

describe('Edge Reflection', () => {
  afterEach(() => cleanup());

  it('reaches the tubes, and stays when they outgrow their mesh', () => {
    setIor(1.9);
    const ref = React.createRef<GlassEdgesHandle>();
    render(<GlassEdges ref={ref} pointsRef={{ current: [] }} pointsVersion={0} settings={{}} />);
    expect(newest().ior).toBe(1.9);
    setIor(2.2);
    expect(newest().ior).toBe(2.2);

    const before = made.materials.length;
    act(() => ref.current!.updatePoints(Array.from({ length: 6 * 3000 }, (_, i) => i)));
    expect(made.materials.length, 'a larger mesh').toBeGreaterThan(before);
    expect(newest().ior).toBe(2.2);
  });
});
