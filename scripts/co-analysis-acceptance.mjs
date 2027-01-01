#!/usr/bin/env node
// End-to-end acceptance check of co-analysis (slice S11, T31 of crates/coanalysis/WIRING-PLAN.md): a real
// server process, a synthetic vault, bundles made by the real offline command, real signed requests, and
// the desktop client's own code. Start it with scripts/co-analysis-acceptance.sh, which builds what is
// missing and sets the variables below.
//
//   SERVER_BIN, COANALYSIS_BIN   the two programs
//   WORK                         a new directory for everything the run writes
//   CLIENT_DEPS                  a node_modules of the desktop client
//   CLIENT_DIST                  the built client; without it, or without CHROMIUM, the browser part is skipped
//   CHROMIUM, CHROMIUM_LIBRARIES a headless Chromium, and where its libraries are
//   EVIDENCE                     where the pictures go
//
// Exit code 0 = every check passed, 1 = a check failed or a part was skipped, 2 = could not run.

import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { closedDoor, person, Server, sha256, sleep, until, webFront } from './lib/acceptance-server.mjs';
import { useDesk } from './lib/co-analysis-browser.mjs';

const { SERVER_BIN, COANALYSIS_BIN, WORK, CLIENT_DEPS, CLIENT_DIST, CHROMIUM, EVIDENCE } = process.env;
if (!SERVER_BIN || !COANALYSIS_BIN || !WORK || !CLIENT_DEPS) {
  console.error('start this with scripts/co-analysis-acceptance.sh');
  process.exit(2);
}
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(path.join(CLIENT_DEPS, 'x.js'));
const keys = require('nostr-tools/pure');

const VAULT = path.join(WORK, 'vault');
const DATA = path.join(WORK, 'data');
const STORE = path.join(DATA, 'candidates.sqlite3');
const LOCKED = path.join(VAULT, 'knowledge/locked');
const LIST = '/api/candidates';
const RUNS = `${LIST}/runs`;
const MINE = `${LIST}/verdicts/mine`;
const ERASE = `${LIST}/verdicts/erase`;
const UNKNOWN_ID = 'urn:visionclaw:candidate:sha256-12-0123456789ab';
const IGNORED = 'CO_ANALYSIS_EXPERIMENT is set and ignored: co-analysis stays off in production (ADR-2279)';
/** In a private page, in what is wrongly sent, and nowhere that anybody may see. */
const CANARY = 'Plantedcanaryword';
const BLIND_KEYS = ['view', 'id', 'basis', 'synthetic', 'question', 'wording', 'pages', 'paths', 'passagesFor',
  'passagesAgainst', 'counter', 'disproof', 'missing'];

// --- The table ------------------------------------------------------------------------------------------

const rows = [];
let part = '';
const check = (name, ok, detail = '') => {
  rows.push({ part, name, result: ok ? 'pass' : 'FAIL', detail });
  console.log(`${ok ? 'pass' : 'FAIL'}  [${part}] ${name}${detail && !ok ? `\n      ${detail}` : ''}`);
  return ok;
};
const same = (name, got, wanted) => {
  const [a, b] = [got, wanted].map((v) => JSON.stringify(v));
  return check(name, a === b, a === b ? '' : `got ${a?.slice(0, 400)}, wanted ${b?.slice(0, 400)}`);
};
/** The same for two lists of texts. If they differ, both are printed whole, one text to a line. */
const sameTexts = (name, got, wanted) => {
  const lines = (texts) => texts.map((text) => `\n        ${text}`).join('');
  return check(name, JSON.stringify(got) === JSON.stringify(wanted),
    `got ${got.length}:${lines(got)}\n      wanted ${wanted.length}:${lines(wanted)}`);
};
const skip = (name, why) => {
  rows.push({ part, name, result: 'SKIP', detail: why });
  console.log(`SKIP  [${part}] ${name}: ${why}`);
};
const note = (text) => console.log(`note  [${part}] ${text}`);
/** One part of the check. If it breaks off, that is a failure, and the parts that build on it are not run. */
const broken = new Set();
async function step(name, run, needs = []) {
  part = name;
  console.log(`\n--- ${name}`);
  const without = needs.filter((n) => broken.has(n));
  if (without.length) {
    broken.add(name);
    skip('not run', `it needs "${without}"`);
    return;
  }
  try {
    await run();
  } catch (error) {
    broken.add(name);
    check('ran to its end', false, error.stack);
  }
}

// --- The vault and the bundles ---------------------------------------------------------------------------

const offline = (...args) => execFileSync(COANALYSIS_BIN, args, { encoding: 'utf8' });
const pageFile = (name) => path.join(VAULT, 'knowledge', `${name}.md`);
const write = (file, text) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};
const frontmatter = (isPublic, title) => `---\ntype: Class\npublic: ${isPublic}\ntitle: ${title}\n---\n`;

/** A bundle of the vault as it is now. The text is what gets sent: its digest is over these bytes. */
function bundle(name, kind = 'open-chain') {
  const file = path.join(WORK, `${name}.json`);
  offline('bundle', '--snapshot', VAULT, '--synthetic', '--method', 'KW', '--kind', kind,
    '--k', '40', '--seed', '1', '--out', file);
  const text = fs.readFileSync(file, 'utf8');
  return { file, text, ...JSON.parse(text).content };
}

/** The same bundle with the mark of the real corpus, and the digest that goes with it. */
function asReal({ text }) {
  const start = text.indexOf('"content":') + '"content":'.length;
  const content = text.slice(start, text.lastIndexOf('}')).replace('"synthetic":true', '"synthetic":false');
  return `{"digest":"${sha256(content)}","content":${content}}`;
}

const keyOf = ({ kind, pages }) => JSON.stringify([kind, pages]);
/** Every page that the question or its evidence names. */
const named = ({ question, evidence: e }) => new Set([
  ...question.pages,
  ...e.paths.flat().flatMap((link) => [link.from, link.to]),
  ...[...e.passagesFor, ...e.passagesAgainst].map((p) => p.page),
  ...[...e.counter, ...e.disproof].flatMap((n) => n.pages),
]);

/** Everything under `dir`, as one digest. */
function treeDigest(dir) {
  const files = fs.readdirSync(dir, { recursive: true, withFileTypes: true }).filter((f) => f.isFile());
  const all = files.map((f) => path.join(f.parentPath, f.name)).sort();
  return sha256(all.map((f) => `${f} ${sha256(fs.readFileSync(f))}`).join('\n'));
}

/** Which of `words` stand in one of `files`, as bytes. */
function wordsIn(files, words) {
  const bytes = files.filter((f) => fs.existsSync(f)).map((f) => fs.readFileSync(f));
  return words.filter((word) => bytes.some((b) => b.includes(word)));
}
const storeFiles = (file) => ['', '-wal', '-shm', '-journal'].map((end) => `${file}${end}`);
const sql = (file, query) =>
  execFileSync('sqlite3', ['-readonly', file, query], { encoding: 'utf8' }).trim();

// --- What people do -------------------------------------------------------------------------------------

const [owner, admin, ada, ben, cleo, dana, viewer, agent, stranger] =
  ['owner', 'admin', 'ada', 'ben', 'cleo', 'dana', 'viewer', 'agent', 'stranger'].map((name) => person(name, keys));
const [adasHeadset, adminsHeadset, viewersHeadset] =
  ['adas-headset', 'admins-headset', 'viewers-headset'].map((name) => person(name, keys));
