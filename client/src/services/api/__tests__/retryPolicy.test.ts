import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../../utils/loggerConfig', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() }),
  createErrorMetadata: vi.fn((e: unknown) => e),
}));

import { UnifiedApiClient, type RequestConfig } from '../UnifiedApiClient';

const answer = (status: number) =>
  new Response(JSON.stringify({ error: 'x' }), { status, headers: { 'content-type': 'application/json' } });

/** A server that never answers; it ends only when the client gives up. */
const hang = (_url: string, init: RequestInit) =>
  new Promise<Response>((_, reject) => {
    init.signal!.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
  });

describe('UnifiedApiClient retries', () => {
  let fetchMock: ReturnType<typeof vi.fn>;
  let client: UnifiedApiClient;

  beforeEach(() => {
    vi.useFakeTimers();
    fetchMock = vi.fn(async () => answer(500));
    vi.stubGlobal('fetch', fetchMock);
    client = new UnifiedApiClient('/api');
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  /** Run a call that fails, however long its retries take, and count what was sent. */
  async function sent(method: string, config?: RequestConfig, body?: unknown): Promise<number> {
    const failed = expect(client.request(method, '/x', body, config)).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(300_000);
    await failed;
    return fetchMock.mock.calls.length;
  }

  it.each(['POST', 'PUT', 'PATCH', 'DELETE'])('sends a %s that answers 500 once', async (method) => {
    expect(await sent(method, undefined, method === 'DELETE' ? undefined : {})).toBe(1);
  });

  it('sends a POST that times out once', async () => {
    fetchMock.mockImplementation(hang);
    expect(await sent('POST', undefined, {})).toBe(1);
  });

  it.each(['GET', 'HEAD'])('sends a %s up to four times', async (method) => {
    expect(await sent(method)).toBe(4);
  });

  it('sends a GET once with retries: 0', async () => {
    expect(await sent('GET', { retries: 0 })).toBe(1);
  });

  it('retries a write only as often as the call asks', async () => {
    expect(await sent('POST', { retries: 2 }, {})).toBe(3);
  });

  it('waits the retryDelay of the call, doubling', async () => {
    const failed = expect(client.get('/x', { retries: 2, retryDelay: 10 })).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(9);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(20);
    expect(fetchMock).toHaveBeenCalledTimes(3);
    await failed;
  });

  it('gives up after the timeout of the call', async () => {
    fetchMock.mockImplementation(hang);
    const failed = expect(client.post('/x', {}, { timeout: 50 })).rejects.toThrow('timeout');
    await vi.advanceTimersByTimeAsync(50);
    await failed;
  });

  it('does not retry a 4xx', async () => {
    fetchMock.mockImplementation(async () => answer(404));
    expect(await sent('GET')).toBe(1);
  });
});
