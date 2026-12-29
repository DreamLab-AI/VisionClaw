#!/usr/bin/env node
// Acceptance test for ADR-2169 item 16: a settled layout stops being calculated, and everything
// that changes it starts it again.
//
//   1. the layout settles and no more steps are run; it says so;
//   2. somebody who joins while it rests sees the same places as those who were there;
//   3. one person takes a node: it moves for both, and the graph answers;
//   4. a second person takes another; when the first lets go the layout goes on, also while the
//      second hand is still; when both have let go it comes to rest again;
//      a node dropped far away is home before the layout rests;
//   5. two people wake it at the same moment, and one of them drops out;
//   6. a changed force, layout mode or reset starts it, and it comes to rest again;
//   7. with the switch off it goes on for ever, and with the switch on it rests.
//
// It MOVES NODES and CHANGES SETTINGS on the server it is pointed at. Use a server with test data.
//
//   node scripts/rest-acceptance.mjs --url http://HOST:PORT --token T [options]
//
//   --pubkey P          for a session that needs it
//   --settle-s S        how long the layout may take to come to rest (default 600: a reset begins
//                       from random places)
//   --speed-limit V     autoPause.equilibriumVelocityThreshold for this run; 0.1 is the old default,
//                       with which a graph of some thousand nodes does not come to rest
//   --ws-module PATH    path to the `ws` package (default: client/node_modules/ws)
//
// Exit code 0 = every check passed, 1 = a check failed, 2 = could not run.

import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { Client, firstLoad, Hand, now, sleep } from './lib/drag-client.mjs';
import { distance } from './lib/shared-motion.mjs';

const text = { type: 'string' };
const { values: args } = parseArgs({
  options: { url: text, token: text, pubkey: text, 'ws-module': text, 'speed-limit': text, 'settle-s': { ...text, default: '600' } },
});
if (!args.url || !args.token) {
  console.error('usage: rest-acceptance.mjs --url http://HOST:PORT --token T [options]  (see the header)');
  process.exit(2);
}
const settleMs = Number(args['settle-s']) * 1000;

