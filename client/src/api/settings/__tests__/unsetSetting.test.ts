/** A colour put back to "not set" is deleted on the server, not left out of the next write. */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const calls: string[] = [];
const put = vi.fn(async (url: string, body: unknown) => { calls.push(`PUT ${url} ${JSON.stringify(body)}`); });
const del = vi.fn(async (url: string) => { calls.push(`DELETE ${url}`); });
vi.mock('../../../services/api/UnifiedApiClient', async (original) => ({
  ...await original<typeof import('../../../services/api/UnifiedApiClient')>(),
  unifiedApiClient: { get: vi.fn(), put: (u: string, b: unknown) => put(u, b), delete: (u: string) => del(u) },
}));

import { updateSettingByPath, updateSettingsByPaths } from '../endpoints';

const COLOUR = 'visualisation.rendering.agentColors.';

describe('unsetting one setting', () => {
  beforeEach(() => { calls.length = 0; });

  it('deletes it, after the write of the others has finished', async () => {
    await updateSettingsByPaths([
      { path: `${COLOUR}coder`, value: undefined },
      { path: `${COLOUR}queen`, value: '#040506' },
      { path: `${COLOUR}tester`, value: undefined },
    ]);
    expect(calls).toEqual([
      'PUT /settings/visual {"rendering":{"agentColors":{"queen":"#040506"}}}',
      'DELETE /settings/visual/rendering.agentColors.coder',
      'DELETE /settings/visual/rendering.agentColors.tester',
    ]);
  });

  it('does the same when it is sent again on its own', async () => {
    await updateSettingByPath(`${COLOUR}coder`, undefined);
    expect(calls).toEqual(['DELETE /settings/visual/rendering.agentColors.coder']);
  });
});
