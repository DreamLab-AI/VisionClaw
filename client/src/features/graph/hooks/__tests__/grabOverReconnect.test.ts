/** A page in the hand when the connection drops or the server refuses it: the grab ends here, and nothing of it goes out later. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook } from '@testing-library/react';
import * as THREE from 'three';

const ws = vi.hoisted(() => ({ ready: true, sent: [] as string[], status: new Set<(open: boolean) => void>(), refused: new Set<(data: unknown) => void>(), numbers: new Map([['7', 7]]) }));
vi.mock('../../../../store/websocketStore', () => ({
  webSocketService: { onConnectionStatusChange: (f: (open: boolean) => void) => { ws.status.add(f); f(ws.ready); return () => ws.status.delete(f); },
    on: (_: string, f: (data: unknown) => void) => { ws.refused.add(f); return () => ws.refused.delete(f); } },
}));
vi.mock('../../managers/graphDataManager', () => ({
  graphDataManager: {
    nodeIdMap: ws.numbers,
    webSocketService: { isReady: () => ws.ready, sendMessage: (type: string) => { ws.sent.push(type); } },
  },
}));

import { useGraphEventHandlers } from '../useGraphEventHandlers';

const connection = (open: boolean) => act(() => { ws.ready = open; ws.status.forEach((f) => f(open)); });
const pointer = (x: number) => ({
  stopPropagation: () => undefined, instanceId: 0, pointerId: 1, target: {}, pointer: new THREE.Vector2(x / 100, 0),
  nativeEvent: { offsetX: x, offsetY: 0 },
}) as never;

function setup() {
  const camera = new THREE.PerspectiveCamera();
  camera.position.z = 50;
  camera.updateMatrixWorld();
  const drag = { current: { isDragging: false, pointerDown: false, nodeId: null, instanceId: null } as Record<string, unknown> };
  const nodes = [{ id: '7', label: 'a', position: { x: 0, y: 0, z: 0 } }] as never;
  const dragging = vi.fn<(on: boolean) => void>(), selected = vi.fn();
  const mesh = { current: new THREE.InstancedMesh(undefined, undefined, 1) };
  const hook = renderHook(() => useGraphEventHandlers(mesh, drag as never, vi.fn(), null, nodes, camera, { width: 1, height: 1 }, null, vi.fn(), (on) => dragging(on), selected)); // a new callback each time, as in GraphCanvas
  const grab = () => { act(() => hook.result.current.handlePointerDown(pointer(0))); act(() => hook.result.current.handlePointerMove(pointer(20))); };
  return { ...hook, drag, dragging, selected, grab };
}

beforeEach(() => { vi.useFakeTimers(); ws.ready = true; ws.sent = []; ws.numbers.set('7', 7); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

it('ends with the connection, sends nothing on the next, and can begin again', () => {
  const { result, drag, dragging, selected, grab } = setup();
  grab();
  act(() => result.current.handlePointerMove(pointer(30))); // leaves an update waiting in the throttle
  expect(ws.sent).toContain('nodeDragStart');
  connection(false);
  expect(drag.current).toMatchObject({ isDragging: false, pointerDown: false, nodeId: null });
  expect(dragging).toHaveBeenLastCalledWith(false);
  ws.sent = [];
  connection(true);
  act(() => result.current.handlePointerMove(pointer(40))); // the button is still down
  act(() => { vi.advanceTimersByTime(5000); }); // the heartbeat's time
  act(() => result.current.handlePointerUp(pointer(40)));
  expect(ws.sent).toEqual([]);
  expect(selected).not.toHaveBeenCalled();
  grab();
  expect(ws.sent[0]).toBe('nodeDragStart');
});

it('ends a grab begun without a connection when there is one', () => {
  const { drag, grab } = setup();
  connection(false);
  grab();
  expect(drag.current.isDragging).toBe(true);
  connection(true);
  act(() => { vi.advanceTimersByTime(5000); });
  expect(drag.current.isDragging).toBe(false);
  expect(ws.sent).toEqual([]);
});

it('ends when the server refuses it, and not for another node or a pin', () => {
  const { result, drag, dragging, selected, grab } = setup();
  const refuse = (action: string, nodeId: number) => act(() => ws.refused.forEach((f) => f({ action, nodeId, requires: 'free_node' })));
  grab();
  refuse('nodeDragStart', 8);
  refuse('nodePin', 7);
  expect(drag.current.isDragging).toBe(true);
  act(() => result.current.handlePointerMove(pointer(30))); // leaves an update waiting in the throttle
  refuse('nodeDragStart', 7);
  expect(drag.current).toMatchObject({ isDragging: false, pointerDown: false, nodeId: null });
  expect(dragging).toHaveBeenLastCalledWith(false);
  ws.sent = [];
  act(() => result.current.handlePointerMove(pointer(40))); // the button is still down
  act(() => { vi.advanceTimersByTime(5000); });
  act(() => result.current.handlePointerUp(pointer(40)));
  expect(ws.sent).toEqual([]);
  expect(selected).not.toHaveBeenCalled();
  grab();
  expect(ws.sent[0]).toBe('nodeDragStart');
});

it.each([['has another number', 9], ['is gone', undefined]])('ends when the server refuses it and the page %s by now', (_, number) => {
  const { drag, grab } = setup();
  grab();
  if (number) ws.numbers.set('7', number); else ws.numbers.delete('7');
  act(() => ws.refused.forEach((f) => f({ action: 'nodeDragUpdate', nodeId: 7, requires: 'free_node' })));
  expect(drag.current.isDragging).toBe(false);
});

it('goes on over a render and a graph load while connected', () => {
  const { rerender, drag, grab } = setup();
  grab();
  rerender();
  expect(drag.current.isDragging).toBe(true);
});

it('sends the last place before the end, and nothing of the drag after it', () => {
  const { result, drag, grab } = setup();
  grab();
  act(() => result.current.handlePointerMove(pointer(30))); // leaves an update waiting in the throttle
  ws.sent = [];
  act(() => result.current.handlePointerUp(pointer(30)));
  expect(ws.sent).toEqual(['nodeDragUpdate', 'nodeDragEnd']);
  ws.numbers.set('7', 9); // the next press is on a node with another number
  act(() => result.current.handlePointerDown(pointer(0)));
  act(() => { vi.advanceTimersByTime(200); });
  expect(ws.sent).toEqual(['nodeDragUpdate', 'nodeDragEnd']);
  expect(drag.current.number).toBeUndefined();
});

it('sends nothing of a refused drag into the one begun right after it', () => {
  const { result, drag, grab } = setup();
  grab();
  act(() => result.current.handlePointerMove(pointer(30))); // leaves an update waiting in the throttle
  act(() => ws.refused.forEach((f) => f({ action: 'nodeDragUpdate', nodeId: 7, requires: 'free_node' })));
  ws.sent = [];
  act(() => result.current.handlePointerDown(pointer(0)));
  Object.assign(drag.current, { isDragging: true });
  act(() => { vi.advanceTimersByTime(200); });
  expect(ws.sent).toEqual([]);
});
