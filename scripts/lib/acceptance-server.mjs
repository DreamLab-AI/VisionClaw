// A real visionclaw-server process on loopback for the acceptance scripts: started with an environment
// of its own and nothing inherited, asked with real NIP-98 signatures, and stopped again.

import { spawn } from 'node:child_process';
import { createHash, randomInt, randomUUID } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const sha256 = (data) => createHash('sha256').update(data).digest('hex');

/** Ask `probe` until it gives something, or fail after `ms`. */
export async function until(what, probe, ms = 180_000, every = 250) {
  const end = Date.now() + ms;
  for (;;) {
    const got = await probe();
    if (got) return got;
    if (Date.now() > end) throw new Error(`waited ${ms / 1000} s in vain: ${what}`);
    await sleep(every);
  }
}

/** A loopback port above 20000 that is free now. */
export async function freePort() {
  for (;;) {
    const port = randomInt(20001, 32000);
    const free = await new Promise((done) => {
      const probe = net.createServer();
      probe.once('error', () => done(false));
      probe.listen(port, '127.0.0.1', () => probe.close(() => done(true)));
    });
    if (free) return port;
  }
}

/** A person with a key. `tools` is `nostr-tools/pure`. */
export function person(name, tools) {
  const secret = tools.generateSecretKey();
  const sign = (event) => tools.finalizeEvent(event, secret);
  return { name, secret, pubkey: tools.getPublicKey(secret), sign };
}

/** The `Authorization` header of NIP-98; a body is covered by its hash unless `payload` is false. */
export function nip98(who, url, method, body, payload = true) {
  // Without the nonce two signatures of one second for one address are the same one, which counts once.
  const tags = [['u', url], ['method', method], ['nonce', randomUUID()]];
  if (body && payload) tags.push(['payload', sha256(body)]);
  const event = who.sign({ kind: 27235, created_at: Math.floor(Date.now() / 1000), tags, content: '' });
  return `Nostr ${Buffer.from(JSON.stringify(event)).toString('base64')}`;
}

/**
 * An outgoing proxy that lets nothing through and remembers who was asked for. The server gets it as its
 * only way out, so that a request to GitHub, for one, is seen here and reaches nobody.
 */
