/** The outline of a hull is drawn at its own stored strength, not at the fill's (ADR-2272). */
import React from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, render } from '@testing-library/react';
import * as THREE from 'three';

const seen = vi.hoisted(() => ({
  frames: [] as Array<() => void>,
  outline: null as null | { uOpacity: { value: number } },
}));

vi.mock('@react-three/fiber', () => ({
  useFrame: (cb: () => void) => { seen.frames.push(cb); },
  useThree: () => ({ size: { width: 100, height: 100 }, camera: new THREE.PerspectiveCamera() }),
}));
vi.mock('../../overview/useOverviewMaterial', () => ({
  useOverviewMaterial: (_geometry: unknown, uniforms: { uOpacity: { value: number } }) => { seen.outline = uniforms; return null; },
}));

import { ClusterHulls } from '../ClusterHulls';

afterEach(() => { cleanup(); seen.frames.length = 0; seen.outline = null; });

it('hands the outline pass the outline strength', () => {
  render(
    <ClusterHulls
      nodes={[]}
      nodePositionsRef={{ current: null }}
      nodeIdToIndexMap={new Map()}
      settings={{ visualisation: { clusterHulls: { enabled: true, opacity: 0.02, outlineOpacity: 0.7 } } } as never}
    />,
  );
  for (const frame of seen.frames) frame();
  expect(seen.outline!.uOpacity.value).toBe(0.7);
});
