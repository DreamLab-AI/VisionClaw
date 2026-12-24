import { beforeAll, describe, expect, it, vi } from 'vitest';

/**
 * Without shared memory (a page that is not cross-origin isolated, such as plain HTTP on a LAN
 * address) the renderer reads the array the worker last handed over. A visitor whose stream is
 * refused never gets a frame, so the topology and the placed snapshots must hand it over too.
 */
const exposed = vi.hoisted(() => ({ api: null as unknown }));
vi.mock('comlink', () => ({
  expose: (api: unknown) => { exposed.api = api; },
  transfer: (value: unknown) => value,
  wrap: () => exposed.api,
}));
vi.stubGlobal('Worker', class { onerror = null; terminate = vi.fn(); });
vi.stubGlobal('crossOriginIsolated', false);

const graph = (...ids: number[]) => ({
  nodes: ids.map((id) => ({ id: String(id), label: `n${id}`, position: { x: id, y: 2, z: 3 } })),
  edges: [],
});

describe('positions without shared memory and without a stream', () => {
  let proxy: typeof import('../managers/graphWorkerProxy')['graphWorkerProxy'];
  beforeAll(async () => {
    await import('../workers/graph.worker');
    ({ graphWorkerProxy: proxy } = await import('../managers/graphWorkerProxy'));
    await proxy.initialize();
  }, 60_000);

  it('the graph can be drawn as soon as its topology is in', async () => {
    expect(proxy.getPositionsSync()).toBeNull();
    await proxy.setGraphTopology(graph(5, 9));
    expect(Array.from(proxy.getPositionsSync()!)).toEqual([5, 2, 3, 9, 2, 3]);
  });

  it('a later snapshot moves the nodes it names and ignores the ones it does not know', async () => {
    await proxy.placeNodes(['9', '77'], new Float32Array([40, 41, 42, 1, 1, 1]));
    expect(Array.from(proxy.getPositionsSync()!)).toEqual([5, 2, 3, 40, 41, 42]);
  });
});
