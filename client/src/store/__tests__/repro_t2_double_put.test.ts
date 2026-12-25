/**
 * Regression test for T2(a): one HTTP PUT per physics slider commit.
 *
 * Until 2026-06-03 the store sent a change at once and the debounced autoSaveManager sent it
 * again: two PUTs, two warm-up resets, two reheats. The control centre's one writer
 * (`applySettingWrites`) queues it both through the store and by path; this proves that the
 * debounce still makes one PUT of that.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

// ---------------------------------------------------------------------------
// Mock the API client before any module that imports it (settingsApi / autoSaveManager).
// Each settingsApi.updatePhysics() does GET (current) + PUT (merged).
// ---------------------------------------------------------------------------
const mockGet = vi.fn().mockResolvedValue({ data: { repelK: 100 }, status: 200 });
const mockPut = vi.fn().mockResolvedValue({ data: {}, status: 200 });

vi.mock('../../services/api/UnifiedApiClient', async (original) => ({
  ...(await original<typeof import('../../services/api/UnifiedApiClient')>()),
  unifiedApiClient: {
    get: (...args: unknown[]) => mockGet(...args),
    put: (...args: unknown[]) => mockPut(...args),
  },
}));

// Static: loading it inside the test ate the test's own time on a busy machine.
import { autoSaveManager } from '../autoSaveManager';
import { useSettingsStore } from '../settingsStore';
import { applySettingWrites } from '../../features/control-center/state/settingWrites';

const PATH = 'visualisation.graphs.knowledge.physics.repelK';

describe('REPRO T2(a): physics slider commit must produce exactly one PUT', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    useSettingsStore.setState({ initialized: true });
    autoSaveManager.setInitialized(true);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('sends nothing at once and one PUT after the debounce', async () => {
    applySettingWrites([{ path: PATH, value: 110 }]);
    expect(mockPut).toHaveBeenCalledTimes(0);

    await vi.advanceTimersByTimeAsync(500);

    // One GET (current) + one PUT (merged) for the single physics change.
    expect(mockGet).toHaveBeenCalledTimes(1);
    expect(mockPut).toHaveBeenCalledTimes(1);
    expect(mockPut.mock.calls[0][1]).toMatchObject({ repelK: 110 });
  });
});
