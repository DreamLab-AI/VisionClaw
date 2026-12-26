/** The shared step moves the particles and the wisps; painting the fog is left to whoever draws it. */
import { expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';

const made = vi.hoisted(() => {
  const one = () => ({ update: vi.fn(), dispose: vi.fn() });
  return { particles: one(), wisps: one(), atmosphere: one() };
});
vi.mock('../../wasm/scene-effects-bridge', () => ({
  initSceneEffects: async () => ({
    createParticleField: () => made.particles, createWispField: () => made.wisps, createAtmosphereField: () => made.atmosphere,
  }),
}));

import { useWasmSceneEffects } from '../useWasmSceneEffects';

it('moves particles and wisps, and paints no fog', async () => {
  const { result } = renderHook(() => useWasmSceneEffects());
  await waitFor(() => expect(result.current.ready).toBe(true));
  result.current.update(0.02, 1, 2, 3, 2);
  expect(made.particles.update).toHaveBeenCalledWith(0.04, 1, 2, 3);
  expect(made.wisps.update).toHaveBeenCalledWith(0.02, 1, 2, 3);
  expect(made.atmosphere.update).not.toHaveBeenCalled();
});
