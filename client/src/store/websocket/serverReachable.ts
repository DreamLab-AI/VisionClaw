/** Time allowed for the server's constant liveness answer. */
const PROBE_TIMEOUT_MS = 5000;

/**
 * Whether the server behind `socketUrl` answers at all. Asked before an extension is made to
 * sign an upgrade, because retries have no limit and each would prompt for a server that is down.
 *
 * Only a network failure or a 5xx (a proxy whose backend is gone) counts as down: an older
 * server without the route still answers. Another origin may refuse the probe and still accept
 * the socket, so it is taken as reachable.
 */
export async function serverReachable(socketUrl: string): Promise<boolean> {
  const probe = new URL('/api/healthz', socketUrl.replace(/^ws/, 'http'));
  if (probe.origin !== window.location.origin) return true;
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), PROBE_TIMEOUT_MS);
  try {
    return (await fetch(probe.href, { cache: 'no-store', signal: abort.signal })).status < 500;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}
