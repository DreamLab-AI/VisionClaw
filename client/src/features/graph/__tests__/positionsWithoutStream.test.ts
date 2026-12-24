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

/** A V5 position frame: 9 header bytes, then 52 bytes a node with the id and position first. */
function frame(id: number, x: number, y: number, z: number): Uint8Array {
  const view = new DataView(new ArrayBuffer(9 + 52));
  view.setUint8(0, 5);
  view.setBigUint64(1, 1n, true);
  view.setUint32(9, id, true);
  [x, y, z].forEach((v, i) => view.setFloat32(13 + i * 4, v, true));
  return new Uint8Array(view.buffer);
}

describe('a position frame without shared memory', () => {
  it('is on screen once applied: nothing hands over the later steps of a tween', async () => {
    const { graphWorkerProxy } = await import('../managers/graphWorkerProxy');
    await graphWorkerProxy.initialize();
    await graphWorkerProxy.setGraphTopology(graph(1));
    await graphWorkerProxy.processBinaryFrame(frame(1, 20, 21, 22));
    expect(Array.from(graphWorkerProxy.getPositionsSync()!)).toEqual([20, 21, 22]);
  });
});
