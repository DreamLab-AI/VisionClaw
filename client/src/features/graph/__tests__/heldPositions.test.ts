import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { GraphWorkerType } from '../workers/graph.worker';

/** The real worker class, reached through what it exposes to Comlink. */
const exposed = vi.hoisted(() => ({ api: null as unknown }));
vi.mock('comlink', () => ({
  expose: (api: unknown) => { exposed.api = api; },
  transfer: (value: unknown) => value,
}));

function v5(records: Array<[id: number, x: number]>): ArrayBuffer {
  const buf = new ArrayBuffer(9 + records.length * 52);
  const view = new DataView(buf);
  view.setUint8(0, 5);
  records.forEach(([id, x], i) => {
    view.setUint32(9 + i * 52, id, true);
    view.setFloat32(9 + i * 52 + 4, x, true);
  });
  return buf;
}

const graph = (...ids: number[]) => ({
  nodes: ids.map((id) => ({ id: String(id), label: `n${id}`, position: { x: 1, y: 1, z: 1 } })),
  edges: [],
});

describe('graph worker: positions that arrive before their node', () => {
  let api: GraphWorkerType;
  beforeAll(async () => {
    await import('../workers/graph.worker');
    api = exposed.api as GraphWorkerType;
    // The worker module is slow to import on a busy machine.
  }, 60_000);
  beforeEach(async () => { await api.setGraphData(graph()); });

  it('reports the unknown record, and the node starts where the stream put it', async () => {
    await api.setGraphData(graph(1));
    expect((await api.processBinaryFrame(v5([[1, 1], [2, 40]]))).unknown).toBe(1);

    await api.setGraphData(graph(1, 2));
    const next = await api.processBinaryFrame(v5([]));
    expect(next.unknown).toBe(0);
    expect(new Float32Array(next.positions!)[3]).toBe(40);
  });

  it('holds only the last position of a node streamed several times before the topology', async () => {
    await api.processBinaryFrame(v5([[7, 10]]));
    await api.processBinaryFrame(v5([[7, 20]]));
    await api.setGraphData(graph(7));
    const { positions } = await api.processBinaryFrame(v5([]));
    expect(new Float32Array(positions!)[0]).toBe(20);
  });
});
