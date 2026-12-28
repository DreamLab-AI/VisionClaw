import { beforeEach, expect, it, vi } from 'vitest';

const signedIn = vi.hoisted(() => ({ value: true }));
const put = vi.hoisted(() => vi.fn());
vi.mock('../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: { get: async () => ({ status: 200, data: {} }), put },
}));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: { isAuthenticated: () => signedIn.value },
}));

import { resetSettings, shownPhysicsDefaults } from '../endpoints';
import { ALL_FIELDS } from '../../../features/control-center/registry/settingsRegistry';
import { PHYSICS_FIELD_DEFAULTS, PHYSICS_PREFIX } from '../../../features/control-center/registry/physicsSettings';

const COPY = 'graph-viz-settings-v2';
beforeEach(() => localStorage.setItem(COPY, '{}'));

it.each([
  ['a Viewer', 403, true, true],
  ['a signed-out visitor', 401, false, true],
  ['someone whose session ended', 401, true, false],
  ['anyone while the server is away', 503, true, false],
])('for %s (%i) the local view: signed in %s, reset %s', async (_who, status, authenticated, resets) => {
  signedIn.value = authenticated;
  put.mockRejectedValue(Object.assign(new Error(`HTTP ${status}`), { status }));
  const outcome = await resetSettings().then(() => true, () => false);
  expect(outcome).toBe(resets);
  expect(localStorage.getItem(COPY)).toBe(resets ? null : '{}');
});

it('writes the default of every physics setting a panel shows and leaves the hidden ones as stored', async () => {
  put.mockReset().mockResolvedValue({ status: 200, data: {} });
  await resetSettings();
  const written = put.mock.calls[0][1] as Record<string, unknown>;
  const shown = ALL_FIELDS.flatMap((f) => (f.path?.startsWith(PHYSICS_PREFIX) ? [f.path.slice(PHYSICS_PREFIX.length)] : []));
  const leaves = (doc: object, prefix = ''): [string, unknown][] => Object.entries(doc).flatMap(([key, v]) =>
    (v !== null && typeof v === 'object' && !Array.isArray(v) ? leaves(v, `${prefix}${key}.`) : [[prefix + key, v] as [string, unknown]]));
  const got = new Map(leaves(written));
  expect([...got.keys()].sort()).toEqual([...new Set(shown)].sort());
  for (const [key, v] of got) if (!key.includes('.')) expect(v, key).toBe(PHYSICS_FIELD_DEFAULTS[key]);
  for (const hidden of ['ssspEnabled', 'initialNodeLimit', 'iterations', 'autoBalanceConfig']) {
    expect(written).not.toHaveProperty(hidden);
  }
  expect(written.autoPause, 'the switch and none of its hidden thresholds').toEqual({ pauseOnEquilibrium: true });
  expect(shownPhysicsDefaults()).toEqual(written);
});