const door = await closedDoor();
const server = new Server({
  bin: SERVER_BIN,
  dir: WORK,
  libraries: process.env.SERVER_LIBRARIES,
  env: {
    CORPUS_SOURCE: 'local',
    VAULT_ROOT: VAULT,
    VAULT_BASE_PATHS: 'knowledge,working',
    SETTINGS_FILE_PATH: path.join(WORK, 'settings.yaml'),
    MANAGEMENT_API_KEY: sha256(owner.secret),
    RBAC_OWNER_PUBKEY: owner.pubkey,
    RBAC_PUBLIC_READS: '0',
    // With the request log on, as an operator may have it: part 7 looks for the feature in it.
    RUST_LOG: 'info,actix_web=info',
    HTTP_PROXY: door.url,
    HTTPS_PROXY: door.url,
    NO_PROXY: '127.0.0.1',
    // It fails at the closed door, which shows that the door sees what goes out.
    ONTOLOGY_PULL_URL: 'http://ontology.invalid',
  },
});
const experiment = { CO_ANALYSIS_EXPERIMENT: '1' };
const at = (id) => `${LIST}/${id}`;
const read = (who, id) => server.ask(who, 'GET', at(id));
const judge = (who, id, body) => server.ask(who, 'POST', `${at(id)}/verdicts`, { body });

async function readAndJudge(who, id, verdict, revision) {
  const { basis } = (await read(who, id)).json();
  return judge(who, id, { verdict, basis, ...(revision && { revision }) });
}

/** The whole list as `who` sees it, page by page. */
async function listAll(who) {
  const items = [];
  for (let more = true; more;) {
    const after = items.length ? `?after=${items.at(-1).id}` : '';
    const reply = await server.ask(who, 'GET', `${LIST}${after}`);
    if (reply.status !== 200) throw new Error(`the list answers ${reply.status} ${reply.text}`);
    const page = reply.json();
    items.push(...page.items);
    more = page.more && page.items.length > 0;
  }
  return items;
}
const idsOf = (items) => items.map((item) => item.id).sort();

async function graphCounts() {
  const reply = await server.ask(owner, 'GET', '/api/graph/data');
  if (reply.status === 503) return { nodes: 0, edges: 0 }; // it is being loaded
  const { nodes, edges } = reply.json().data;
  return { nodes: nodes.length, edges: edges.length };
}

/** Every candidate path; the last one is no route, and names a person. */
const pathsOf = (id) => [LIST, RUNS, MINE, ERASE, at(id), `${at(id)}/verdicts`, `${at(id)}/proposal`, `${LIST}/verdicts/${ben.pubkey}`];
const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'];
/** The routes there are. For whoever has the role they answer for themselves. */
const isRoute = (id, method, where) => [
  ['GET', LIST], ['GET', at(id)], ['POST', `${at(id)}/verdicts`], ['GET', `${at(id)}/proposal`],
  ['DELETE', MINE], ['POST', ERASE], ['POST', RUNS],
].some(([m, w]) => m === method && w === where);
/** A path beside it that nothing is on, of the same length and without the feature's name. */
const beside = (where) => where.replaceAll('candidate', 'candydate');

/** Every candidate path with every method, as each of `callers`, beside a path that is unknown. */
async function allFaces(callers, id = UNKNOWN_ID, leaveOut = () => false) {
  const faces = {};
  const unlike = [];
  for (const where of pathsOf(id)) {
    for (const method of METHODS) {
      if (leaveOut(id, method, where)) continue;
      for (const who of callers) {
        const more = ['GET', 'HEAD', 'OPTIONS'].includes(method) ? {} : { body: '{}' };
        const here = await server.ask(who, method, where, more);
        const there = await server.ask(who, method, beside(where), more);
        const as = `${method} ${where.replace(ben.pubkey, '{key}').replace(id, '{id}')} as ${who?.name ?? 'nobody'}`;
        if (here.face() !== there.face() || here.status === 429) unlike.push(`${as}: ${here.face()} / ${there.face()}`);
        faces[as] = here.face();
      }
    }
  }
  return { faces, unlike };
}
const EVERYBODY = [null, stranger, viewer, ada, admin, owner];
/** Which statuses each caller got for reads and for writes, for the record. */
function noteStatuses(faces) {
  const seen = {};
  for (const [as, face] of Object.entries(faces)) {
    const [method, , , name] = as.split(' ');
    const kind = ['GET', 'HEAD', 'OPTIONS'].includes(method) ? 'reads' : 'writes';
    ((seen[name] ??= {})[kind] ??= new Set()).add(JSON.parse(face)[0]);
  }
  for (const [name, { reads, writes }] of Object.entries(seen)) note(`${name}: reads ${[...reads]}, writes ${[...writes]}`);
}

/** The run's own directory has the word in its name. */
const aboutFeature = (log) => log.replaceAll(WORK, '').split('\n').filter((line) => /co.?analysis|candidate/i.test(line));

// --- 0 --------------------------------------------------------------------------------------------------

let runA;
let latest;
let vaultNames;
/** The questions that the parts below use up. No two of them name the same page. */
let picked;
/** One of these is opened in the browser. */
let forBrowser;
const ids = new Map();
const idOf = (candidate) => ids.get(keyOf(candidate.question));

await step('0 set-up', async () => {
  offline('synthetic-vault', '--row', 'wording-only', '--size', 'small', '--out', VAULT);
  vaultNames = fs.readdirSync(path.join(VAULT, 'knowledge')).map((f) => f.replace(/\.md$/, ''));
  write(path.join(VAULT, 'working/Working Filler.md'), `${frontmatter(true, 'Working Filler')}A filler.\n`);
  write(pageFile(`${CANARY} Page`), `${frontmatter(false, `${CANARY} Title`)}${CANARY} text.\n`);
  write(path.join(VAULT, 'ontology/attribution.yaml'),
    `generators:\n  - did: did:nostr:${agent.pubkey}\n    label: gonaduq\n    kind: agent\n`);
  fs.copyFileSync(path.join(ROOT, 'data/settings.yaml'), path.join(WORK, 'settings.yaml'));
  runA = bundle('run-a');
  const taken = new Set();
  const free = runA.candidates.filter((c) => {
    const pages = named(c);
    const isFree = c.evidence.passagesFor.length > 0 && [...pages].every((p) => !taken.has(p));
    if (isFree) pages.forEach((p) => taken.add(p));
    return isFree;
  });
  const [main, changed, turnsPrivate, deleted, twin, desk, ...spare] = free;
  picked = { main, changed, turnsPrivate, deleted, twin, desk };
  forBrowser = spare;
  check('the offline command made a synthetic bundle', runA.run.synthetic === true && runA.candidates.length === 40,
    `${runA.candidates.length} candidates`);
  if (!check('it has ten questions with passages and no page in common', free.length >= 10, `${free.length}`)) {
    throw new Error('not enough questions');
  }
});

// --- 1 and 2 --------------------------------------------------------------------------------------------