export async function closedDoor() {
  const asked = [];
  const server = http.createServer((req, res) => {
    asked.push(req.url);
    res.writeHead(403).end();
  });
  server.on('connect', (req, socket) => {
    asked.push(req.url);
    socket.end('HTTP/1.1 403 Forbidden\r\n\r\n');
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  return { asked, url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}

export class Server {
  /**
   * @param {{bin: string, dir: string, env: Record<string, string>, libraries?: string}} options
   *   `dir` gets the data, the logs and the working directory.
   */
  constructor(options) {
    this.options = options;
    this.runs = 0;
    // However this process ends, the server does not outlive it.
    process.on('exit', () => this.child?.kill('SIGKILL'));
    for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => process.exit(2));
  }

  async start(env = {}) {
    await this.stop();
    const { bin, dir, libraries } = this.options;
    const port = await freePort();
    this.runs += 1;
    this.origin = `http://127.0.0.1:${port}`;
    this.logFile = path.join(dir, `server-${this.runs}.log`);
    const work = path.join(dir, 'work');
    fs.mkdirSync(work, { recursive: true });
    const log = fs.openSync(this.logFile, 'w');
    this.child = spawn(bin, [], {
      cwd: work,
      stdio: ['ignore', log, log],
      env: {
        PATH: '/usr/bin:/bin',
        HOME: work,
        TMPDIR: work,
        NO_COLOR: '1',
        ...(libraries && { LD_LIBRARY_PATH: libraries }),
        CUDA_VISIBLE_DEVICES: '',
        BIND_ADDRESS: '127.0.0.1',
        SYSTEM_NETWORK_PORT: String(port),
        DATA_DIR: path.join(dir, 'data'),
        SOLID_DATA_ROOT: path.join(dir, 'solid'),
        LOG_DIR: path.join(dir, 'logs'),
        TELEMETRY_LOG_DIR: path.join(dir, 'telemetry'),
        ...this.options.env,
        ...env,
      },
    });
    fs.closeSync(log);
    this.ended = new Promise((done) => this.child.once('exit', (code, signal) => done(code ?? signal)));
    this.child.once('error', (error) => fs.appendFileSync(this.logFile, `cannot start: ${error.message}\n`));
    const answers = async () => {
      if (this.child.exitCode !== null || this.child.pid === undefined) {
        throw new Error(`the server ended while starting; see ${this.logFile}`);
      }
      return fetch(`${this.origin}/api/health`).then((r) => r.ok, () => false);
    };
    await until('the server answers', answers, 120_000, 50);
  }

  log() {
    return fs.readFileSync(this.logFile, 'utf8');
  }

  /** The sync that every start begins with has ended. */
  async firstSync() {
    await until('the first sync', () => /GitHub sync (complete!|failed)/.test(this.log()), 300_000);
    if (/GitHub sync failed/.test(this.log())) throw new Error(`the first sync failed; see ${this.logFile}`);
  }

  async stop() {
    if (!this.child || this.child.exitCode !== null || this.child.signalCode !== null) return;
    this.child.kill('SIGTERM');
    const late = setTimeout(() => this.child.kill('SIGKILL'), 40_000);
    await this.ended;
    clearTimeout(late);
  }

  /** One request. `who` is a person, or nothing for an unsigned one. */
  async ask(who, method, where, { body, payload = true, headers = {} } = {}) {
    const url = `${this.origin}${where}`;
    const text = body === undefined || typeof body === 'string' ? body : JSON.stringify(body);
    const reply = await fetch(url, {
      method,
      body: text,
      headers: {
        // While a command runs, this process does not see that the server has closed a kept connection.
        Connection: 'close',
        ...(text !== undefined && { 'Content-Type': 'application/json' }),
        ...(who && { Authorization: nip98(who, url, method, text, payload) }),
        ...headers,
      },
    });
    return new Reply(reply, await reply.text());
  }

  /** `who` at a desk in the shared room `room`, over the graph socket as the desktop client does it. */
  async enterRoom(who, room) {
    const socket = new WebSocket(`${this.origin.replace('http', 'ws')}/wss`, {
      // The server takes a socket only from a page of its own origin, or one it was told of.
      headers: { Origin: this.origin, Authorization: nip98(who, `${this.origin}/wss`, 'GET') },
    });
    const heard = [];
    socket.addEventListener('message', ({ data }) => {
      // Positions are binary, and what is said of the graph is not about the room.
      if (typeof data === 'string' && /"type":"room/.test(data)) heard.push(data);
    });
    await new Promise((done, failed) => {
      socket.addEventListener('open', done, { once: true });
      socket.addEventListener('error', () => failed(new Error(`${who.name} cannot open the graph socket`)), { once: true });
    });
    const say = (type, data) => socket.send(JSON.stringify({ type, data }));
    say('roomJoin', { room, name: who.name });
    await until(`${who.name} is in the room`, () => heard.some((text) => text.includes('"roomJoined"')), 20_000, 50);
    return {
      /** Every text about the room, as it came. */
      heard,
      say,
      leave: async () => {
        const closed = new Promise((done) => socket.addEventListener('close', done, { once: true }));
        socket.close();
        await closed;
      },
    };
  }

  /** Read the corpus again, as the owner, and wait for it. */
  async sync(owner) {
    const reply = await this.ask(owner, 'POST', '/api/admin/sync');
    if (reply.status !== 200) throw new Error(`the sync was refused: ${reply.status} ${reply.text.slice(0, 200)}`);
    return reply.json();
  }
}

/** Headers that differ between two answers of the same kind. */
const PASSING = /^(date|x-ratelimit-.*|x-request-id)$/;

class Reply {
  constructor(reply, text) {
    this.status = reply.status;
    this.text = text;
    this.headers = Object.fromEntries([...reply.headers].filter(([name]) => !PASSING.test(name)));
  }

  json() {
    return JSON.parse(this.text);
  }

  /** All that a caller can tell two answers apart by. */
  face() {
    return JSON.stringify([this.status, Object.entries(this.headers).sort(), this.text]);
  }
}

const TYPES = {
  '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm',
  '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2',
};

/**
 * The built client on a port of its own, with `/api` and the sockets passed on to `backend` as nginx does:
 * the `Host` header stays, since it is part of what the browser signs.
 */
export async function webFront(dist, backend) {
  const { hostname, port } = new URL(backend);
  const passOn = (req) => ({ hostname, port, path: req.url, method: req.method, headers: req.headers });
  const front = http.createServer((req, res) => {
    const { pathname } = new URL(req.url, 'http://front');
    if (/^\/(api|settings)(\/|$)/.test(pathname)) {
      const up = http.request(passOn(req), (answer) => {
        res.writeHead(answer.statusCode, answer.rawHeaders);
        answer.pipe(res);
      });
      up.on('error', () => res.writeHead(502).end());
      req.pipe(up);
      return;
    }
    const wanted = path.join(dist, path.normalize(decodeURIComponent(pathname)));
    const file = fs.statSync(wanted, { throwIfNoEntry: false })?.isFile() ? wanted : path.join(dist, 'index.html');
    res.writeHead(200, {
      'Content-Type': TYPES[path.extname(file)] ?? 'application/octet-stream',
      'Cross-Origin-Opener-Policy': 'same-origin',
      'Cross-Origin-Embedder-Policy': 'require-corp',
    });
    fs.createReadStream(file).pipe(res);
  });
  front.on('upgrade', (req, socket, head) => {
    const up = net.connect(Number(port), hostname, () => {
      const lines = req.rawHeaders.reduce((all, part, i) => all + part + (i % 2 ? '\r\n' : ': '), '');
      up.write(`${req.method} ${req.url} HTTP/1.1\r\n${lines}\r\n`);
      up.write(head);
      up.pipe(socket).pipe(up);
    });
    const end = () => { up.destroy(); socket.destroy(); };
    up.on('error', end);
    socket.on('error', end);
  });
  await new Promise((done) => front.listen(0, '127.0.0.1', done));
  const close = () => { front.closeAllConnections(); front.close(); };
  return { origin: `http://127.0.0.1:${front.address().port}`, close };
}
