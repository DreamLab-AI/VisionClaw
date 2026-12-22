import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const auth = vi.hoisted(() => ({
  isAuthenticated: vi.fn(),
  isDevMode: vi.fn(() => false),
  getCurrentUser: vi.fn(() => ({ pubkey: 'ab'.repeat(32) })),
  signRequest: vi.fn(async () => 'signed'),
}));
vi.mock('../nostrAuthService', () => ({ nostrAuth: auth }));

import { RemoteLogger } from '../remoteLogger';

describe('RemoteLogger', () => {
  const fetchMock = vi.fn();
  let logger: RemoteLogger;

  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal('fetch', fetchMock.mockReset().mockResolvedValue({ ok: true, status: 200 }));
    logger = new RemoteLogger();
  });

  afterEach(() => {
    logger.configure({ enabled: false });
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('sends nothing until somebody is signed in, then signs the batch', async () => {
    auth.isAuthenticated.mockReturnValue(false);
    logger.log('error', 'ui', 'before sign-in');
    await logger.flush();
    expect(fetchMock).not.toHaveBeenCalled();

    auth.isAuthenticated.mockReturnValue(true);
    await logger.flush();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(new URL(url).pathname).toBe('/api/client-logs');
    expect(init.headers.Authorization).toBe('Nostr signed');
    expect(auth.signRequest).toHaveBeenCalledWith(url, 'POST', init.body);
    expect(JSON.parse(init.body).logs[0].message).toBe('before sign-in');
  });

  it('keeps only the latest lines while it waits', async () => {
    auth.isAuthenticated.mockReturnValue(false);
    for (let i = 0; i < 500; i++) logger.log('info', 'ui', `line ${i}`);
    await logger.flush();
    auth.isAuthenticated.mockReturnValue(true);
    await logger.flush();
    const { logs } = JSON.parse(fetchMock.mock.calls[0][1].body);
    expect(logs).toHaveLength(200);
    expect(logs[199].message).toBe('line 499');
  });
});