let facesOff;
await step('1 flag off', async () => {
  await server.start();
  await server.firstSync();
  await until('the graph is loaded', async () => (await graphCounts()).nodes > 0);
  for (const [who, role] of [[admin, 'admin'], [ada, 'editor'], [ben, 'editor'], [cleo, 'editor'], [dana, 'editor'], [agent, 'editor'], [viewer, 'viewer']]) {
    const reply = await server.ask(owner, 'PUT', `/api/admin/rbac/users/${who.pubkey}/role`, { body: { role } });
    if (reply.status !== 200) throw new Error(`role of ${who.name}: ${reply.status} ${reply.text}`);
  }
  const { faces, unlike } = await allFaces(EVERYBODY);
  facesOff = faces;
  check(`all ${Object.keys(faces).length} path, method and caller answers are those of an unknown path`, !unlike.length, unlike.slice(0, 3).join('\n'));
  same('an administrator gets the bare 404', JSON.parse(faces[`GET ${LIST} as admin`]).filter((_, i) => i !== 1), [404, '']);
  same('no candidates file is made', fs.readdirSync(DATA).filter((f) => f.startsWith('candidates')), []);
  same('the log says nothing of the feature', aboutFeature(server.log()), []);
  noteStatuses(faces);
  [[adasHeadset, ada], [adminsHeadset, admin], [viewersHeadset, viewer]].forEach(([device, human]) => pair(device, human));
  await server.stop();
}, ['0 set-up']);

await step('2 production, flag set', async () => {
  await server.start({ ...experiment, APP_ENV: 'production' });
  await server.firstSync();
  const { faces, unlike } = await allFaces(EVERYBODY);
  check('every answer is that of an unknown path', !unlike.length, unlike.slice(0, 3).join('\n'));
  const names = Object.keys(faces);
  same('and is the same as with the flag off', names.filter((n) => faces[n] !== facesOff[n]), []);
  same('no candidates file is made', fs.readdirSync(DATA).filter((f) => f.startsWith('candidates')), []);
  const said = aboutFeature(server.log());
  check('the log has the one fixed line and no other', said.length === 1 && said[0].endsWith(IGNORED), said.join('\n'));
  await server.stop();
}, ['1 flag off']);

// --- 3 --------------------------------------------------------------------------------------------------

/** What may not stand in an answer to somebody who has not judged. */
function leaks(text, run, candidate, others) {
  const { method, generation, sourceDigest } = run.run;
  const score = JSON.stringify(candidate.finding.score);
  const words = ['"method"', '"score"', '"finding', '"verdict', '"novelty"', '"comparison"', '"simplest"',
    '"generation"', '"total"', '"count"', '"seed"', `"${method.name}"`, score, generation, sourceDigest, CANARY,
    ...others.map((o) => o.pubkey)];
  return words.filter((word) => text.includes(word));
}

/** Everybody who may not know of the feature gets the answer of an unknown path, whatever they send. */
async function outsiders(unsignedReads) {
  const id = idOf(picked.main);
  const outside = await allFaces([null, stranger, viewer, agent, viewersHeadset], id);
  check(`all ${Object.keys(outside.faces).length} answers to nobody, a stranger, a viewer, an agent with an Editor role and a viewer's headset are those of an unknown path`,
    !outside.unlike.length, outside.unlike.slice(0, 3).join('\n'));
  noteStatuses(outside.faces);
  const inside = await allFaces([ada, admin, owner, adasHeadset], id, isRoute);
  check(`and so are all ${Object.keys(inside.faces).length} to an Editor, an Admin, the owner and an Editor's headset where there is no route`,
    !inside.unlike.length, inside.unlike.slice(0, 3).join('\n'));
  noteStatuses(inside.faces);
  same('a viewer gets the bare 404 for a read', JSON.parse(outside.faces[`GET ${LIST} as viewer`]).filter((_, i) => i !== 1), [404, '']);
  same('and the refusal of any write for a write', JSON.parse(outside.faces[`POST ${RUNS} as viewer`]).filter((_, i) => i !== 1),
    [403, 'Insufficient permissions for this operation']);
  same(`an unsigned caller gets ${unsignedReads} for a read and 401 for a write`,
    [`GET ${LIST}`, `POST ${RUNS}`].map((what) => JSON.parse(outside.faces[`${what} as nobody`])[0]), [unsignedReads, 401]);
}

/** Pair a headset, as `/api/broker/headset-signer` would after the person has agreed in their signer. */
function pair(device, human) {
  execFileSync('sqlite3', [path.join(DATA, 'headset-signer.sqlite3'), `INSERT INTO headset_signer_pairings
    (device_pubkey, human_pubkey, signer_pubkey, relays_json, client_secret_hex)
    VALUES ('${device.pubkey}', '${human.pubkey}', '${human.pubkey}', '[]', '');`]);
}