let failed = false;
const check = (name, ok, detail) => {
  failed ||= !ok;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}  (${detail})`);
};

async function call(method, where, body) {
  const headers = { 'Content-Type': 'application/json', Authorization: `Bearer ${args.token}` };
  if (args.pubkey) headers['X-Nostr-Pubkey'] = args.pubkey;
  const answer = await fetch(`${args.url}${where}`, { method, headers, body: body && JSON.stringify(body) });
  const said = await answer.text();
  if (!answer.ok) throw new Error(`${method} ${where}: ${answer.status} ${said.slice(0, 200)}`);
  const doc = JSON.parse(said);
  return doc.data ?? doc;
}

const state = async () => {
  const s = await call('GET', '/api/graph/settlement');
  return { rests: s.telemetryLive && !s.physicsRunning && s.settlementState.isSettled && s.switchedOff === false, ...s };
};
const steps = async () => (await call('GET', '/api/layout/status')).iterations;

/** Steps run in `ms`. */
async function stepsIn(ms) {
  const before = await steps();
  await sleep(ms);
  return (await steps()) - before;
}

/** Seconds until the layout rests, or null. */
async function restsWithin(ms) {
  const begun = now();
  while (now() - begun < ms) {
    if ((await state()).rests) return (now() - begun) / 1000;
    for (const person of people) person.log.length = 0; // minutes of frames of a large graph
    await sleep(200);
  }
  return null;
}

async function comesToRest(after) {
  const took = await restsWithin(settleMs);
  check(`it comes to rest ${after}`, took !== null, took === null ? `not in ${settleMs / 1000} s, energy ${(await state()).settlementState.kineticEnergy}` : `after ${took.toFixed(1)} s`);
  const ran = await stepsIn(1500);
  check(`and stays there ${after}`, ran === 0, `${ran} steps in 1.5 s`);
}

/** `change` starts the resting layout, which then rests again. */
async function starts(name, change) {
  const before = await steps();
  await change();
  await sleep(1500);
  // A reset counts from 0 again.
  const after = await steps();
  const ran = after < before ? after : after - before;
  check(`${name} starts it`, ran > 20, `${ran} steps`);
  await comesToRest(`after ${name}`);
}

const rest = (on) => call('PUT', '/api/settings/physics', { autoPause: { pauseOnEquilibrium: on } });

const people = [];
let was;
try {
  const require = createRequire(import.meta.url);
  const here = path.dirname(fileURLToPath(import.meta.url));
  const WebSocket = require(args['ws-module'] ?? path.resolve(here, '../client/node_modules/ws'));
  const join = async (name) => {
    const url = `${args.url.replace(/^http/, 'ws')}/wss`;
    const person = new Client(name, { WebSocket, url, token: args.token, pubkey: args.pubkey });
    people.push(person);
    await person.open();
    await firstLoad([person]);
    return person;
  };
  was = await call('GET', '/api/settings/physics');

  // 1 and 2.
  const A = await join('first');
  if (args['speed-limit']) {
    await call('PUT', '/api/settings/physics', { autoPause: { equilibriumVelocityThreshold: Number(args['speed-limit']) } });
  }
  await rest(true);
  await comesToRest('at first');
  const B = await join('second');
  const shared = [...A.pos.keys()].filter((id) => B.pos.has(id));
  const apart = Math.max(...shared.map((id) => distance(A.pos.get(id), B.pos.get(id))));
  check('who joins while it rests sees the same places', shared.length === A.pos.size && shared.length > 1 && apart < 0.5,
    `${shared.length} of ${A.pos.size} nodes, at most ${apart.toFixed(3)} apart`);
  check('and does not wake it', (await stepsIn(1000)) === 0, 'steps in 1 s');

  // 3. The node with the most links in the middle of things, and one far from it.
  const graph = await call('GET', '/api/graph/data');
  const links = new Map(shared.map((id) => [id, new Set()]));
  for (const { source, target } of graph.edges) {
    links.get(Number(source))?.add(Number(target));
    links.get(Number(target))?.add(Number(source));
  }
  const hub = shared.reduce((a, b) => (links.get(b).size > links.get(a).size ? b : a));
  const far = shared.reduce((a, b) => (distance(A.pos.get(b), A.pos.get(hub)) > distance(A.pos.get(a), A.pos.get(hub)) ? b : a));
  const near = [...links.get(hub)].filter((id) => A.pos.has(id) && id !== far);
  const from = new Map(near.map((id) => [id, [...B.pos.get(id)]]));
  let a = new Hand(A, hub);
  await a.move([120, 0, 0]);
  await sleep(700);
  const off = [A, B].map((p) => distance(p.pos.get(hub), a.at));
  check('a node taken from a resting layout moves for both', off.every((d) => d <= 1), off.map((d) => `${d.toFixed(2)} off`).join(', '));
  const followed = near.filter((id) => distance(B.pos.get(id), from.get(id)) > 1).length;
  check('and the graph answers', followed > near.length / 2, `${followed} of ${near.length} neighbours moved`);

  // 4. The second hand keeps still long enough for the energy to fall.
  let b = new Hand(B, far);
  await b.move([0, 80, 0]);
  a.open();
  await sleep(8000);
  const held = await stepsIn(1000);
  check('it goes on while the second person holds a node still', held > 20, `${held} steps in 1 s, 8 s after the first let go`);
  check("and the second person's node is in their hand", distance(A.pos.get(far), b.at) <= 1, `${distance(A.pos.get(far), b.at).toFixed(2)} off`);
  b.open();
  await comesToRest('when both have let go');

  // A node with one link, dropped far away: it must be home before the layout rests. A pin on
  // another node wakes it without changing a force, so what still moves then had been cut short.
  const leaf = shared.filter((id) => id !== hub && id !== far && links.get(id).size > 0)
    .reduce((a, b) => (links.get(b).size < links.get(a).size ? b : a));
  a = new Hand(A, leaf);
  await a.move([150, 0, 0]);
  a.open();
  await comesToRest('after a node was dropped far away');
  const places = new Map([...A.pos].map(([id, at]) => [id, [...at]]));
  const [x, y, z] = A.pos.get(far);
  A.send({ type: 'nodePin', data: { nodeId: far, position: { x, y, z } } });
  await sleep(200);
  A.send({ type: 'nodeUnpin', data: { nodeId: far } });
  await sleep(1000);
  check('a pin starts it', !(await state()).rests, 'running a second later');
  await comesToRest('after a pin was set and taken off');
  // A large graph creeps on as a whole for long after it has settled, so it is held against the others.
  const went = (id) => distance(A.pos.get(id), places.get(id));
  const others = shared.filter((id) => id !== leaf && id !== far).map(went).sort((x, y) => x - y);
  const usual = others[Math.floor(others.length * 0.99)];
  check('the dropped node had come home before it rested', went(leaf) <= Math.max(1, usual),
    `it went ${went(leaf).toFixed(2)} further, 99 of 100 others at most ${usual.toFixed(2)}; ${distance(places.get(leaf), a.at).toFixed(1)} from where it was dropped`);

  // 5. Both at once, and one connection drops.
  a = new Hand(A, hub);
  b = new Hand(B, far);
  await Promise.all([a.move([-60, 0, 0], 700), b.move([0, -60, 0], 700)]);
  await sleep(500);
  const both = [distance(B.pos.get(hub), a.at), distance(A.pos.get(far), b.at)];
  check('two people wake it at once and each sees the other', both.every((d) => d <= 1), both.map((d) => `${d.toFixed(2)} off`).join(', '));
  b.stop();
  B.ws.terminate();
  await sleep(4000);
  check('it goes on when one drops out', (await stepsIn(1000)) > 20, 'the first still holds');
  a.open();
  await comesToRest('when the last has let go');

  // 6. Settings.
  const { repelK, scalingRatio, linLogMode, layoutMode } = was;
  const force = (k) => (linLogMode ? { scalingRatio: scalingRatio * k } : { repelK: repelK * k });
  await starts('a small change of a force', () => call('PUT', '/api/settings/physics', force(1.02)));
  await starts('the force set back', () => call('PUT', '/api/settings/physics', force(1)));
  await starts('a layout mode', () => call('POST', '/api/layout/mode', { mode: 'radial', transitionMs: 0 }));
  await starts('the first layout mode', () => call('POST', '/api/layout/mode', { mode: layoutMode, transitionMs: 0 }));
  await starts('a reset of the layout', () => call('POST', '/api/settings/physics/reset-layout'));
  await call('PUT', '/api/settings/physics', { enabled: false });
  await sleep(500);
  const off_ = await state();
  check('switched off, it says so', off_.switchedOff === true && !off_.physicsRunning, `switchedOff ${off_.switchedOff}`);
  await starts('physics switched on', () => call('PUT', '/api/settings/physics', { enabled: true }));

  // 7. The switch.
  await rest(false);
  await sleep(5000);
  const on = await stepsIn(1000);
  check('with the switch off it goes on', on > 20, `${on} steps in 1 s, 5 s later`);
  await call('POST', '/api/settings/physics/reset-layout');
  const kept = (await call('GET', '/api/settings/physics')).autoPause.pauseOnEquilibrium;
  check('a reset leaves the switch off', kept === false, `pauseOnEquilibrium ${kept}`);
  await rest(true);
  await comesToRest('with the switch on');
} catch (error) {
  console.error(`could not run: ${error.message}`);
  process.exitCode = 2;
} finally {
  for (const person of people) person.close();
  if (was) {
    const { enabled, repelK, scalingRatio, layoutMode, autoPause } = was;
    await call('PUT', '/api/settings/physics', { enabled, repelK, scalingRatio, layoutMode, autoPause }).catch((e) => {
      console.error(`settings not put back: ${e.message}`);
      process.exitCode = 2;
    });
  }
}
process.exit(process.exitCode ?? (failed ? 1 : 0));
