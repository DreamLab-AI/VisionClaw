import React from 'react';
import { act, render, renderHook, waitFor } from '@testing-library/react';
import * as THREE from 'three';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: (e: unknown) => e,
}));
vi.mock('../../store/settingsStore', () => {
  const state = { settings: {}, initialize: vi.fn().mockResolvedValue(undefined) };
  return {
    useSettingsStore: Object.assign(() => state, { getState: () => state, subscribe: () => () => undefined }),
    settingsStoreUtils: { getSectionPaths: () => [] },
  };
});
vi.mock('../../services/nostrAuthService', () => ({
  nostrAuth: { isDevMode: () => true, getCurrentUser: () => null, followOtherTabs: () => false },
}));
vi.mock('../../features/graph/managers/graphWorkerProxy', () => ({
  graphWorkerProxy: {
    initialize: vi.fn().mockResolvedValue(undefined),
    isReady: () => true,
    isInitRequested: () => true,
    setGraphTopology: vi.fn().mockResolvedValue(undefined),
    processBinaryFrame: vi.fn().mockResolvedValue(0),
  },
}));
const { rest } = vi.hoisted(() => ({ rest: vi.fn() }));
vi.mock('../../features/graph/managers/dataManager/restClient', () => ({
  fetchGraphData: rest,
  scheduleEmptyDataRetry: vi.fn(),
}));

import AppInitializer from '../AppInitializer';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';
import { useWebSocketStore } from '../../store/websocketStore';
import { useGraphEventHandlers } from '../../features/graph/hooks/useGraphEventHandlers';

class StubSocket extends EventTarget {
  static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
  static latest: StubSocket;
  readyState = StubSocket.CONNECTING;
  onopen: ((e: Event) => void) | null = null;
  onmessage: ((e: MessageEvent) => void) | null = null;
  sent: unknown[] = [];
  constructor() { super(); StubSocket.latest = this; }
  send(data: unknown) { this.sent.push(data); }
  close() { this.readyState = StubSocket.CLOSED; }
  open() { this.readyState = StubSocket.OPEN; this.onopen?.(new Event('open')); this.dispatchEvent(new Event('open')); }
  receive(message: object) { this.onmessage?.(new MessageEvent('message', { data: JSON.stringify(message) })); }
}

const nodes = [{ id: '7', label: 'seven', position: { x: 1, y: 2, z: 3 } }, { id: '8', label: 'eight', position: { x: 4, y: 5, z: 6 } }];

async function start() {
  const onInitialized = vi.fn();
  render(<AppInitializer onInitialized={onInitialized} onError={vi.fn()} />);
  await waitFor(() => expect(StubSocket.latest).toBeDefined());
  await act(async () => { StubSocket.latest.open(); });
  return onInitialized;
}

describe('AppInitializer', () => {
  beforeEach(async () => {
    vi.stubGlobal('WebSocket', StubSocket);
    StubSocket.latest = undefined as unknown as StubSocket;
    rest.mockReset();
    await graphDataManager.setGraphData({ nodes: [], edges: [] });
  });
  afterEach(() => {
    useWebSocketStore.getState()._reset();
    vi.unstubAllGlobals();
  });

  it('keeps the graph the socket pushed when the REST load is refused', async () => {
    let refuse!: (e: Error) => void;
    rest.mockReturnValue(new Promise((_, reject) => { refuse = reject; }));
    const onInitialized = await start();
    await waitFor(() => expect(rest).toHaveBeenCalled());
    StubSocket.latest.receive({ type: 'initialGraphLoad', nodes, edges: [] });
    refuse(new Error('HTTP 500'));
    await waitFor(() => expect(onInitialized).toHaveBeenCalled());
    expect(graphDataManager.nodeIdMap.size).toBe(2);
  });

  it('sends a drag as text frames only', async () => {
    rest.mockResolvedValue({ nodes, edges: [] });
    const onInitialized = await start();
    await waitFor(() => expect(onInitialized).toHaveBeenCalled());
    const socket = StubSocket.latest;
    act(() => socket.receive({ type: 'connection_established' }));
    socket.sent = [];

    const drag = { current: { pointerDown: false, isDragging: false } as Record<string, unknown> };
    const camera = new THREE.PerspectiveCamera(75, 1, 0.1, 1000);
    camera.position.set(0, 0, 50);
    camera.updateMatrixWorld();
    const { result, unmount } = renderHook(() => useGraphEventHandlers(
      { current: {} as THREE.InstancedMesh }, drag, vi.fn(), { nodes, edges: [] }, nodes as never,
      camera, { width: 100, height: 100 }, {}, vi.fn(),
    ));
    const event = (x: number) => ({
      stopPropagation: vi.fn(), instanceId: 0, pointerId: 1, target: {},
      nativeEvent: { offsetX: x, offsetY: 0 }, pointer: new THREE.Vector2(x / 100, 0),
    }) as never;
    await act(async () => { result.current.handlePointerDown(event(0)); });
    for (const x of [10, 20, 30]) {
      await act(async () => { result.current.handlePointerMove(event(x)); });
      await new Promise(r => setTimeout(r, 120));
    }
    await act(async () => { result.current.handlePointerUp(event(30)); });
    // Longer than the 200 ms the removed binary batch waited before it was sent.
    await new Promise(r => setTimeout(r, 300));
    unmount();

    const types = socket.sent.map(f => (typeof f === 'string' && f !== 'ping' ? JSON.parse(f).type : typeof f));
    expect(new Set(types)).toEqual(new Set(['nodeDragStart', 'nodeDragUpdate', 'nodeDragEnd']));
  });
});
