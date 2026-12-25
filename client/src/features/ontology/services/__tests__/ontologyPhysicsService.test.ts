import { beforeEach, describe, expect, it, vi } from 'vitest';

const get = vi.fn();
vi.mock('@/services/api/UnifiedApiClient', () => ({ unifiedApiClient: { get: (...a: unknown[]) => get(...a) } }));

import { fetchConstraintStats } from '../ontologyPhysicsService';

describe('fetchConstraintStats', () => {
  beforeEach(() => get.mockReset());

  it('keeps a total the server withholds apart from zero', async () => {
    get.mockResolvedValue({ data: { data: { activeConstraints: null, totalConstraints: 0, constraintEvaluationCount: 4 } } });
    const stats = await fetchConstraintStats();
    expect(stats.activeConstraints).toBeNull();
    expect(stats.totalConstraints).toBe(0);
    expect(stats.axiomsProcessed).toBe(0);
    expect(stats.constraintEvaluationCount).toBe(4);
  });
});
