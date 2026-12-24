import { afterEach, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook } from '@testing-library/react';

vi.mock('../../../services/nostrAuthService', () => ({ nostrAuth: { getCurrentUser: () => null, onAuthStateChanged: () => () => undefined } }));
vi.mock('../../graph/managers/graphDataManager', () => ({ graphDataManager: { nodeIdMap: new Map([['1', 1], ['5', 5]]) } }));

import { useRoomLink } from '../useRoomLink';
import { useRoomStore } from '../roomStore';

afterEach(cleanup);

it('tells the room the new number of the page selected, and nothing for a mere refresh', () => {
  const setSelected = vi.spyOn(useRoomStore.getState(), 'setSelected');
  renderHook(() => useRoomLink());
  const send = (type: string, detail: object) => act(() => { window.dispatchEvent(new CustomEvent(`visionclaw:${type}`, { detail })); });
  send('node-selected', { nodeId: '1' });
  send('node-updated', { nodeId: '1' });
  send('node-updated', { nodeId: '5', previousNodeId: '1' });
  expect(setSelected.mock.calls).toEqual([[1], [5]]);
});