await step('3 development, flag on', async () => {
  // Unsigned reads get past the gate here, so that the routes themselves have to refuse them.
  await server.start({ ...experiment, RBAC_PUBLIC_READS: '1' });
  const early = await server.ask(ada, 'GET', LIST);
  const earlyLoad = await server.ask(admin, 'POST', RUNS, { body: runA.text });
  check('the first sync had not ended when that was asked', !/GitHub sync complete!/.test(server.log()));
  same('before the first sync the list is 503', [early.status, early.json()], [503, { error: 'unavailable' }]);
  same('and so is loading a run', [earlyLoad.status, earlyLoad.json()], [503, { error: 'unavailable' }]);
  await server.firstSync();
  same('after it an Editor gets an empty list', (await server.ask(ada, 'GET', LIST)).text, '{"items":[],"more":false}');

  same('an Editor may not load a run', (await server.ask(ada, 'POST', RUNS, { body: runA.text })).status, 403);
  const planted = runA.text.replace('"open-chain"', `"${CANARY}"`);
  const refused = await server.ask(admin, 'POST', RUNS, { body: planted });
  check('a bundle that was changed is refused without a quote', refused.status === 422 && !refused.text.includes(CANARY), refused.text);
  const real = await server.ask(admin, 'POST', RUNS, { body: asReal(runA) });
  same("one of the real corpus is refused without the owner's trial", [real.status, real.json()], [422, { error: 'bundle-not-synthetic' }]);
  const unsignedBody = await server.ask(admin, 'POST', RUNS, { body: runA.text, payload: false });
  same('one whose signature leaves the body out is refused', [unsignedBody.status, unsignedBody.json().error], [401, 'body-not-signed']);
  const loaded = await server.ask(admin, 'POST', RUNS, { body: runA.text });
  same('an Admin loads the bundle', [loaded.status, loaded.text], [204, '']);

  const first = await server.ask(ada, 'GET', LIST);
  same('the list has no total', Object.keys(first.json()), ['items', 'more']);
  const items = await listAll(ada);
  items.forEach((item) => ids.set(keyOf(item.question), item.id));
  same('every question of the bundle is listed once', items.map((i) => keyOf(i.question)).sort(), runA.candidates.map((c) => keyOf(c.question)).sort());
  same('the list is sorted by identifier', items.map((i) => i.id), idsOf(items));
  await outsiders(404);

  const q = picked.main;
  const id = idOf(q);
  const [adaBlind, benBlind, benList] = [await read(ada, id), await read(ben, id), await server.ask(ben, 'GET', LIST)];
  const blind = adaBlind.json();
  same('an Editor reads it blind, with the allowed keys only', [blind.view, Object.keys(blind).sort()], ['blind', [...BLIND_KEYS].sort()]);
  same('no finding, method, score, count or verdict is in the bytes', leaks(adaBlind.text + JSON.stringify(adaBlind.headers) + first.text, runA, q, [ben, cleo]), []);
  const passage = blind.passagesFor[0];
  const { page, location } = q.evidence.passagesFor[0];
  const inFile = fs.readFileSync(pageFile(page)).subarray(location.start, location.end).toString();
  same('the passage is that of the page in the vault', passage.state, { status: 'shown', text: inFile });

  const noBasis = await judge(ada, id, { verdict: CANARY });
  check('a verdict that is not understood is refused without a quote', noBasis.status === 422 && !noBasis.text.includes(CANARY), noBasis.text);
  const given = await judge(ada, id, { verdict: 'worth-pursuing', basis: blind.basis });
  const revealed = given.json();
  same('a verdict is answered with the revealed view', [given.status, revealed.view], [200, 'revealed']);
  same('it has the method, the generation and the score of the bundle',
    [revealed.findings.length, revealed.findings[0]?.method, revealed.findings[0]?.generation, revealed.findings[0]?.finding.score],
    [1, runA.run.method, runA.run.generation, q.finding.score]);
  same('and the own verdict', revealed.verdicts.map((v) => [v.author, v.own, v.verdict, v.revision]), [[ada.pubkey, true, 'worth-pursuing', false]]);
  const again = await judge(ada, id, { verdict: 'wrong', basis: blind.basis });
  same('a second blind verdict is refused', [again.status, again.json()], [409, { error: 'already-given' }]);
  const revised = await judge(ada, id, { verdict: 'worth-pursuing', basis: blind.basis, revision: true });
  same('a revision is added beside the first', revised.json().verdicts.map((v) => v.revision), [false, true]);

  const [graph, vault, asked] = [await graphCounts(), treeDigest(VAULT), door.asked.length];
  const proposals = () => sql(path.join(DATA, 'enrichment.sqlite3'), 'SELECT count(*) FROM enrichment_proposals');
  const before = proposals();
  const draft = await server.ask(ada, 'GET', `${at(id)}/proposal`);
  check('an Editor who finds it worth pursuing gets a draft', draft.status === 200 && /^[0-9a-f]{32}$/.test(draft.json().reference) && draft.json().change === '', draft.text);
  await sleep(1500);
  check('the graph has nodes and edges, and as many as before', graph.nodes > 1000 && graph.edges > 1000 && JSON.stringify(graph) === JSON.stringify(await graphCounts()), JSON.stringify(graph));
  same('nothing is written to the vault', treeDigest(VAULT), vault);
  same('no proposal is stored', proposals(), before);
  check('the closed door sees what the server sends out', door.asked.some((a) => a.includes('ontology.invalid')), door.asked.join());
  same('and nothing went out for the draft: no pull request', door.asked.slice(asked), []);

  same('a second Editor still gets the same blind bytes', (await read(ben, id)).face(), benBlind.face());
  same('and the same list', (await server.ask(ben, 'GET', LIST)).face(), benList.face());
  same('with no trace of the first', leaks((await read(ben, id)).text, runA, q, [ada, cleo]), []);
  same('and no draft', (await server.ask(ben, 'GET', `${at(id)}/proposal`)).status, 409);
  const second = (await readAndJudge(ben, id, 'wrong')).json();
  same('until their own verdict, which shows both', second.verdicts.map((v) => [v.own, v.verdict]), [[false, 'worth-pursuing'], [false, 'worth-pursuing'], [true, 'wrong']]);
  same('the first sees the second by asking again', (await read(ada, id)).json().verdicts.length, 3);
}, ['1 flag off']);

/**
 * Two words of the question's first passage change places, the one at `i` and one after it: the same
 * words for the method, and other bytes. Returns the passage as it is now.
 */
function swapWords(question, i) {
  const { page, location } = question.evidence.passagesFor[0];
  const file = fs.readFileSync(pageFile(page));
  const words = file.subarray(location.start, location.end).toString().split(' ');
  const j = words.findIndex((w, n) => n > i && w !== words[i] && /^\w+$/.test(w));
  if (j < 0) throw new Error('the passage has no two words to swap');
  [words[i], words[j]] = [words[j], words[i]];
  const now = words.join(' ');
  fs.writeFileSync(pageFile(page), Buffer.concat([file.subarray(0, location.start), Buffer.from(now), file.subarray(location.end)]));
  return now;
}

await step('3 a second run', async () => {
  const q = picked.changed;
  const id = idOf(q);
  const old = (await read(ada, id)).json();
  await readAndJudge(ben, id, 'cannot-tell');
  const passage = swapWords(q, 1);
  const stale = (await read(ada, id)).json();
  same('a passage of a page that has changed since is not shown', stale.passagesFor[0].state, { status: 'page-changed' });
  await server.sync(owner);
  latest = bundle('run-b');
  const inB = new Set(latest.candidates.map((c) => keyOf(c.question)));
  same('the second run finds the questions used here again', Object.values(picked).filter((c) => !inB.has(keyOf(c.question))), []);
  same('it is loaded', (await server.ask(admin, 'POST', RUNS, { body: latest.text })).status, 204);
  const late = await judge(ada, id, { verdict: 'wrong', basis: old.basis });
  const said = late.json();
  same('a verdict on the old evidence is refused', [late.status, said.error], [409, 'basis-changed']);
  check('with the new evidence, blind', said.candidate.basis !== old.basis && said.candidate.passagesFor[0].state.text === passage, late.text);
  same('and nothing hidden in it', leaks(late.text, latest, q, [ben, cleo]).filter((w) => w !== '"verdict'), []);
  same('a verdict on the new evidence is taken', (await judge(ada, id, { verdict: 'wrong', basis: said.candidate.basis })).status, 200);
  const verdicts = (await read(ada, id)).json().verdicts;
  same('and the one from before is marked', verdicts.map((v) => [v.own, v.stale]), [[false, true], [true, false]]);

  // As the first one again: her answer to this question and to every other one goes.
  await readAndJudge(ada, idOf(picked.main), 'cannot-tell', true);
  same('erasing my verdicts', (await server.ask(ada, 'DELETE', MINE)).status, 204);
  same('makes me blind again, everywhere', [(await read(ada, id)).json().view, (await read(ada, idOf(picked.main))).json().view], ['blind', 'blind']);
  const other = (await read(ben, id)).json();
  same('others see that one was removed, and not whose', [other.verdictRemoved, other.verdicts.map((v) => v.author)], [true, [ben.pubkey]]);
  same('my key is not in the store any more', wordsIn(storeFiles(STORE), [ada.pubkey]), []);

  // At their request, by an administrator. The key is in the signed body, so no log has it.
  await readAndJudge(cleo, idOf(picked.main), 'wrong');
  const erase = (who, body = { person: cleo.pubkey }, more = {}) => server.ask(who, 'POST', ERASE, { body, ...more });
  same('an Editor may not erase another', [(await erase(ada)).status, (await read(cleo, idOf(picked.main))).json().view], [403, 'revealed']);
  same('nor may an unsigned body', (await erase(admin, undefined, { payload: false })).json(), { error: 'body-not-signed' });
  same('an Admin may', [(await erase(admin)).status, (await read(cleo, idOf(picked.main))).json().view], [204, 'blind']);
  same('and their key is gone from the store', wordsIn(storeFiles(STORE), [cleo.pubkey]), []);
}, ['3 development, flag on']);

