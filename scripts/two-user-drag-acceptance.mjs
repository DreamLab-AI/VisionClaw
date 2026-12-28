#!/usr/bin/env node
// Acceptance test for ADR-2169 item 14: a node that anybody moves, moves for everybody.
//
// Two connections to one backend, both of which drag. It checks that
//   1. each drags a node of its own and both see both nodes where the hands are;
//   2. a release by one leaves the other's hold alone;
//   3. both take the same node: the first person keeps it and the second is told once; when the first
//      lets go it is free, and the second has it only after taking it again (ADR-2169 item 15);
//   4. a connection that drops leaves the other's hold alone;
// and measures how much later the second person sees a movement than the first one does.
//
// It MOVES NODES on the server it is pointed at and does not put them back. Use a server with test
// data. To see whether a hold is still there, the hand that has it says nothing for a second: a
// message would take the node again, and a hold ends by itself only after two seconds.
//
//   node scripts/two-user-drag-acceptance.mjs --url ws://HOST:PORT/wss [options]
//
//   --token T --pubkey P       the first person's session (default: dev-mode authenticate)
//   --token-b T --pubkey-b P   the second person's (default: one person with two connections)
//   --distance U               how far each node is dragged (default 100)
//   --tolerance U              how far from the hand a held node may be seen (default 1)
//   --max-delay-ms MS          budget for the second person's delay, median (default 250)
//   --max-gap-ms MS            longest time without a new position while a hand moves (default 500)
//   --ws-module PATH           path to the `ws` package (default: client/node_modules/ws)
//
// Exit code 0 = every check passed, 1 = a check failed, 2 = could not run.

import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { Client, firstLoad, now, sleep } from './lib/drag-client.mjs';
import { arrivals, delays, distance, longestGap, median } from './lib/shared-motion.mjs';

const text = { type: 'string' };
const { values: args } = parseArgs({
  options: {
    url: text, token: text, pubkey: text, 'token-b': text, 'pubkey-b': text, 'ws-module': text,
    distance: { ...text, default: '100' },
    tolerance: { ...text, default: '1' },
    'max-delay-ms': { ...text, default: '250' },
    'max-gap-ms': { ...text, default: '500' },
  },
});
if (!args.url) {
  console.error('usage: two-user-drag-acceptance.mjs --url ws://HOST:PORT/wss [options]  (see the header)');
  process.exit(2);
}
const reach = Number(args.distance);
const tolerance = Number(args.tolerance);
const maxDelay = Number(args['max-delay-ms']);
const maxGap = Number(args['max-gap-ms']);
const PERIOD_MS = 1000 / 60;

