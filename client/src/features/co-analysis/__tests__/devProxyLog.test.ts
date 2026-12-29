/** The development server's proxy writes each request to its console, but no address of a question (ADR-2281). */
import { EventEmitter } from 'node:events';
import type { ProxyOptions, UserConfig } from 'vite';
import { afterEach, expect, it, vi } from 'vitest';

// The configuration is only read here, and its builder does not run in the tests' environment.
vi.mock('vite', () => ({ defineConfig: (made: unknown) => made, loadEnv: () => ({}) }));
vi.mock('@vitejs/plugin-react', () => ({ default: () => null }));
vi.mock('vite-plugin-wasm', () => ({ default: () => null }));
vi.mock('vite-plugin-top-level-await', () => ({ default: () => null }));

import config from '../../../../vite.config';

const ID = 'urn:visionclaw:candidate:sha256-12-0123456789ab';
afterEach(() => vi.restoreAllMocks());

it('leaves out which question was asked for, and keeps every other address', async () => {
  const made = await (config as (env: object) => UserConfig | Promise<UserConfig>)({ mode: 'development', command: 'serve' });
  const api = made.server?.proxy?.['/api'] as ProxyOptions;
  const proxy = new EventEmitter();
  api.configure?.(proxy as never, api);
  const lines: string[] = [];
  for (const name of ['log', 'error'] as const) {
    vi.spyOn(console, name).mockImplementation((...said) => { lines.push(said.join(' ')); });
  }
  const ask = (url: string) => {
    const req = { method: 'GET', url };
    proxy.emit('proxyReq', {}, req, {});
    proxy.emit('proxyRes', { statusCode: 200 }, req, {});
    proxy.emit('error', new Error('lost'), req, {});
    return lines.splice(0);
  };
  for (const url of [`/api/candidates/${ID}`, `/api/candidates?after=${ID}`, `/api/%63andidates/${ID}/verdicts`]) {
    const said = ask(url);
    expect(said).toHaveLength(3);
    expect(said.join()).not.toContain(ID);
    expect(said.every((line) => line.includes('/api/candidates'))).toBe(true);
  }
  for (const url of [`/api/candidatez/${ID}`, '/api/graph/data?x=1', '/api/%zz']) {
    expect(ask(url).every((line) => line.includes(url))).toBe(true);
  }
});