await step('3 a paired headset', async () => {
  const id = idOf(picked.main);
  const ownKeyOnly = [403, { error: 'own-key-only' }];
  const said = (reply) => [reply.status, reply.json()];
  const given = await readAndJudge(adasHeadset, id, 'wrong');
  same("a verdict from it is its person's", [given.status, given.json().verdicts.filter((v) => v.own).map((v) => v.author)], [200, [ada.pubkey]]);
  same('it may not erase them', said(await server.ask(adasHeadset, 'DELETE', MINE)), ownKeyOnly);
  same("nor load a run as an Admin's", said(await server.ask(adminsHeadset, 'POST', RUNS, { body: latest.text })), ownKeyOnly);
  same('nor erase another', said(await server.ask(adminsHeadset, 'POST', ERASE, { body: { person: ada.pubkey } })), ownKeyOnly);
  same('the verdict is still there', (await read(ada, id)).json().view, 'revealed');
  same("the person's own key erases it", [(await server.ask(ada, 'DELETE', MINE)).status, (await read(ada, id)).json().view], [204, 'blind']);
}, ['3 a second run']);

/** The room that the desktop client joins unless told otherwise (roomStore.ts DEFAULT_ROOM). */
const ROOM = 'urn:visionclaw:room:sha256-12-deadbeefcafe';
/** Longer than a room takes to ask who may be told, and to tell them. */
const ROOM_ROUND = 1500;

await step('3 a question in a shared room', async () => {
  const id = idOf(picked.main);
  // The same people do the same things, once without and once with the question.
  const visit = async (candidate) => {
    const [holder, editor, outsider] = [await server.enterRoom(ada, ROOM), await server.enterRoom(cleo, ROOM), await server.enterRoom(viewer, ROOM)];
    await sleep(ROOM_ROUND);
    holder.say('roomState', { selected: null, held: [], ...(candidate && { candidate }) });
    await sleep(ROOM_ROUND);
    const inside = candidate ? await given(editor, outsider) : null;
    holder.say('roomState', { selected: null, held: [] });
    await sleep(ROOM_ROUND);
    const heard = [editor, outsider].map((who) => [...who.heard]);
    for (const who of [holder, editor, outsider]) await who.leave();
    await sleep(ROOM_ROUND);
    return { editor: heard[0], outsider: heard[1], inside };
  };
  const verdict = async (who, more) => {
    const { basis } = (await read(who, id)).json();
    return judge(who, id, { verdict: 'wrong', basis, room: ROOM, ...more });
  };
  const given = async (editor, outsider) => {
    const before = [editor.heard.length, outsider.heard.length];
    const reply = await verdict(ada);
    const headset = await verdict(adasHeadset, { revision: true });
    await sleep(ROOM_ROUND);
    return { reply, headset, told: [editor.heard.length, outsider.heard.length].map((n, i) => n - before[i]) };
  };

  const absent = await verdict(ada);
  same('a verdict for a room that its author is not in is refused', [absent.status, absent.json()], [403, { error: 'not-in-room' }]);
  const without = await visit();
  const shown = await visit(id);
  check('an Editor in the room is told which question is open', shown.editor.some((text) => text.includes(id)), shown.editor.join('\n'));
  check('and that it is not any more', !shown.editor.at(-1).includes('candidate'), shown.editor.at(-1));
  check('a viewer in the room hears of the people in it', without.outsider.some((text) => text.includes(ada.pubkey)));
  sameTexts('and gets the same bytes with the question as without it', shown.outsider, without.outsider);
  const { reply, headset, told } = shown.inside;
  same('a verdict given there says so', reply.json().verdicts.filter((v) => v.own).map((v) => v.inRoom), [true]);
  same('one from the headset too', headset.json().verdicts.filter((v) => v.own).map((v) => [v.revision, v.inRoom]), [[false, true], [true, true]]);
  same('neither sends a word to the room', told, [0, 0]);
  const words = /verdict|wrong|score|revealed|method/i;
  same('nothing of a verdict is in what the room said', [...shown.editor, ...shown.outsider].filter((text) => words.test(text)), []);
  same('and it can be erased', [(await server.ask(ada, 'DELETE', MINE)).status, (await read(ada, id)).json().view], [204, 'blind']);
}, ['3 a paired headset']);

/**
 * The desktop's own panel as `who` has it, with `page` selected: what they did, each with what was sent before
 * they did the next thing, and what was on the screen. The headset's requests are not looked at here: its Rust
 * tests pin them (`xr-client/rust/src/candidates/tests.rs`).
 */
let panels = 0;
async function panelOf(who, page, { narrowed, lists, readsOn = true }) {
  panels += 1;
  const [told, seen, log] = ['told', 'seen', 'log'].map((what) => path.join(WORK, `panel-${panels}-${what}`));
  fs.writeFileSync(told, JSON.stringify({
    origin: server.origin, person: Buffer.from(who.secret).toString('hex'), page, narrowed, lists, readsOn, seen,
  }));
  // Not in the way of the sockets of the room, which this process has to read meanwhile.
  const out = fs.openSync(log, 'w');
  const run = spawn(process.execPath, [path.join(CLIENT_DEPS, 'vitest/vitest.mjs'), 'run', 'src/features/co-analysis/__tests__/aboutPageLive.test.tsx'],
    { cwd: path.join(ROOT, 'client'), stdio: ['ignore', out, out], env: { ...process.env, ABOUT_PAGE_LIVE: told } });
  fs.closeSync(out);
  const code = await new Promise((done) => { run.once('exit', done); run.once('error', done); });
  if (code !== 0) throw new Error(`the panel of ${who.name}: ${fs.readFileSync(log, 'utf8').slice(-3000)}`);
  return JSON.parse(fs.readFileSync(seen, 'utf8'));
}

