/**
 * Every API path the ontology feature names must be a route the server mounts. The
 * tab once offered six /api/inference/* controls whose routes had been removed.
 * Both sides are read from source, so removing a route fails here.
 */
import { describe, it, expect } from 'vitest';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

const FEATURE = resolve(__dirname, '..');
const HANDLERS = resolve(__dirname, '../../../../../src/handlers');

/** Called only by OntologyProposalList, which nothing mounts and ADR-2147 keeps. */
const NOT_MOUNTED_YET = /^\/ontology\/proposals(\/|$)/;

const walk = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.name === '__tests__' ? [] : e.isDirectory() ? walk(join(dir, e.name)) : /\.tsx?$/.test(e.name) ? [join(dir, e.name)] : []);

/** Literal /ontology*, /inference* paths in code (comments removed); `${x}` becomes `{}`. */
export function apiPaths(source: string): string[] {
  const code = source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  return [...code.matchAll(/(['"`])(?:\/api)?(\/(?:ontology|inference)[\w-]*(?:\/[^'"`?\s]*)?)(?:\?[^'"`]*)?\1/g)]
    .map((m) => m[2].replace(/\$\{[^}]*\}/g, '{}').replace(/\/$/, ''));
}

/** Routes of the actix scopes in `file`, as `/scope/route` with path parameters as `{}`. */
function mounted(file: string): string[] {
  const source = readFileSync(join(HANDLERS, file), 'utf8');
  const scopes = [...source.matchAll(/web::scope\("(\/ontology[\w-]*)"\)/g)];
  return scopes.flatMap((s, i) => {
    const body = source.slice(s.index, scopes[i + 1]?.index);
    return [...body.matchAll(/\.route\(\s*"([^"]*)"/g)].map((r) => (s[1] + r[1]).replace(/\{[^}]*\}/g, '{}'));
  });
}

// The server source is absent where only client/ is copied (the image build).
describe.skipIf(!existsSync(HANDLERS))('ontology feature API paths', () => {
  const routes = new Set([
    'api_handler/ontology/mod.rs', 'api_handler/ontology_physics/mod.rs', 'ontology_agent_handler.rs',
  ].flatMap(mounted));

  it('reads the mounted routes', () => {
    expect(routes).toContain('/ontology/validate');
    expect(routes).toContain('/ontology/reports/{}');
    expect([...routes].some((r) => r.startsWith('/inference'))).toBe(false);
  });

  it('names only mounted routes', () => {
    const unmounted = walk(FEATURE).flatMap((file) =>
      apiPaths(readFileSync(file, 'utf8'))
        .filter((p) => !routes.has(p) && !NOT_MOUNTED_YET.test(p))
        .map((p) => `${relative(FEATURE, file)}: ${p}`));
    expect(unmounted).toEqual([]);
  });

  it('would catch an /inference call, plain or templated', () => {
    const found = apiPaths("api.post('/inference/run', x); api.get(`/api/inference/results/${id}`)");
    expect(found).toEqual(['/inference/run', '/inference/results/{}']);
    expect(found.filter((p) => routes.has(p))).toEqual([]);
  });
});
