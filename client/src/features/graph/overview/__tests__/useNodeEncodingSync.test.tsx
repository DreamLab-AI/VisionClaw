/** The sync takes the first analytics buffer on the frame it exists, then samples on its cadence. */
import { useEffect, useRef } from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { renderHook } from '@testing-library/react';

let frame: () => void = () => {};
vi.mock('@react-three/fiber', () => ({
  useFrame: (cb: () => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { frame = () => ref.current(); }, []);
  },
}));
vi.mock('../../../../store/settingsStore', () => ({
  useSettingsStore: (sel: (s: { get: () => undefined }) => unknown) => sel({ get: () => undefined }),
}));

import { useNodeEncodingSync } from '../useNodeEncodingSync';
import { nodeAnalyticsStore } from '../../../analytics/store/nodeAnalyticsStore';
import { ANALYTICS_COMMUNITY_OFFSET, ANALYTICS_STRIDE } from '../../../analytics/analyticsLayout';
import { setSharedNodeIdToIndexMap } from '../../contexts/NodePositionContext';
import { communityColours } from '../../state/groupColours';

describe('useNodeEncodingSync', () => {
  afterEach(() => { communityColours.clear(); vi.restoreAllMocks(); });

  it('colours communities on the frame the first buffer arrives, and samples every 30 frames after', () => {
    const map = new Map([['1', 0], ['2', 1]]);
    setSharedNodeIdToIndexMap(map);
    let buffer: Float32Array | null = null;
    const read = vi.spyOn(nodeAnalyticsStore, 'getIndexedBuffer').mockImplementation(() => buffer);
    renderHook(() => useNodeEncodingSync({ nodes: [], nodeIdToIndexMap: map, connectionCountMap: new Map(), hierarchyMap: new Map() }));
    frame(); frame();
    expect(communityColours.active).toBe(false);

    buffer = new Float32Array(2 * ANALYTICS_STRIDE);
    buffer[ANALYTICS_COMMUNITY_OFFSET] = buffer[ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET] = 4;
    frame();
    expect(communityColours.isNamed(4)).toBe(true);

    read.mockClear();
    for (let i = 0; i < 60; i++) frame();
    expect(read).toHaveBeenCalledTimes(2);
  });
});