await step('3 questions about the selected page', async () => {
  const { nodes } = (await server.ask(owner, 'GET', '/api/graph/data')).json().data;
  const pageOf = (node) => node.metadataId ?? node.metadata_id;
  const all = await listAll(ada);
  const about = (page) => all.filter((item) => item.question.pages.includes(page));
  const asked = picked.main.question.pages[0];
  // Not named by anything of any question, its passages and evidence included.
  const everyWord = JSON.stringify([runA, latest].map((run) => run.candidates));
  const quiet = pageOf(nodes.find((n) => Number(n.id) > 0 && pageOf(n) && vaultNames.includes(pageOf(n)) && !everyWord.includes(pageOf(n))) ?? {});
  const [askedNode, quietNode] = [asked, quiet].map((page) => Number(nodes.find((n) => pageOf(n) === page)?.id));
  check('both pages are in the graph, and only one has questions',
    askedNode > 0 && quietNode > 0 && about(asked).length > 0 && about(quiet).length === 0, `${askedNode} ${quietNode} ${about(asked).length} ${about(quiet).length}`);

  /**
   * Ada and the Viewer are in one room. Ada selects the page with questions and opens one, out of the
   * whole list or a narrowed one; the Viewer selects `page` and asks for all there is to ask for.
   */
  const visit = async (narrowed, page, node) => {
    const [editor, outsider] = [await server.enterRoom(ada, ROOM), await server.enterRoom(viewer, ROOM)];
    await sleep(ROOM_ROUND);
    editor.say('roomState', { selected: askedNode, held: [] });
    outsider.say('roomState', { selected: node, held: [] });
    await sleep(ROOM_ROUND);
    const adas = await panelOf(ada, asked, { narrowed, lists: true });
    const viewers = await panelOf(viewer, page, { narrowed: true, lists: false });
    const faces = [];
    for (const id of [UNKNOWN_ID, adas.opened]) {
      for (const where of [LIST, `${LIST}?after=${id}`, at(id), `${at(id)}/proposal`]) {
        const reply = await server.ask(viewer, 'GET', where);
        faces.push(reply.face());
        if (reply.face() !== (await server.ask(viewer, 'GET', beside(where))).face()) faces.push(`unlike an unknown path: ${where}`);
      }
    }
    await sleep(ROOM_ROUND);
    const heard = [...outsider.heard];
    for (const who of [editor, outsider]) await who.leave();
    await sleep(ROOM_ROUND);
    return { adas, viewers, faces, heard };
  };
  const whole = await visit(false, quiet, quietNode);
  const narrowed = await visit(true, quiet, quietNode);
  const onAsked = await visit(true, asked, askedNode);

  const wanted = about(asked);
  same('the panel offers an Editor the questions about the page with their number',
    [whole.adas.offer, narrowed.adas.offer], Array(2).fill(`About this page (${wanted.length})`));
  same('the list has those and no others, or all', [narrowed.adas.shown.length, whole.adas.shown.length], [wanted.length, all.length]);
  same('in the order of the whole list', narrowed.adas.shown,
    whole.adas.shown.filter((_, i) => all[i].question.pages.includes(asked)));
  same('the first of them by identifier is opened', [whole.adas.opened, narrowed.adas.opened], Array(2).fill(wanted[0].id));
  const ownOnly = ['select the page', 'narrow the list'];
  const others = ({ did }) => did.filter(({ press }) => !ownOnly.includes(press));
  const names = ({ did }, page) => [encodeURIComponent(page), page].some((name) => JSON.stringify(did).includes(name));
  same('selecting a page and narrowing the list send nothing', [whole, narrowed].map(({ adas }) =>
    adas.did.filter(({ press }) => ownOnly.includes(press))),
  [[{ press: ownOnly[0], sent: [] }], ownOnly.map((press) => ({ press, sent: [] }))]);
  same('every other press sends what it sends in the whole list, and no sooner', others(narrowed.adas), others(whole.adas));
  check('reading on was one of them, and asked for the next questions', others(whole.adas).some(({ press, sent }) =>
    press === 'more questions' && sent.length === 1 && sent[0][1].startsWith(`${LIST}?after=`)), JSON.stringify(others(whole.adas)));
  check('and no request names the page', !names(narrowed.adas, asked));

  // Without reading on: the narrowed list has fewer questions than the server gives at a time.
  const [first] = all[0].question.pages;
  const short = [];
  for (const isNarrowed of [false, true]) short.push(await panelOf(ada, first, { narrowed: isNarrowed, lists: true, readsOn: false }));
  check('a narrowed list can be shorter than what the server gives at a time, with more to read',
    short[1].shown.length > 0 && short[1].shown.length < short[0].shown.length && short[0].shown.length < all.length
      && short[1].offer === `About this page (${short[1].shown.length} so far)`, `${short[1].offer} ${short.map((s) => s.shown.length)}`);
  same('and still nobody asks for the rest', short.map(({ did }) => JSON.stringify(did).includes('after=')), [false, false]);
  same('and each press sends what it sends in the whole list', others(short[1]), others(short[0]));
  same("the Viewer's panel is empty and holds no question", [onAsked.viewers.html, onAsked.viewers.items], ['', 0]);
  same('and is and sends the same on a page with questions as on one without', onAsked.viewers, narrowed.viewers);
  same('the Viewer gets the same bytes from every route on either page', onAsked.faces, narrowed.faces);
  same('and the same while somebody else narrows the list or not', narrowed.faces, whole.faces);
  same('each of them those of an unknown path', whole.faces.filter((face) => face.startsWith('unlike')), []);
  check('the Viewer hears of the people in the room', whole.heard.some((text) => text.includes(ada.pubkey)));
  sameTexts('and gets the same bytes while somebody else narrows the list or not', narrowed.heard, whole.heard);
  sameTexts('and on a page with questions as on one without', onAsked.heard, narrowed.heard);
}, ['3 a paired headset']);

await step('3 somebody loses the role', async () => {
  await readAndJudge(dana, idOf(picked.main), 'wrong');
  const reply = await server.ask(owner, 'PUT', `/api/admin/rbac/users/${dana.pubkey}/role`, { body: { role: 'viewer' } });
  if (reply.status !== 200) throw new Error(`role of dana: ${reply.status} ${reply.text}`);
  const unknown = async (method, where) => (await server.ask(dana, method, beside(where))).face();
  same('the questions are not there any more', (await server.ask(dana, 'GET', LIST)).face(), await unknown('GET', LIST));
  same('nor is one that was in the list, which looks like an erased one until the list is asked for',
    [(await read(dana, idOf(picked.main))).status, (await read(dana, idOf(picked.main))).face()], [404, await unknown('GET', at(idOf(picked.main)))]);
  same('their own verdicts can still be erased', (await server.ask(dana, 'DELETE', MINE)).status, 204);
  same('and are', wordsIn(storeFiles(STORE), [dana.pubkey]), []);
  same('and then there is nothing for them', (await server.ask(dana, 'DELETE', MINE)).face(), await unknown('DELETE', MINE));
}, ['3 development, flag on']);

// --- 6: before the erasures, while all questions are there ------------------------------------------------

await step('6 desktop client, its own code', async () => {
  const told = path.join(WORK, 'live.json');
  const secretOf = (who) => Buffer.from(who.secret).toString('hex');
  // A third run, for the test to load while a question is open. Run A would not do: an older one does
  // not replace what a newer one found.
  swapWords(picked.changed, 2);
  await server.sync(owner);
  const runC = bundle('run-c');
  fs.writeFileSync(told, JSON.stringify({
    origin: server.origin, editor: secretOf(ada), second: secretOf(cleo), admin: secretOf(admin), viewer: secretOf(viewer),
    question: idOf(picked.desk), changing: idOf(picked.changed), nextRun: runC.file,
    unknown: UNKNOWN_ID, total: latest.candidates.length, blindKeys: BLIND_KEYS,
  }));
  const report = path.join(WORK, 'live-report.json');
  const run = spawnSync(process.execPath, [path.join(CLIENT_DEPS, 'vitest/vitest.mjs'), 'run', '--reporter=json', `--outputFile=${report}`,
    'src/features/co-analysis/__tests__/live.test.ts'], {
    cwd: path.join(ROOT, 'client'), encoding: 'utf8', env: { ...process.env, CO_ANALYSIS_LIVE: told },
  });
  fs.writeFileSync(path.join(WORK, 'live.log'), `${run.stdout}\n${run.stderr}`);
  const tests = JSON.parse(fs.readFileSync(report, 'utf8')).testResults.flatMap((f) => f.assertionResults);
  check('the live test ran', tests.length > 0, run.stderr.slice(-2000));
  tests.forEach((t) => check(t.title, t.status === 'passed', t.failureMessages?.join('\n') || t.status));
  // What follows is about this run, so it is loaded even if the test did not get that far.
  latest = runC;
  same('the third run is loaded', (await server.ask(admin, 'POST', RUNS, { body: runC.text })).status, 204);
}, ['3 a second run']);