let failed = false;
const check = (name, ok, detail) => {
  failed ||= !ok;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}  (${detail})`);
};

/** A hand: it holds one node and goes on telling the server where it is, as the clients do. */
class Hand {
  constructor(client, node) {
    this.client = client;
    this.node = node;
    this.from = [...client.pos.get(node)];
    this.at = this.from;
    this.sent = []; // {t, at}
    this.tell('nodeDragStart');
    this.goOn();
  }

  goOn() {
    this.timer = setInterval(() => this.tell('nodeDragUpdate'), PERIOD_MS);
  }

  tell(type) {
    const [x, y, z] = this.at;
    this.client.send({ type, data: { nodeId: this.node, position: { x, y, z }, timestamp: Date.now() } });
    this.sent.push({ t: now(), at: this.at });
  }

  /** Move by `by` in a straight line over `ms`, and arrive. */
  async move(by, ms = 1500) {
    const from = this.at;
    const begun = now();
    for (let share = 0; share < 1; await sleep(PERIOD_MS)) {
      share = Math.min(1, (now() - begun) / ms);
      this.at = from.map((v, i) => v + by[i] * share);
    }
    this.tell('nodeDragUpdate'); // where it arrived, also when the hand stops at once
  }

  /** Stop telling, without a word to the server: what a dropped connection does. */
  stop() {
    clearInterval(this.timer);
  }

  open() {
    this.stop();
    this.client.send({ type: 'nodeDragEnd', data: { nodeId: this.node } });
  }
}

/** After `event` the node is in `hand` and stays there while the hand says nothing. */
async function outlives(name, people, hand, event) {
  hand.stop();
  event();
  const seen = people.map((p) => p.log.length);
  await sleep(1000);
  const off = people.map((p, i) => {
    const later = arrivals(p.log.slice(seen[i]), hand.node).map((s) => distance(s.at, hand.at));
    return Math.max(distance(p.pos.get(hand.node), hand.at), ...later);
  });
  hand.goOn();
  check(name, off.every((d) => d <= tolerance), people.map((p, i) => `${p.name} up to ${off[i].toFixed(2)} off`).join(', '));
}

/** Both people see `hand`'s node where the hand is. */
function together(name, people, hand) {
  const off = people.map((p) => distance(p.pos.get(hand.node), hand.at));
  check(name, off.every((d) => d <= tolerance), people.map((p, i) => `${p.name} ${off[i].toFixed(2)} off`).join(', '));
}

let A;
let B;
try {
  const require = createRequire(import.meta.url);
  const here = path.dirname(fileURLToPath(import.meta.url));
  const WebSocket = require(args['ws-module'] ?? path.resolve(here, '../client/node_modules/ws'));
  const { url, token, pubkey } = args;
  A = new Client('first', { WebSocket, url, token, pubkey });
  B = new Client('second', { WebSocket, url, token: args['token-b'] ?? token, pubkey: args['pubkey-b'] ?? pubkey });
  const both = [A, B];
  for (const person of both) await person.open();
  await firstLoad(both);

  // One node in the middle, and the one furthest from it.
  const ids = [...A.pos.keys()].filter((id) => B.pos.has(id));
  if (ids.length < 2) throw new Error('both people need to see at least two nodes');
  const middle = ids.reduce((a, b) => (Math.hypot(...A.pos.get(b)) < Math.hypot(...A.pos.get(a)) ? b : a));
  const away = (id) => distance(A.pos.get(id), A.pos.get(middle));
  const far = ids.reduce((a, b) => (away(b) > away(a) ? b : a));
  console.log(`${ids.length} nodes; the first person takes ${middle}, the second ${far}`);

  // 1. A node each.
  let a = new Hand(A, middle);
  let b = new Hand(B, far);
  const begun = now();
  await Promise.all([a.move([reach, 0, 0]), b.move([0, reach, 0])]);
  const arrived = now();
  await sleep(1000);
  together("the first person's node is where their hand is, for both", both, a);
  together("the second person's node is where their hand is, for both", both, b);
  const own = [...delays(a.sent, arrivals(A.log, middle)), ...delays(b.sent, arrivals(B.log, far))];
  const other = [...delays(a.sent, arrivals(B.log, middle)), ...delays(b.sent, arrivals(A.log, far))];
  const shown = (list) => (list.length ? `${median(list).toFixed(0)} ms` : 'nothing seen');
  check('the other person sees a movement in time', other.length > 0 && median(other) <= maxDelay,
    `median from hand to own screen ${shown(own)}, to the other's ${shown(other)}, ${other.length} positions`);

  const gaps = both.map((p) => Math.max(...[middle, far].map((n) => longestGap(arrivals(p.log, n), begun, arrived))));
  check('both see the nodes move all the way', gaps.every((gap) => gap <= maxGap),
    both.map((p, i) => `${p.name} at most ${gaps[i].toFixed(0)} ms without a new position`).join(', '));

  // 2. One lets go.
  await outlives("the first hold outlives the second person's release", both, a, () => b.open());

  // 3. The same node: the second person takes it too and goes elsewhere, while the first moves on.
  const told = B.refusals.length;
  const taken = A.log.length;
  b = new Hand(B, middle);
  await Promise.all([a.move([reach / 2, 0, 0]), b.move([0, reach, 0])]);
  await sleep(500);
  const refused = B.refusals.slice(told).filter((r) => r.nodeId === middle && r.requires === 'free_node');
  check('the second person is told once that the node is taken', refused.length === 1, `told ${refused.length} times`);
  together('a node with two hands stays with the first', both, a);
  const steps = arrivals(A.log.slice(taken), middle);
  const strayed = steps.filter((s) => distance(s.at, b.at) < distance(s.at, a.at)).length;
  check('and never goes to the second on the way', steps.length > 0 && strayed === 0, `${strayed} of ${steps.length} positions`);
  a.open();
  await sleep(500);
  const near = Math.min(...both.map((p) => distance(p.pos.get(middle), b.at)));
  check('a refused hand does not get it by holding on', near > tolerance, `${near.toFixed(2)} away`);
  b.open();
  b = new Hand(B, middle);
  await b.move([0, 0, reach / 2], 500);
  await sleep(300);
  together('when it is free the second person can take it', both, b);

  // 4. A connection drops.
  a = new Hand(A, far);
  await a.move([0, 0, reach], 500);
  await outlives('a dropped connection leaves the other hold alone', [A], a, () => {
    b.stop();
    B.ws.terminate();
  });
  a.open();
  await sleep(200);
} catch (error) {
  console.error(`could not run: ${error.message}`);
  process.exitCode = 2;
} finally {
  A?.close();
  B?.close();
}
process.exit(process.exitCode ?? (failed ? 1 : 0));
