import { beforeEach, expect, it, vi } from 'vitest';

const signedIn = vi.hoisted(() => ({ value: true }));
const put = vi.hoisted(() => vi.fn());
vi.mock('../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: { get: async () => ({ status: 200, data: {} }), put },
}));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: { isAuthenticated: () => signedIn.value },
}));

import { resetSettings } from '../endpoints';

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