await step('6 desktop client, in a browser', async () => {
  if (!CLIENT_DIST || !CHROMIUM) {
    skip('the built client in headless Chromium', 'no built client or no Chromium was given');
    return;
  }
  // The one whose ends lie furthest apart, so that there is room for the dots of the mark.
  const { nodes } = (await server.ask(owner, 'GET', '/api/graph/data')).json().data;
  const places = new Map(nodes.map((n) => [n.metadataId ?? n.metadata_id, n.data?.position ?? n.position ?? n.data ?? n]));
  const apart = ({ question: { pages: [a, , c] } }) => {
    const [p, q] = [places.get(a), places.get(c)];
    return p && q ? Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z) : 0;
  };
  const inB = new Set(latest.candidates.map((c) => keyOf(c.question)));
  const candidate = forBrowser.filter((c) => inB.has(keyOf(c.question))).sort((a, b) => apart(b) - apart(a))[0];
  note(`the ends of its question are ${apart(candidate).toFixed(0)} apart`);
  const front = await webFront(CLIENT_DIST, server.origin);
  try {
    await useDesk({
      chromium: require('playwright-core').chromium, front: front.origin, who: cleo, evidence: EVIDENCE ?? WORK,
      candidate, id: idOf(candidate), run: latest, check, same, note,
      hidden: (text) => leaks(text, latest, candidate, [ada, ben]),
    });
  } finally {
    front.close();
  }
}, ['3 a second run']);

// --- 5, first half: a backup from before the erasures ----------------------------------------------------

const naming = (page) => latest.candidates.filter((c) => named(c).has(page)).map(idOf);
/** A page of `candidate` with as few other questions on it as possible. */
const pageOf = (candidate) => [...candidate.question.pages].sort((a, b) => naming(a).length - naming(b).length)[0];
const BACKUPS = path.join(WORK, 'backups');

/** Copy the stores with the repository's own script, which is told to look at files only. */
function backup() {
  const had = new Set(fs.existsSync(BACKUPS) ? fs.readdirSync(BACKUPS) : []);
  const run = spawnSync('bash', [path.join(ROOT, 'scripts/backup-sqlite.sh')], {
    encoding: 'utf8', cwd: WORK,
    env: { ...process.env, MODE: 'host', DATA_DIR: DATA, BACKUP_ROOT: BACKUPS,
      REQUIRED_DBS: 'settings.sqlite3 enrichment.sqlite3 kpi.sqlite3 shares.sqlite3 candidates.sqlite3' },
  });
  fs.appendFileSync(path.join(WORK, 'backup.log'), run.stdout + run.stderr);
  if (run.status !== 0) throw new Error(`backup: ${run.stderr}`);
  return path.join(BACKUPS, fs.readdirSync(BACKUPS).find((name) => !had.has(name) && fs.statSync(path.join(BACKUPS, name)).isDirectory()));
}

function restore(from, db) {
  const run = spawnSync('bash', [path.join(ROOT, 'scripts/restore-sqlite.sh'), '--backup', from, '--db', db, '--to', path.join(DATA, db), '--yes'],
    { encoding: 'utf8', cwd: WORK });
  fs.appendFileSync(path.join(WORK, 'backup.log'), run.stdout + run.stderr);
  if (run.status !== 0) throw new Error(`restore of ${db}: ${run.stderr}`);
}

let oldCopy;
let pages;
await step('5 backup', async () => {
  pages = Object.fromEntries(['turnsPrivate', 'deleted', 'twin'].map((which) => [which, pageOf(picked[which])]));
  for (const which of Object.keys(pages)) {
    for (const who of [ada, ben]) {
      const given = await readAndJudge(who, idOf(picked[which]), 'worth-pursuing');
      if (given.status !== 200) throw new Error(`verdict: ${given.status} ${given.text}`);
    }
    await server.ask(ada, 'GET', `${at(idOf(picked[which]))}/proposal`);
  }
  oldCopy = backup();
  const all = Object.values(pages);
  same('the backup has the candidates file with the names in it', wordsIn([path.join(oldCopy, 'candidates.sqlite3')], all), all);
  same('and so has the store: the search below can find them', wordsIn(storeFiles(STORE), all), all);
}, ['3 a second run']);

// --- 4 --------------------------------------------------------------------------------------------------

/** Nobody gets anything of `gone` any more, and everything else is as it was. */
async function nowhere(what, gone, was) {
  const missing = (await server.ask(ada, 'GET', at(UNKNOWN_ID))).face();
  const faces = [];
  for (const who of [ada, ben, admin, owner]) {
    for (const id of gone) {
      for (const reply of [await read(who, id), await server.ask(who, 'GET', `${at(id)}/proposal`), await judge(who, id, { verdict: 'wrong', basis: 'x' })]) {
        if (reply.face() !== missing) faces.push(`${who.name}: ${reply.face()}`);
      }
    }
  }
  check(`${what}: its questions answer like one that never was, for everyone`, gone.length > 0 && !faces.length, faces.slice(0, 3).join('\n'));
  same(`${what}: the list has all the others and no gap`, idsOf(await listAll(ben)), was.filter((id) => !gone.includes(id)));
}

/** The same page as text, with its `public` line turned. */
const turned = (text, to) => text.replace(/^public: (true|false)$/m, `public: ${to}`);
const reloaded = () => sleep(1000);
/** The list as it is before a part changes something: with the question that the part is about, or there is nothing
 *  to compare with. The server may go by one listing of the corpus for up to 30 s (ADR-2281, point 10). */
async function listBefore(candidate) {
  const begun = Date.now();
  const list = await until('the list has the question of this part', async () => {
    const was = idsOf(await listAll(ben));
    return was.includes(idOf(candidate)) && was;
  }, 40_000, 2000);
  const waited = (Date.now() - begun) / 1000;
  if (waited > 1) note(`waited ${waited.toFixed(1)} s until the list had the question of this part`);
  return list;
}

await step('4 a page turns private', async () => {
  const page = pages.turnsPrivate;
  const was = await listBefore(picked.turnsPrivate);
  const kept = (await read(ben, idOf(picked.main))).face();
  fs.writeFileSync(pageFile(page), turned(fs.readFileSync(pageFile(page), 'utf8'), false));
  same('before any sync: gone at once', (await read(ada, idOf(picked.turnsPrivate))).status, 404);
  await server.sync(owner);
  await reloaded();
  await nowhere('after the sync', naming(page), was);
  same('its name is not in the store or its log', wordsIn(storeFiles(STORE), [page]), []);
  same('nor in a backup taken now', wordsIn([path.join(backup(), 'candidates.sqlite3')], [page]), []);
  same('a question without it keeps its verdicts', (await read(ben, idOf(picked.main))).face(), kept);
}, ['5 backup']);

await step('4 a listing that is not complete', async () => {
  if (process.getuid() === 0) throw new Error('root reads every folder: run this as somebody else');
  const page = pages.deleted;
  const id = idOf(picked.deleted);
  const before = (await read(ben, id)).face();
  const aside = path.join(WORK, 'aside.md');
  write(path.join(LOCKED, 'Locked Page.md'), `${frontmatter(true, 'Locked Page')}Locked.\n`);
  fs.renameSync(pageFile(page), aside);
  fs.chmodSync(LOCKED, 0o000);
  try {
    await server.sync(owner);
    await reloaded();
    same('a page that is not listed then is not erased', wordsIn(storeFiles(STORE), [page]), [page]);
    same('though it is not shown, like one that never was', (await read(ben, id)).face(), (await read(ben, UNKNOWN_ID)).face());
    const [other, list] = [await read(ben, idOf(picked.main)), await server.ask(ben, 'GET', LIST)];
    note(`meanwhile a question on other pages is answered ${other.status}, and the list ${list.status} with ${list.json().items?.length} entries`);
  } finally {
    fs.chmodSync(LOCKED, 0o700);
    fs.renameSync(aside, pageFile(page));
  }
  await server.sync(owner);
  await reloaded();
  // Not waited for: a listing that lacked the locked folder may not hide them once a sync has seen it all.
  same('when the page is back, so are the question and its verdicts', (await read(ben, id)).face(), before);
}, ['5 backup']);

