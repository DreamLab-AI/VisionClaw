import { afterEach, expect, it, vi } from 'vitest';

const { warn } = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock('../../utils/loggerConfig', async (original) => ({
  ...(await original<Record<string, unknown>>()),
  createLogger: () => ({ debug: vi.fn(), info: vi.fn(), warn, error: vi.fn() }),
}));

import { SpaceDriver } from '../SpaceDriverService';

afterEach(() => vi.unstubAllGlobals());

it('without WebHID, the hints name the address the page was opened with', async () => {
  vi.stubGlobal('isSecureContext', false);
  vi.stubGlobal('location', new URL('http://desk.example:3001/graph?x=1'));
  await SpaceDriver.initialize();
  const said = warn.mock.calls.map(([line]) => String(line)).join('\n');
  expect(said).toContain('open http://localhost:3001');
  expect(said).toContain('(https://desk.example:3001)');
  expect(said).toContain('Add http://desk.example:3001');
});
