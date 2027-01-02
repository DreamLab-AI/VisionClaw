import React from 'react';
import { render, cleanup, act } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as THREE from 'three';

const camera = new THREE.PerspectiveCamera();
const controls = {
  target: new THREE.Vector3(),
  update: vi.fn(),
  dispatchEvent: vi.fn(),
  addEventListener: vi.fn(),
  removeEventListener: vi.fn(),
};
vi.mock('@react-three/fiber', () => ({
  useThree: (pick: (s: unknown) => unknown) => pick({ camera, controls }),
  useFrame: () => {},
}));

import { RoomMarks } from '../RoomMarks';
import { focusInRoom } from '../roomFocus';
import { useRoomStore } from '../roomStore';

const positions = { current: new Float32Array([1, 2, 3, 4, 5, 6]) };
const loaded = new Map([['1', 0], ['2', 1]]);
const ada = { did: `did:nostr:${'a'.repeat(64)}`, name: 'Ada', surface: 'desk' as const, selected: 2, held: [1], candidate: null };

const marks = (drawn: string[]) => (
  <RoomMarks nodeIdToIndexMap={loaded} nodePositionsRef={positions} renderedNodeIds={new Set(drawn)} />
);
const flights = () => controls.dispatchEvent.mock.calls.length;

beforeEach(() => {
  controls.dispatchEvent.mockClear();
  useRoomStore.setState({ participants: [ada], heads: new Map(), offView: new Set() });
  // The fibre elements are not DOM elements, and React says so.
  vi.spyOn(console, 'error').mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('the marks in the graph', () => {
  it('tells the panel which pointed-at nodes this view leaves out, and does not fly to them', () => {
    const view = render(marks(['1']));
    expect([...useRoomStore.getState().offView]).toEqual([2]);
    act(() => focusInRoom({ node: 2 }));
    expect(flights()).toBe(0);
    act(() => focusInRoom({ node: 1 }));
    expect(flights()).toBeGreaterThan(0);

    view.rerender(marks(['1', '2']));
    expect(useRoomStore.getState().offView.size).toBe(0);
  });

  it('shows the headset bands on the helmet and reuses it as the wearer moves', () => {
    const did = 'did:nostr:' + 'b'.padStart(64, '0'); // mark 7, crown and three bands
    const roundRect = vi.fn();
    const context = {
      roundRect, scale: vi.fn(), beginPath: vi.fn(), fill: vi.fn(), stroke: vi.fn(),
      fillText: vi.fn(), measureText: () => ({ width: 22 }),
    };
    vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValueOnce(context as unknown as CanvasRenderingContext2D);
    useRoomStore.setState({
      participants: [{ ...ada, surface: 'headset', did, held: [], selected: null }],
      heads: new Map([[did, [1, 2, 3]]]),
    });
    render(marks([]));
    const bands = () => roundRect.mock.calls.filter(([, , width, height]) => width === 22 && height === 4);
    expect(bands()).toHaveLength(3);
    act(() => useRoomStore.setState({ heads: new Map([[did, [4, 5, 6]]]) }));
    expect(bands()).toHaveLength(3);
  });

  it('leaves nothing behind when the graph goes', () => {
    const dropped = vi.spyOn(THREE.SpriteMaterial.prototype, 'dispose');
    const view = render(marks(['1', '2']));
    view.rerender(marks([]));
    expect(useRoomStore.getState().offView.size).toBe(2);
    view.unmount();
    // Two marks, a ring and a name each.
    expect(dropped).toHaveBeenCalledTimes(4);
    expect(useRoomStore.getState().offView.size).toBe(0);
    focusInRoom({ node: 1 });
    expect(flights()).toBe(0);
  });
});
