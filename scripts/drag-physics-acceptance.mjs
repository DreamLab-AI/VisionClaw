#!/usr/bin/env node
// Acceptance test for live interactive dragging (ADR "server-side holds").
//
// Two WebSocket connections to one backend. Connection A grabs a node (or two, with
// --second-node) and drags it; connection B only watches. The script measures, from B's and A's
// position streams:
//
//   * how long until the held node's neighbours move (the whole graph answering the hand);
//   * how much later B sees the same motion than A does (observer latency);
//   * the frame rate of the position stream before, during and after the hold;
//   * how long after nodeDragEnd until the graph is at rest, and that the released node rejoined
//     the simulation instead of staying pinned.
//
// It MOVES NODES on the server it is pointed at. Do not run it against a backend someone is
// using without their consent.
//
//   node scripts/drag-physics-acceptance.mjs --url ws://HOST:PORT/wss [options]
//
// Options (all optional except --url):
//   --token T --pubkey P     authenticate with a session token (default: dev-mode authenticate)
//   --node ID                node to hold (default: the node nearest the origin)
//   --second-node ID         hold a second node from the same connection (the two-controller case)
//   --neighbours a,b,c       nodes to treat as neighbours (default: the 12 nearest by position)
//   --distance U             drag distance in world units along +x (default 150)
//   --drag-ms MS             how long the drag lasts (default 1500)
//   --rate HZ                drag update rate (default 60)
//   --move-eps U             a node "moved" past this many units (default 0.05)
//   --rest-eps U             a frame counts as motion if any node moved more than this (default 0.05)
//   --quiet-ms MS            no motion frames for this long = at rest (default 500)
//   --max-settle-ms MS       settle budget for the PASS verdict (default 2000)
//   --max-neighbour-ms MS    neighbour-response budget for the PASS verdict (default 500)
//   --observe-ms MS          how long to watch after release (default 6000)
//   --ws-module PATH         path to the `ws` package (default: client/node_modules/ws)
//
// The stream is paced per client (ADR-2141): the server sends a V5 chunk
// `[0x05][u64 seq](52-byte record)*` and sends the next only after the client acknowledges it with
// `[0x34][u64 seq][u32 nodes][u64 timestamp_ms]` (21 bytes), or after the ack timeout (500 ms). A
// chunk carries only nodes that moved past the stream threshold (default 0.05) since the client
// last held them, so a graph at rest sends NOTHING. This script therefore acknowledges every V5
// chunk, reads "rest" as a quiet stream (`--quiet-ms`, default 500) and treats any record for a
// node as that node having moved. The record starts `[u32 wire_id][f32 x][f32 y][f32 z]`; the node
// id is `wire_id & 0x03FFFFFF` (crates/visionclaw-wire).
//
// Exit code 0 = every check passed, 1 = a check failed, 2 = could not run.

import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { Client, firstLoad, now, sleep } from './lib/drag-client.mjs';
import { releaseEvidence } from './lib/drag-release-evidence.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    if (!argv[i].startsWith('--')) continue;
    out[argv[i].slice(2)] = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : 'true';
  }
  return out;
}

const args = parseArgs(process.argv.slice(2));
if (!args.url) {
  console.error('usage: drag-physics-acceptance.mjs --url ws://HOST:PORT/wss [options]  (see the header)');
  process.exit(2);
}
const opt = {
  distance: Number(args.distance ?? 150),
  dragMs: Number(args['drag-ms'] ?? 1500),
  rate: Number(args.rate ?? 60),
  moveEps: Number(args['move-eps'] ?? 0.05),
  restEps: Number(args['rest-eps'] ?? 0.05),
  quietMs: Number(args['quiet-ms'] ?? 500),
  maxSettleMs: Number(args['max-settle-ms'] ?? 2000),
  maxNeighbourMs: Number(args['max-neighbour-ms'] ?? 500),
  observeMs: Number(args['observe-ms'] ?? 6000),
};

const require = createRequire(import.meta.url);
let WebSocket;
try {
  WebSocket = require(args['ws-module'] ?? path.resolve(here, '../client/node_modules/ws'));
} catch (e) {
  console.error(`cannot load the ws package (${e.message}); pass --ws-module PATH`);
  process.exit(2);
}

/** Frames per second over [t0, t1). */
function fps(client, t0, t1) {
  const n = client.log.filter((f) => f.t >= t0 && f.t < t1).length;
  return t1 > t0 ? (n * 1000) / (t1 - t0) : 0;
}

/** First time at or after t0 that any of `ids` has travelled more than eps. */
function firstMove(client, ids, t0, eps) {
  // Path length from the frame log: each frame adds how far the node moved since the last one.
  const disp = new Map(ids.map((i) => [i, 0]));
  for (const f of client.log) {
    if (f.t < t0) continue;
    for (const i of ids) {
      disp.set(i, disp.get(i) + (f.moved.get(i) ?? 0));
      if (disp.get(i) > eps) return f.t;
    }
  }
  return null;
}

