/** What the tests against a running server share: its address, and people who sign with a real key. */
import { vi } from 'vitest';
import { getPublicKey } from 'nostr-tools/pure';
import { initializeAuthInterceptor } from '../../../services/api/authInterceptor';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { nostrAuth } from '../../../services/nostrAuthService';

export const bytes = (hex: string): Uint8Array =>
  Uint8Array.from(hex.match(/../g) ?? [], (pair) => parseInt(pair, 16));

/** From here on the page is at `origin`, and what it fetches comes from there. `sees` is told of each request. */
export function connectTo(origin: string, sees: (method: string, path: string, body: unknown) => void = () => {}): void {
  // The page is at the server's address, as in a browser, and its addresses are read from there.
  (globalThis as unknown as { jsdom: { reconfigure(to: { url: string }): void } }).jsdom.reconfigure({ url: origin });
  const send = globalThis.fetch;
  vi.stubGlobal('fetch', (to: string, how?: RequestInit) => {
    // jsdom's signal is not one that the fetch of Node takes.
    const { signal: _, ...rest } = how ?? {};
    const url = new URL(to, window.location.href);
    sees(rest.method ?? 'GET', url.pathname + url.search, rest.body ?? null);
    return send(url, rest);
  });
  initializeAuthInterceptor(unifiedApiClient);
}

/** Sign in with a key typed in, so that each request is signed with it. */
export async function withKey(hex: string): Promise<string> {
  await nostrAuth.logout();
  const secret = bytes(hex);
  const pubkey = getPublicKey(secret);
  await nostrAuth.loginWithKey(pubkey, secret);
  return pubkey;
}