await step('4 a page is deleted', async () => {
  const page = pages.deleted;
  const was = await listBefore(picked.deleted);
  fs.rmSync(pageFile(page));
  await server.sync(owner);
  await reloaded();
  await nowhere('after a complete listing', naming(page), was);
  same('its name is not in the store or its log', wordsIn(storeFiles(STORE), [page]), []);
  same('nor in a backup taken now', wordsIn([path.join(backup(), 'candidates.sqlite3')], [page]), []);
}, ['4 a listing that is not complete']);

await step('4 a private twin of a public name', async () => {
  const page = pages.twin;
  const id = idOf(picked.twin);
  const was = await listBefore(picked.twin);
  const before = (await read(ben, id)).face();
  const twin = path.join(VAULT, 'working', `${page}.md`);
  write(twin, `${frontmatter(false, page)}Private.\n`);
  await server.sync(owner);
  await reloaded();
  await nowhere('while it is there', naming(page), was);
  same('nothing is erased', wordsIn(storeFiles(STORE), [page]), [page]);
  fs.rmSync(twin);
  await server.sync(owner);
  await reloaded();
  same('without it the question is back with its verdicts', (await read(ben, id)).face(), before);
}, ['5 backup']);

// --- 5, second half --------------------------------------------------------------------------------------

await step('5 an old copy is put back', async () => {
  const gone = [pages.turnsPrivate, pages.deleted];
  const goneIds = gone.flatMap(naming);
  for (const [what, dbs] of [
    ['the candidates file alone', ['candidates.sqlite3']],
    ['every store of the backup', fs.readdirSync(oldCopy).filter((f) => f.endsWith('.sqlite3'))],
  ]) {
    await server.stop();
    dbs.forEach((db) => restore(oldCopy, db));
    same(`${what}: the names are back in the file`, wordsIn(storeFiles(STORE), gone), gone);
    await server.start(experiment);
    const seen = new Set();
    let early = 0;
    await until('the routes answer', async () => {
      const replies = [await read(ben, goneIds[0]), await server.ask(ben, 'GET', LIST)];
      const open = replies.filter((r) => r.status !== 503);
      if (!open.length) early += 1;
      replies.filter((r) => r.status === 503).forEach((r) => seen.add(r.text));
      return open.length > 0;
    }, 300_000, 200);
    check(`${what}: before the first sync nothing is said but 503`, early > 0 && [...seen].join() === '{"error":"unavailable"}', `${early} times, ${[...seen]}`);
    await server.firstSync();
    await reloaded();
    const shown = idsOf(await listAll(ben)).filter((id) => goneIds.includes(id));
    same(`${what}: after it the erased questions are not there`, [shown, (await read(ben, goneIds[0])).status], [[], 404]);
    same(`${what}: and the sync has taken the names out of the file`, wordsIn(storeFiles(STORE), gone), []);
    same(`${what}: a question that was not erased is there with its verdict`, (await read(ben, idOf(picked.main))).json().view, 'revealed');
  }
  await outsiders(401);
}, ['4 a page turns private', '4 a page is deleted']);

await step("5 the owner's trial", async () => {
  await server.stop();
  await server.start({ ...experiment, CO_ANALYSIS_OWNER_TRIAL: '1' });
  await server.firstSync();
  const was = await listAll(ben);
  // Of another kind: what the store has from a made-up corpus is not replaced.
  const real = bundle('run-real', 'missing-link');
  const loaded = await server.ask(admin, 'POST', RUNS, { body: asReal(real) });
  same('an Admin loads a bundle with the mark of the real corpus', [loaded.status, loaded.text], [204, '']);
  const now = await listAll(ben);
  const marked = now.filter((item) => !item.synthetic);
  check('its questions are listed, and say that they are not made up', real.candidates.length > 0 && marked.length === real.candidates.length, `${marked.length} of ${real.candidates.length}`);
  same('and the others are as before', now.filter((item) => item.synthetic), was);
  const blind = (await read(ben, marked[0].id)).json();
  same('one of them is read blind, with the same mark', [blind.view, blind.synthetic], ['blind', false]);
}, ['5 an old copy is put back']);

// --- 7 --------------------------------------------------------------------------------------------------

await step('7 the logs', async () => {
  await server.stop();
  same('the server stopped by itself when told to', await server.ended, 0);
  const files = [
    ...Array.from({ length: server.runs }, (_, i) => path.join(WORK, `server-${i + 1}.log`)),
    path.join(WORK, 'backup.log'),
    ...['logs', 'telemetry', 'work'].map((d) => path.join(WORK, d)).filter((d) => fs.existsSync(d))
      .flatMap((d) => fs.readdirSync(d, { recursive: true, withFileTypes: true }).filter((f) => f.isFile()).map((f) => path.join(f.parentPath, f.name))),
  ];
  const texts = [runA, latest].flatMap((run) => run.candidates).flatMap((c) => c.evidence.passagesFor).flatMap(({ page, location }) => {
    const file = pageFile(page);
    return fs.existsSync(file) ? [fs.readFileSync(file).subarray(location.start, location.end).toString()] : [];
  }).filter((text) => text.length > 20);
  const people = [ada, ben, cleo].map((p) => Buffer.from(p.secret).toString('hex'));
  check('there is something to search', files.length > 5 && fs.statSync(files[0]).size > 10_000 && texts.length > 20 && vaultNames.length > 1000);
  const names = [...vaultNames, 'Working Filler', 'Locked Page'];
  same('no page name is in them', wordsIn(files, names), []);
  same('nor one as an address has it', wordsIn(files, names.flatMap((n) => [n.toLowerCase().replaceAll(' ', '-'), encodeURIComponent(n)])), []);
  same('no passage is in them', wordsIn(files, texts), []);
  // The request log is on, and has other paths. Addresses are searched as bytes, however written.
  const logged = files.flatMap((f) => fs.readFileSync(f, 'utf8').split('\n'));
  check('requests are in the log', logged.filter((l) => /"(GET|POST|PUT|DELETE) \/api\//.test(l)).length > 100);
  check('so are those to the path beside a candidate', logged.some((l) => l.includes(beside(at(UNKNOWN_ID)))));
  same('none to a candidate path is', logged.filter((l) => /api(\/|%2f)+candidates/i.test(l)), []);
  same('and no identifier of a question', wordsIn(files, [UNKNOWN_ID, ...ids.values()]), []);
  same('no canary, and no secret key', wordsIn(files, [CANARY, ...people]), []);
  const panics = files.flatMap((f) => fs.readFileSync(f, 'utf8').split('\n').filter((l) => l.startsWith('PANIC')));
  same('the server never panicked', panics, []);
}, ['3 a second run']);

await server.stop();
door.close();
const width = Math.max(...rows.map((r) => r.part.length));
console.log(`\n${'-'.repeat(100)}`);
for (const { part: where, name, result, detail } of rows) {
  console.log(`${result}  ${where.padEnd(width)}  ${name}${result === 'SKIP' ? ` (${detail})` : ''}`);
}
const count = (result) => rows.filter((r) => r.result === result).length;
console.log(`${count('pass')} passed, ${count('FAIL')} failed, ${count('SKIP')} skipped; logs in ${WORK}`);
process.exit(count('FAIL') + count('SKIP') > 0 ? 1 : 0);
