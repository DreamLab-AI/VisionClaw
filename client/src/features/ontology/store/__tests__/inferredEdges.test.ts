import { beforeEach, describe, expect, it, vi } from 'vitest';

const get = vi.hoisted(() => vi.fn());
vi.mock('../../../../services/api/UnifiedApiClient', async (original) => {
  const real = await original<typeof import('../../../../services/api/UnifiedApiClient')>();
  Object.assign(real.unifiedApiClient, { get, getData: get });
  return real;
});

import { EMPTY_REASONING_REPORT } from '../../services/inferredAxiomsService';
import { useInferredEdgesStore } from '../useInferredEdgesStore';

const edge = { sourceId: '1', targetId: '2', predicate: 'is-a', justification: undefined };
const report = { ...EMPTY_REASONING_REPORT, count: 1 };
const failing = (status?: number) => Object.assign(new Error('no'), { status, isApiError: true });

describe('a refresh of the inferred links that fails', () => {
  beforeEach(() => useInferredEdgesStore.setState({ report, inferredEdges: [edge], loading: false }));

  it.each([503, 500, undefined])('keeps the last ones after %s', async (status) => {
    get.mockRejectedValue(failing(status));
    await useInferredEdgesStore.getState().refresh();
    expect(useInferredEdgesStore.getState()).toMatchObject({ report, inferredEdges: [edge], loading: false });
  });

  it.each([401, 403, 404])('drops them after %s', async (status) => {
    get.mockRejectedValue(failing(status));
    await useInferredEdgesStore.getState().refresh();
    expect(useInferredEdgesStore.getState()).toMatchObject({
      report: EMPTY_REASONING_REPORT, inferredEdges: [], loading: false,
    });
  });
});
