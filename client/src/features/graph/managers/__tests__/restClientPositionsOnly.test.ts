import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/** A repeat of the layout follow is a small read, made once: its own schedule is the retry (ADR-2251). */
const get = vi.hoisted(() => vi.fn());
vi.mock('../../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { get } }));

import { fetchGraphData } from '../dataManager/restClient';

describe('a positions-only graph read', () => {
  beforeEach(() => { vi.useFakeTimers(); get.mockReset(); });
  afterEach(() => vi.useRealTimers());

  it('says so to the server', async () => {
    get.mockResolvedValue({ data: { nodes: [], edges: [] } });
    await fetchGraphData('knowledge', null, true, null, true);
    expect(get.mock.calls[0][0]).toBe('/graph/data?exclude_linked_pages=true&positions_only=true');
  });

  // Without it a follow never learns that the layout is at rest.
  it('passes on the server\'s word on its layout', async () => {
    const settlementState = { isSettled: true, stableFrameCount: 60, kineticEnergy: 0 };
    get.mockResolvedValue({ data: { nodes: [], edges: [], settlementState } });
    expect((await fetchGraphData('knowledge', null, false, null, true)).settlement).toEqual(settlementState);
  });

  it('is not retried at once when it fails', async () => {
    get.mockRejectedValue(new Error('timeout'));
    const failed = expect(fetchGraphData('knowledge', null, false, null, true)).rejects.toThrow('timeout');
    await vi.advanceTimersByTimeAsync(60_000);
    await failed;
    expect(get).toHaveBeenCalledTimes(1);
  });
});
