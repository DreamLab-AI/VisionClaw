import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

/** With shared memory a placed snapshot glides, because the renderer sees every step (ADR-2251). */
const exposed = vi.hoisted(() => ({ api: null as unknown }));
vi.mock('comlink', () => ({
  expose: (api: unknown) => { exposed.api = api; },
  transfer: (value: unknown) => value,
  wrap: () => exposed.api,
}));

type Worker = import('../workers/graph.worker').GraphWorkerType;

describe('placing nodes with shared memory', () => {
  let worker: Worker;
  const shared = new Float32Array(new SharedArrayBuffer(64));
  beforeAll(async () => {
    await import('../workers/graph.worker');
    worker = exposed.api as Worker;
    await worker.setupSharedPositions(shared.buffer as SharedArrayBuffer);
    await worker.setGraphData({ nodes: [{ id: '9', label: 'n', position: { x: 1, y: 2, z: 3 } }], edges: [] });
  }, 60_000);
  afterEach(() => vi.useRealTimers());

  const to = (x: number) => worker.placeNodes(['9'], new Float32Array([x, 2, 3]));

  it('moves there over time, not at once', async () => {
    vi.useFakeTimers();
    await to(11);
    expect(shared[0]).toBe(1);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(shared[0]).toBeCloseTo(11, 1);
  });

  it('moves at once, and stays, with tweening off', async () => {
    await worker.setTweeningSettings({ enabled: false });
    await to(21);
    expect(shared[0]).toBe(21);
    await worker.tick(0.016);
    expect(shared[0]).toBe(21);
  });

  it('leaves a pinned node where it is', async () => {
    await worker.pinNode(9);
    await to(31);
    expect(shared[0]).toBe(21);
  });
});
