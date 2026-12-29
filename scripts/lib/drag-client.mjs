// One connection to /wss as the drag acceptance scripts use it: signs in, acknowledges every V5
// chunk (ADR-2141) and keeps the latest position of each node with a log of the frames.

const NODE_ID_MASK = 0x03ffffff;
const RECORD = 52;
const PERIOD_MS = 1000 / 60;
export const now = () => performance.now();
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Decode a binary position frame into {seq, nodes:[{id,x,y,z}]} (seq null for V3), or null. */
function decodeFrame(buf) {
  if (!buf || buf.length < 1) return null;
  let off;
  let seq = null;
  if (buf[0] === 0x03) off = 1;
  else if (buf[0] === 0x05 && buf.length >= 9) {
    off = 9;
    seq = buf.readBigUInt64LE(1);
  } else return null;
  const body = buf.length - off;
  if (body <= 0 || body % RECORD !== 0) return null;
  const dv = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  const nodes = [];
  for (let p = off; p < buf.length; p += RECORD) {
    nodes.push({
      id: dv.getUint32(p, true) & NODE_ID_MASK,
      x: dv.getFloat32(p + 4, true),
      y: dv.getFloat32(p + 8, true),
      z: dv.getFloat32(p + 12, true),
    });
  }
  return { seq, nodes };
}

/** One connection: latest positions, a timestamped frame log, JSON control messages. */
export class Client {
  /** `options`: `WebSocket` (the class of the `ws` package), `url`, and `token` and `pubkey` if any. */
  constructor(name, options) {
    this.name = name;
    this.options = options;
    this.pos = new Map(); // id -> [x,y,z]
    this.log = []; // {t, moved: Map(id -> distance from previous), count}
    this.frames = 0;
    this.authed = false;
    this.acks = [];
    this.refusals = []; // the `data` of each layoutWriteRefused
    this.lastSequence = null;
  }

  async open() {
    const { WebSocket, url, token, pubkey } = this.options;
    this.ws = new WebSocket(url, { perMessageDeflate: true });
    this.ws.binaryType = 'nodebuffer';
    this.ws.on('message', (data, isBinary) => (isBinary ? this.onBinary(data) : this.onText(data.toString())));
    await new Promise((res, rej) => {
      this.ws.once('open', res);
      this.ws.once('error', rej);
    });
    const auth = { type: 'authenticate' };
    if (token) auth.token = token;
    if (pubkey) auth.pubkey = pubkey;
    this.send(auth);
    const deadline = now() + 8000;
    while (!this.authed && now() < deadline) await sleep(25);
    if (!this.authed) throw new Error(`${this.name}: no authenticate_success within 8 s`);
    this.send({ type: 'requestInitialData' });
  }

  send(obj) {
    this.ws.send(JSON.stringify(obj));
  }

  /** Acknowledge a V5 chunk so the server sends the next one without waiting out its timeout. */
  ack(seq, nodes) {
    const f = Buffer.alloc(21);
    f[0] = 0x34;
    f.writeBigUInt64LE(seq, 1);
    f.writeUInt32LE(nodes, 9);
    f.writeBigUInt64LE(BigInt(Date.now()), 13);
    this.ws.send(f);
  }

  onText(s) {
    let m;
    try {
      m = JSON.parse(s);
    } catch {
      return;
    }
    if (m.type === 'authenticate_success') this.authed = true;
    if (m.type === 'authenticate_error') console.error(`${this.name}: ${m.error}`);
    if (m.type === 'layoutWriteRefused') this.refusals.push(m.data);
    if (typeof m.type === 'string' && m.type.startsWith('node')) this.acks.push({ t: now(), type: m.type });
  }

  onBinary(buf) {
    const frame = decodeFrame(buf);
    if (!frame) return;
    const { seq, nodes } = frame;
    if (seq !== null && this.lastSequence !== null && seq <= this.lastSequence) return;
    if (seq !== null) this.lastSequence = seq;
    const t = now();
    if (seq !== null) this.ack(seq, nodes.length);
    const moved = new Map();
    for (const n of nodes) {
      const prev = this.pos.get(n.id);
      if (prev) moved.set(n.id, Math.hypot(n.x - prev[0], n.y - prev[1], n.z - prev[2]));
      this.pos.set(n.id, [n.x, n.y, n.z]);
    }
    this.frames++;
    this.log.push({ t, seq, moved, positions: new Map(nodes.map(n => [n.id, [n.x, n.y, n.z]])), count: nodes.length });
  }

  close() {
    try {
      this.ws.close();
    } catch {
      /* already closed */
    }
  }
}

/** Wait until every client has its first positions and the first load has gone quiet. */
export async function firstLoad(clients, budgetMs = 20000) {
  const end = now() + budgetMs;
  while (clients.some((c) => c.frames < 1) && now() < end) await sleep(50);
  if (clients.some((c) => c.frames < 1)) throw new Error('no position frames received in 20 s');
  let last = -1;
  for (let quietSince = now(); now() < end; await sleep(100)) {
    const count = clients.reduce((sum, c) => sum + c.frames, 0);
    if (count !== last) {
      last = count;
      quietSince = now();
    } else if (now() - quietSince > 1500) break;
  }
}

/** A hand: it holds one node and goes on telling the server where it is, as the clients do. */
export class Hand {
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
