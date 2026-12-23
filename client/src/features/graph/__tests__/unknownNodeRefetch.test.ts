import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/**
 * A chunk naming a node this client does not know must lead to one topology refetch, and must
 * still be acknowledged. Real decoder, socket handler, manager and proxy; the worker is a stub
 * that, like the real one, takes the buffer away from the main thread.
 */
const h = vi.hoisted(() => ({ known: new Set<number>(), settings: {} as Record<string, unknown> }));

vi.mock('comlink', () => ({
  transfer: (value: unknown) => value,
  wrap: () => ({
    initialize: async () => undefined,
    setupSharedPositions: async () => undefined,
    setGraphData: async (g: { nodes: Array<{ id: string }> }) => {
      h.known = new Set(g.nodes.map((n) => Number(n.id)));
    },
    processBinaryFrame: async (buffer: ArrayBuffer) => {
      const taken = structuredClone(buffer, { transfer: [buffer] });
      const view = new DataView(taken);
      let unknown = 0;
      for (let at = 9; at + 52 <= taken.byteLength; at += 52) {
        if (!h.known.has(view.getUint32(at, true))) unknown++;
      }
      return { unknown };
    },
  }),
}));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { get: vi.fn() } }));
vi.mock('../../../store/settingsStore', () => ({
  useSettingsStore: { getState: () => ({ settings: h.settings }) },
}));
vi.stubGlobal('Worker', class { onerror = null; terminate() {} });

import { graphDataManager } from '../managers/graphDataManager';
import { graphWorkerProxy } from '../managers/graphWorkerProxy';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { processBinaryData } from '../../../store/websocket/binaryProtocol';

const get = unifiedApiClient.get as unknown as ReturnType<typeof vi.fn>;
const graph = (...ids: number[]) => ({
  nodes: ids.map((id) => ({ id: String(id), label: `n${id}`, position: { x: 1, y: 1, z: 1 } })),
  edges: [],
});
const serve = (...ids: number[]) => get.mockResolvedValue({ data: graph(...ids) });

function chunk(sequence: number, ...ids: number[]): ArrayBuffer {
  const buf = new ArrayBuffer(9 + ids.length * 52);
  const view = new DataView(buf);
  view.setUint8(0, 5);
  view.setUint32(1, sequence, true);
  ids.forEach((id, i) => view.setUint32(9 + i * 52, id, true));
  return buf;
}

describe('unknown nodes in the position stream', () => {
  const send = vi.fn();
  const receive = async (data: ArrayBuffer) => {
    await processBinaryData(data, () => ({ socket: { readyState: WebSocket.OPEN, send } as unknown as WebSocket }), vi.fn());
    await vi.advanceTimersByTimeAsync(0);
  };

  beforeEach(async () => {
    vi.useFakeTimers();
    h.settings = {};
    send.mockClear();
    await graphWorkerProxy.initialize();
    await graphDataManager.ensureWorkerReady();
    await graphDataManager.setGraphData(graph(1, 2));
    get.mockReset();
    serve(1, 2, 3);
  });
  afterEach(() => {
    graphDataManager.dispose();
    vi.useRealTimers();
  });

  it('one chunk with one unknown id causes exactly one refetch, and is acknowledged', async () => {
    await receive(chunk(8, 1, 2, 3));
    expect(send).toHaveBeenCalledTimes(1);
    expect(new DataView(send.mock.calls[0][0]).getUint32(9, true)).toBe(3);
    await vi.advanceTimersByTimeAsync(300_000);
    expect(get).toHaveBeenCalledTimes(1);
    expect(h.known.has(3)).toBe(true);
  });

  it('known ids cause none', async () => {
    await receive(chunk(1, 1, 2));
    await vi.advanceTimersByTimeAsync(300_000);
    expect(get).not.toHaveBeenCalled();
  });

  it('a node named once during the cooldown is fetched when it ends', async () => {
    await receive(chunk(1, 3));
    serve(1, 2, 3, 4);
    await receive(chunk(2, 4));
    expect(get).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(get).toHaveBeenCalledTimes(2);
    expect(h.known.has(4)).toBe(true);
  });

  it('waits longer each time a refetch changes nothing', async () => {
    serve(1, 2);
    for (let s = 0; s < 300; s++) {
      await receive(chunk(s, 99));
      await vi.advanceTimersByTimeAsync(1000);
    }
    // At 0, 60 and 180 s; the next is due at 420 s.
    expect(get).toHaveBeenCalledTimes(3);
  });

  it('leaves the subset alone while the user has the server remove nodes', async () => {
    h.settings = { nodeFilter: { enabled: true, serverRemove: true, filterByQuality: true } };
    await receive(chunk(1, 3));
    await vi.advanceTimersByTimeAsync(300_000);
    expect(get).not.toHaveBeenCalled();
  });
});