const results = [];
const check = (name, ok, detail) => {
  results.push({ name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? `  (${detail})` : ''}`);
};

const connection = { WebSocket, url: args.url, token: args.token, pubkey: args.pubkey };
const A = new Client('dragger', connection);
const B = new Client('observer', connection);
let exit = 0;

try {
  await A.open();
  await B.open();
  console.log('both connections authenticated; waiting for position frames');
  await firstLoad([A, B]);

  // Choose the nodes and their neighbours.
  const ids = [...A.pos.keys()];
  const nearest = (from, k, exclude) =>
    ids
      .filter((i) => !exclude.includes(i))
      .map((i) => {
        const p = A.pos.get(i);
        return [i, Math.hypot(p[0] - from[0], p[1] - from[1], p[2] - from[2])];
      })
      .sort((a, b) => a[1] - b[1])
      .slice(0, k)
      .map((e) => e[0]);
  const nodeId = args.node
    ? Number(args.node)
    : [...ids].sort(
        (a, b) => Math.hypot(...A.pos.get(a)) - Math.hypot(...A.pos.get(b)),
      )[0];
  const held = [nodeId];
  if (args['second-node']) held.push(Number(args['second-node']));
  for (const h of held) if (!A.pos.has(h)) throw new Error(`node ${h} is not in the position stream`);
  const neighbours = args.neighbours
    ? args.neighbours.split(',').map(Number)
    : nearest(A.pos.get(nodeId), 12, held);
  console.log(`holding ${held.join(', ')}; watching neighbours ${neighbours.join(', ')}`);

  // Baseline frame rate with nothing held.
  const tBase0 = now();
  await sleep(2000);
  const baseFpsA = fps(A, tBase0, now());
  const baseFpsB = fps(B, tBase0, now());

  // Grab.
  const start = new Map(held.map((h) => [h, [...A.pos.get(h)]]));
  const tGrab = now();
  for (const h of held) {
    const p = start.get(h);
    A.send({ type: 'nodeDragStart', data: { nodeId: h, position: { x: p[0], y: p[1], z: p[2] } } });
  }

  // Drag along +x for dragMs at `rate`.
  const period = 1000 / opt.rate;
  const steps = Math.max(1, Math.round(opt.dragMs / period));
  const tFirstUpdate = now();
  for (let k = 1; k <= steps; k++) {
    const f = k / steps;
    for (const h of held) {
      const p = start.get(h);
      A.send({
        type: 'nodeDragUpdate',
        data: {
          nodeId: h,
          position: { x: p[0] + opt.distance * f, y: p[1], z: p[2] },
          timestamp: Date.now(),
        },
      });
    }
    await sleep(period);
  }
  const tRelease = now();
  const releaseSequence = B.lastSequence;
  for (const h of held) A.send({ type: 'nodeDragEnd', data: { nodeId: h } });

  // Watch the aftermath.
  await sleep(opt.observeMs);
  const tEnd = now();

  // --- Report ---------------------------------------------------------------------------
  const nA = firstMove(A, neighbours, tFirstUpdate, opt.moveEps);
  const nB = firstMove(B, neighbours, tFirstUpdate, opt.moveEps);
  const hA = firstMove(A, held, tFirstUpdate, opt.moveEps);
  const hB = firstMove(B, held, tFirstUpdate, opt.moveEps);
  const ms = (t, t0) => (t == null ? null : Math.round(t - t0));

  const report = {
    heldNodes: held,
    neighbours,
    streamFps: {
      baselineDragger: +baseFpsA.toFixed(1),
      baselineObserver: +baseFpsB.toFixed(1),
      duringHoldDragger: +fps(A, tFirstUpdate, tRelease).toFixed(1),
      duringHoldObserver: +fps(B, tFirstUpdate, tRelease).toFixed(1),
      afterReleaseObserver: +fps(B, tRelease, tEnd).toFixed(1),
    },
    heldNodeVisibleMs: { dragger: ms(hA, tFirstUpdate), observer: ms(hB, tFirstUpdate) },
    neighbourMovedMs: { dragger: ms(nA, tFirstUpdate), observer: ms(nB, tFirstUpdate) },
    observerLatencyMs: hA != null && hB != null ? Math.round(hB - hA) : null,
    grabAckMs: (() => {
      const a = A.acks.find((x) => x.type === 'nodeDragStartAck');
      return a ? Math.round(a.t - tGrab) : null;
    })(),
  };

  const evidence = releaseEvidence(B.log, tRelease, releaseSequence, held, tEnd, opt.restEps, opt.quietMs);
  report.settleMs = evidence.settleMs == null ? null : Math.round(evidence.settleMs);
  report.framesAfterRelease = evidence.frames;

  // Did the released node rejoin the simulation? A pinned node never moves after release; a free
  // one is pulled by its springs, so it travels from the drop point.
  report.releasedNodeTravel = evidence.travel;

  console.log(JSON.stringify(report, null, 2));

  check('observer saw the held node move', hB != null, `${report.heldNodeVisibleMs.observer} ms after the first update`);
  check(
    'neighbours moved while held (dragger)',
    nA != null && nA - tFirstUpdate <= opt.maxNeighbourMs,
    `${report.neighbourMovedMs.dragger} ms, budget ${opt.maxNeighbourMs}`,
  );
  check(
    'neighbours moved while held (observer)',
    nB != null && nB - tFirstUpdate <= opt.maxNeighbourMs,
    `${report.neighbourMovedMs.observer} ms, budget ${opt.maxNeighbourMs}`,
  );
  check(
    'graph at rest after release',
    report.settleMs != null && report.settleMs <= opt.maxSettleMs,
    `${report.settleMs} ms, budget ${opt.maxSettleMs}`,
  );
  check(
    'released node rejoined the physics (not left pinned)',
    Object.values(report.releasedNodeTravel).every((d) => d > opt.moveEps),
    JSON.stringify(report.releasedNodeTravel),
  );
  if (results.some((r) => !r.ok)) exit = 1;
} catch (e) {
  console.error(`could not run: ${e.message}`);
  exit = 2;
} finally {
  A.close();
  B.close();
}
process.exit(exit);
