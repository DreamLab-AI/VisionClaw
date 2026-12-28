// ADR-2047: which settingsUpdated frames are applied. The headset loads the same fixture
// (xr-client/rust/src/settings_sync.rs).
import { describe, it, expect, vi } from 'vitest';
import fixture from '../../../../../tests/settings-admission-parity.json';

const { applied, me } = vi.hoisted(() => ({ applied: vi.fn(), me: { pubkey: '' } }));

vi.mock('../../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: (e: unknown) => e,
}));
vi.mock('../../../utils/clientDebugState', () => ({
  debugState: { isEnabled: () => false, isDataDebugEnabled: () => false },
}));
vi.mock('../../../features/graph/managers/graphDataManager', () => ({ graphDataManager: {} }));
vi.mock('../../../features/ontology/store/useInferredEdgesStore', () => ({ useInferredEdgesStore: {} }));
// A frame is applied either from its own payload (the store is written) or by re-reading it.
vi.mock('../../settingsStore', () => ({
  useSettingsStore: { getState: () => ({ settings: {}, set: applied }) },
  settingsStoreUtils: { getSectionPaths: () => ['a.b'] },
}));
vi.mock('../../../api/settingsApi', () => ({
  settingsApi: {
    invalidateSettingsCache: applied,
    getSettingsByPaths: () => Promise.resolve({}),
  },
}));
vi.mock('../../../services/nostrAuthService', () => ({ nostrAuth: { getCurrentUser: () => me } }));
vi.mock('../connectionManager', () => ({ emit: vi.fn(), notifyMessageHandlers: vi.fn() }));

type Frame = { updatedBy?: string; apply: boolean | { desktop: boolean } };

describe('settingsUpdated admission matches the shared parity fixture', () => {
  it.each(fixture.cases)('$name', async ({ frames }) => {
    vi.resetModules(); // the watermarks live in the module
    const { handleTextMessage } = await import('../textMessageHandler');
    me.pubkey = fixture.me;
    for (const [i, row] of (frames as Frame[]).entries()) {
      const { apply, updatedBy, ...rest } = row;
      applied.mockClear();
      const frame = {
        ...rest,
        type: 'settingsUpdated',
        ...(updatedBy ? { updatedBy: fixture[updatedBy as 'me' | 'other'] } : {}),
      };
      handleTextMessage(frame as never, (() => ({ forceReconnect: vi.fn() })) as never, vi.fn() as never, vi.fn());
      const want = typeof apply === 'boolean' ? apply : apply.desktop;
      expect(applied.mock.calls.length > 0, `frame ${i}`).toBe(want);
    }
  });
});
