import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Requests to the server's API go through UnifiedApiClient, which signs them, re-binds an
 * expired session key and never repeats a write. The files below have a reason of their own.
 */
const OWN_REASON: Record<string, string> = {
  'services/api/UnifiedApiClient.ts': 'the client itself',
  'services/nostrAuthService.ts': 'binds the session the client signs with',
  'services/passkeyService.ts': 'signs in, on /idp',
  'services/solidPod/ldpClient.ts': "a person's pod, not this API",
  'features/ontology/services/jss/contextLoader.ts': 'JSON-LD contexts from a pod',
  'features/visualisation/memoryCloud/api.ts': 'cancellable reads with its own error kinds',
  'features/visualisation/memoryCloud/vectorsFetch.ts': 'streams binary vectors',
  'features/visualisation/memoryCloud/vectors.worker.ts': 'the same, in a worker',
  'store/websocket/serverReachable.ts': 'asks only whether the server answers',
};

const SRC = join(__dirname, '../../..');

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === '__tests__' ? [] : sources(path);
    return /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [path] : [];
  });
}

const callsOut = (text: string) =>
  /(?<![\w.'"])(?:globalThis\.|window\.)?fetch\(\s*[\w`'"]|from 'axios'|import\('axios'\)|new XMLHttpRequest/.test(text);

describe('one HTTP client', () => {
  it('no other file makes its own request', () => {
    const found = sources(SRC)
      .filter((path) => callsOut(readFileSync(path, 'utf8')))
      .map((path) => relative(SRC, path).replace(/\\/g, '/'))
      .sort();
    expect(found).toEqual(Object.keys(OWN_REASON).sort());
  });
});
