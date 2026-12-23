import React from 'react';
import { render } from '@testing-library/react';
import * as THREE from 'three';
import { afterEach, expect, it, vi } from 'vitest';

const three = vi.hoisted(() => ({ state: {} as Record<string, unknown> }));
vi.mock('@react-three/fiber', () => ({
  useThree: (pick: (s: Record<string, unknown>) => unknown) => pick(three.state),
}));

import { KeepView } from '../KeepView';
import { holdView, releaseView, trackCamera } from '../../state/heldView';

afterEach(releaseView);

it('puts the held camera back once, even when the graph released the view before the controls came', () => {
  const stop = trackCamera(() => ({ position: [1, 2, 3], target: [4, 5, 6] }));
  holdView();
  stop();
  const camera = new THREE.PerspectiveCamera();
  const controls = { target: new THREE.Vector3(), update: vi.fn() };
  three.state = { camera, controls: null, invalidate: vi.fn() };
  const { rerender } = render(<KeepView />);
  releaseView();
  three.state = { ...three.state, controls };
  rerender(<KeepView />);
  expect(camera.position.toArray()).toEqual([1, 2, 3]);
  expect(controls.target.toArray()).toEqual([4, 5, 6]);

  camera.position.set(9, 9, 9);
  three.state = { ...three.state, controls: { ...controls } };
  rerender(<KeepView />);
  expect(camera.position.toArray()).toEqual([9, 9, 9]);
});
