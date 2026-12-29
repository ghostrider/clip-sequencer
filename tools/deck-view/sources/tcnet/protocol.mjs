// TCNet (TC Supply / ShowKontrol; Pioneer's PRO DJ LINK Bridge speaks it): packet layouts and a UDP node.
// Every offset here is from the published "TCNet Link Specification V3.5.1B" (summary and open points:
// docs/tcnet-notes.md). Little endian throughout. Nothing here is verified against a real Bridge yet.
import dgram from "node:dgram";
import os from "node:os";
import { EventEmitter } from "node:events";

// TCNET_PORT_BASE moves the three broadcast ports (60000..60002) for tests on a machine where Windows has reserved
// them (netsh int ipv4 show excludedportrange protocol=udp). Real TCNet devices only use 60000..60002.
const BASE = +(process.env.TCNET_PORT_BASE || 60000);
export const PORT = { BROADCAST: BASE, TIME: BASE + 1, DATA: BASE + 2, UNICAST_FIRST: 65023, UNICAST_LAST: 65535 };
export const MSG = { OPT_IN: 2, OPT_OUT: 3, STATUS: 5, TIME_SYNC: 10, ERROR: 13, REQUEST: 20, APP: 30, CONTROL: 101,
  TEXT: 128, KEYBOARD: 132, DATA: 200, FILE: 204, TIME: 254 };
export const DATA = { METRICS: 2, METADATA: 4, BEAT_GRID: 8, CUE: 12, SMALL_WAVE: 16, BIG_WAVE: 32, MIXER: 150 };
export const NODE_TYPE = { AUTO: 1, MASTER: 2, SLAVE: 4, REPEATER: 8 };
export const OPTION = { NEED_AUTH: 1, TCNCM: 2, TCNASDP: 4, DND: 8 };
/** Layer state (time packet, metrics, status). */
export const STATE = { IDLE: 0, PLAYING: 3, LOOPING: 4, PAUSED: 5, STOPPED: 6, CUE_DOWN: 7, PLATTER_DOWN: 8, FFWD: 9, FFRV: 10, HOLD: 11 };
/** Error / notification codes. */
export const CODE = { UNKNOWN: 1, NOT_POSSIBLE: 13, EMPTY: 14, OK: 255 };
/** Layers 1..8 in data packets: 1-4 decks, 5 = A, 6 = B, 7 = master out, 8 = reserved ("C" in time and status packets). */
export const LAYERS = 8;
export const HEADER = 24;
/** Data packets that come split over several packets (size, total, packet number at 26, 30, 34; payload from 42). */
export const MULTI = new Set([DATA.BEAT_GRID, DATA.SMALL_WAVE, DATA.BIG_WAVE]);

/** The spec's node timer: microseconds within the current second (0..999999). */
export const micros = () => Number((process.hrtime.bigint() / 1000n) % 1000000n);
const str = (b, o, n) => b.toString("latin1", o, o + n).replace(/\0[\s\S]*$/, "").trim();
const put = (b, s, o, n) => b.write(String(s).slice(0, n), o, n, "latin1");

// ---- Management header (bytes 0..23) -------------------------------------------------------------------------

/** New packet of `size` bytes with our header. `me`: { nodeId, name, nodeType, options, major, minor, seq }. */
export function header(me, type, size) {
  const b = Buffer.alloc(size);
  b.writeUInt16LE(me.nodeId, 0);
  b[2] = me.major; b[3] = me.minor;
  b.write("TCN", 4, "latin1");
  b[7] = type;
  put(b, me.name, 8, 8);
  me.seq = (me.seq + 1) & 0xff; b[16] = me.seq;
  b[17] = me.nodeType;
  b.writeUInt16LE(me.options, 18);
  b.writeUInt32LE(micros(), 20);
  return b;
}

export function parseHeader(b) {
  if (b.length < HEADER || b.toString("latin1", 4, 7) !== "TCN") return null;
  return { nodeId: b.readUInt16LE(0), major: b[2], minor: b[3], type: b[7], name: str(b, 8, 8), seq: b[16],
    nodeType: b[17], options: b.readUInt16LE(18), timestamp: b.readUInt32LE(20) };
}

// ---- Packets we send -----------------------------------------------------------------------------------------

/** Opt-in (68 bytes): node count 24, listener port 26, uptime 28 (s, rolls over every 12 h), vendor 32 (16),
 *  application 48 (16), version 64..66. */
export function optIn(me, { nodeCount, listenerPort, uptime }) {
  const b = header(me, MSG.OPT_IN, 68);
  b.writeUInt16LE(nodeCount, 24);
  b.writeUInt16LE(listenerPort, 26);
  b.writeUInt16LE(uptime % 43200, 28);
  put(b, me.vendor, 32, 16);
  put(b, me.app, 48, 16);
  [b[64], b[65], b[66]] = me.version;
  return b;
}
export const parseOptIn = b => b.length < 68 ? null : ({ nodeCount: b.readUInt16LE(24), listenerPort: b.readUInt16LE(26),
  uptime: b.readUInt16LE(28), vendor: str(b, 32, 16), app: str(b, 48, 16), version: [b[64], b[65], b[66]] });

/** Opt-out (28 bytes): node count 24, listener port 26. */
export function optOut(me, { nodeCount, listenerPort }) {
  const b = header(me, MSG.OPT_OUT, 28);
  b.writeUInt16LE(nodeCount, 24);
  b.writeUInt16LE(listenerPort, 26);
  return b;
}

/** Request (26 bytes): data type 24, layer 25. Unicast to the master's listener port. */
export function request(me, dataType, layer) {
  const b = header(me, MSG.REQUEST, 26);
  b[24] = dataType; b[25] = layer;
  return b;
}

/** Time sync (32 bytes): step 24 (0 = initialise, 1 = response), listener port 26, remote timestamp 28. */
export function timeSync(me, { step, listenerPort, remoteTimestamp }) {
  const b = header(me, MSG.TIME_SYNC, 32);
  b[24] = step;
  b.writeUInt16LE(listenerPort, 26);
  b.writeUInt32LE(remoteTimestamp, 28);
  return b;
}
export const parseTimeSync = b => b.length < 32 ? null : ({ step: b[24], listenerPort: b.readUInt16LE(26), remoteTimestamp: b.readUInt32LE(28) });

/** Error / notification (30 bytes): data type 24, layer 25, code 26 (u16), message type of the request 28 (u16). */
export function errorPacket(me, { dataType, layer, code, messageType }) {
  const b = header(me, MSG.ERROR, 30);
  b[24] = dataType; b[25] = layer;
  b.writeUInt16LE(code, 26);
  b.writeUInt16LE(messageType, 28);
  return b;
}
export const parseError = b => b.length < 30 ? null : ({ dataType: b[24], layer: b[25], code: b.readUInt16LE(26), messageType: b.readUInt16LE(28) });

// ---- Status (300 bytes) --------------------------------------------------------------------------------------
// node count 24, listener port 26, layer sources 34..41, layer status 42..49, track IDs 50..81 (u32 each),
// SMPTE mode 83, auto master mode 84, layer names 172..299 (16 each).

export function parseStatus(b) {
  if (b.length < 85) return null;
  const layers = [];
  for (let i = 0; i < LAYERS; i++) layers.push({ source: b[34 + i], state: b[42 + i], trackId: b.readUInt32LE(50 + i * 4),
    name: b.length >= 172 + (i + 1) * 16 ? str(b, 172 + i * 16, 16) : "" });
  return { nodeCount: b.readUInt16LE(24), listenerPort: b.readUInt16LE(26), layers, smpteMode: b[83], autoMaster: b[84] };
}

export function status(me, { nodeCount = 0, listenerPort, layers }) {
  const b = header(me, MSG.STATUS, 300);
  b.writeUInt16LE(nodeCount, 24);
  b.writeUInt16LE(listenerPort, 26);
  layers.forEach((l, i) => {
    b[34 + i] = l.source ?? i + 1;
    b[42 + i] = l.state ?? 0;
    b.writeUInt32LE(l.trackId ?? 0, 50 + i * 4);
    put(b, l.name ?? "", 172 + i * 16, 16);
  });
  return b;
}

// ---- Time packet (162 bytes) ---------------------------------------------------------------------------------
// Per layer i (0..7 = 1, 2, 3, 4, A, B, M, C): current time ms 24+4i, total time ms 56+4i, beat marker 88+i
// (0 unknown, 1..4), layer state 96+i, on air (fader 0..255) 154+i. SMPTE fields 104..153 are not used here.

export function parseTime(b) {
  if (b.length < 104) return null;
  const layers = [];
  for (let i = 0; i < LAYERS; i++) layers.push({ timeMs: b.readUInt32LE(24 + i * 4), totalMs: b.readUInt32LE(56 + i * 4),
    beatMarker: b[88 + i], state: b[96 + i], onAir: b.length >= 162 ? b[154 + i] : null });
  return { layers };
}

export function timePacket(me, layers) {
  const b = header(me, MSG.TIME, 162);
  layers.forEach((l, i) => {
    b.writeUInt32LE(Math.max(0, Math.round(l.timeMs ?? 0)), 24 + i * 4);
    b.writeUInt32LE(Math.round(l.totalMs ?? 0), 56 + i * 4);
    b[88 + i] = l.beatMarker ?? 0;
    b[96 + i] = l.state ?? 0;
    b[154 + i] = l.onAir ?? 0;
  });
  return b;
}

// ---- Data packets (type 200): data type 24, layer 25 ---------------------------------------------------------

/** Metrics (122 bytes): state 27, sync master 29, beat marker 31, track length ms 32, position ms 36, speed 40
 *  (32768 = 100 %), beat number 57, BPM 112, pitch bend 116 (u16, 32768 = 100 %), track ID 118. */
export function parseMetrics(b) {
  if (b.length < 122) return null;
  return { layer: b[25], state: b[27], syncMaster: b[29], beatMarker: b[31], lengthMs: b.readUInt32LE(32),
    positionMs: b.readUInt32LE(36), speed: b.readUInt32LE(40), beatNumber: b.readUInt32LE(57),
    bpmRaw: b.readUInt32LE(112), pitchBend: b.readUInt16LE(116), trackId: b.readUInt32LE(118) };
}

/** BPM from the metrics value. The spec gives the range "0.01~999.99" for a u32 and no unit; hundredths is
 *  assumed (docs/tcnet-notes.md, open point). */
export const bpmOf = raw => raw / 100;

export function metrics(me, m) {
  const b = header(me, MSG.DATA, 122);
  b[24] = DATA.METRICS; b[25] = m.layer;
  b[27] = m.state; b[29] = m.syncMaster ?? 0; b[31] = m.beatMarker ?? 0;
  b.writeUInt32LE(Math.round(m.lengthMs), 32);
  b.writeUInt32LE(Math.max(0, Math.round(m.positionMs)), 36);
  b.writeUInt32LE(m.speed ?? 32768, 40);
  b.writeUInt32LE(m.beatNumber ?? 0, 57);
  b.writeUInt32LE(Math.round(m.bpm * 100), 112);
  b.writeUInt16LE(Math.min(65535, m.pitchBend ?? 32768), 116);
  b.writeUInt32LE(m.trackId ?? 0, 118);
  return b;
}

/** Text field of the metadata packet: UTF-8 before protocol 3.5, UTF-16 from 3.5 on (byte order not stated;
 *  little endian like everything else, big endian if the bytes say so). */
export function decodeText(buf, sender) {
  const utf16 = sender.major > 3 || (sender.major === 3 && sender.minor >= 5);
  const looksLE = buf.length > 1 && buf[0] !== 0 && buf[1] === 0, looksBE = buf.length > 1 && buf[0] === 0 && buf[1] !== 0;
  if (looksBE) return trimNul(Buffer.from(buf).swap16().toString("utf16le"));
  if (utf16 || looksLE) return trimNul(buf.toString("utf16le"));
  return trimNul(buf.toString("utf8"));
}
const trimNul = s => s.replace(/\0[\s\S]*$/, "").trim();

/** Metadata (548 bytes): artist 29 (256), title 285 (256), key 541 (u16), track ID 543 (u32). */
export function parseMetadata(b, sender) {
  if (b.length < 547) return null;
  return { layer: b[25], artist: decodeText(b.subarray(29, 285), sender), title: decodeText(b.subarray(285, 541), sender),
    key: b.readUInt16LE(541), trackId: b.readUInt32LE(543) };
}

export function metadata(me, { layer, artist, title, key = 0, trackId = 0 }) {
  const b = header(me, MSG.DATA, 548);
  b[24] = DATA.METADATA; b[25] = layer;
  Buffer.from(artist.slice(0, 127), "utf16le").copy(b, 29);
  Buffer.from(title.slice(0, 127), "utf16le").copy(b, 285);
  b.writeUInt16LE(key, 541);
  b.writeUInt32LE(trackId, 543);
  return b;
}

/** One packet of split data: total size 26, total packets 30, packet number 34, cluster size 38, payload 42+. */
export const parseChunk = b => b.length < 42 ? null : ({ dataType: b[24], layer: b[25], size: b.readUInt32LE(26),
  total: b.readUInt32LE(30), packetNo: b.readUInt32LE(34), cluster: b.readUInt32LE(38), payload: b.subarray(42) });

/** Split `data` into data packets of at most `per` payload bytes (beat grid 2400, small wave 2400, big wave 4800). */
export function chunks(me, dataType, layer, data, per) {
  const total = Math.max(1, Math.ceil(data.length / per)), out = [];
  for (let i = 0; i < total; i++) {
    const part = data.subarray(i * per, (i + 1) * per), b = header(me, MSG.DATA, 42 + part.length);
    b[24] = dataType; b[25] = layer;
    b.writeUInt32LE(data.length, 26);
    b.writeUInt32LE(total, 30);
    b.writeUInt32LE(i, 34);
    b.writeUInt32LE(dataType === DATA.SMALL_WAVE ? 0 : per, 38);
    part.copy(b, 42);
    out.push(b);
  }
  return out;
}

/** Beat grid payload: 8 bytes per beat at beat number × 8: beat number (u16), type (20 = downbeat, 10 = upbeat),
 *  reserved, time in ms (u32). Empty slots (all zero) are skipped. */
export function decodeBeatGrid(data) {
  const beats = [];
  for (let o = 0; o + 8 <= data.length; o += 8) {
    const beat = data.readUInt16LE(o), type = data[o + 2], ms = data.readUInt32LE(o + 4);
    if (!beat && !type && !ms) continue;
    beats.push({ beat, downbeat: type === 20, ms });
  }
  return beats;
}

export function encodeBeatGrid(beats) {
  const n = beats.reduce((m, b) => Math.max(m, b.beat), 0) + 1, data = Buffer.alloc(n * 8);
  for (const b of beats) {
    data.writeUInt16LE(b.beat, b.beat * 8);
    data[b.beat * 8 + 2] = b.downbeat ? 20 : 10;
    data.writeUInt32LE(Math.round(b.ms), b.beat * 8 + 4);
  }
  return data;
}

/** Waveform payload (small: 1200 bars; big: depends on track length): pairs of bar colour and bar level. The
 *  spec says "odd bytes are levels, even bytes colours", counted from 0: byte 0 colour, byte 1 level. */
export function decodeWave(data) {
  const n = data.length >> 1, level = new Uint8Array(n), color = new Uint8Array(n);
  for (let i = 0; i < n; i++) { color[i] = data[2 * i]; level[i] = data[2 * i + 1]; }
  return { level, color };
}

export function encodeWave(level, color) {
  const data = Buffer.alloc(level.length * 2);
  for (let i = 0; i < level.length; i++) { data[2 * i] = color[i]; data[2 * i + 1] = level[i]; }
  return data;
}

// ---- A node on the network -----------------------------------------------------------------------------------

/** Subnet broadcast addresses of the IPv4 interfaces (`peer`: only the one on its subnet, else 255.255.255.255). */
function broadcastAddresses(peer) {
  const out = [];
  for (const list of Object.values(os.networkInterfaces())) for (const a of list ?? []) {
    if (a.family !== "IPv4" || a.internal) continue;
    const ip = a.address.split(".").map(Number), mask = a.netmask.split(".").map(Number);
    if (peer && peer.split(".").some((v, i) => (v & mask[i]) !== (ip[i] & mask[i]))) continue;
    out.push(ip.map((v, i) => (v & mask[i]) | (~mask[i] & 255)).join("."));
  }
  return peer && !out.length ? ["255.255.255.255"] : out;
}

const bind = (port, reuseAddr) => new Promise((res, rej) => {
  const s = dgram.createSocket({ type: "udp4", reuseAddr });
  s.once("error", rej);
  s.bind(port, () => { s.off("error", rej); s.setBroadcast(true); res(s); });
});

/**
 * Joins a TCNet network: listens on 60000/60001/60002 and on its own unicast port (65023..), sends an opt-in every
 * second (broadcast unless `broadcast: false`, and unicast to every known node), answers time sync requests,
 * keeps the node list. Emits "packet" (header, buffer, rinfo, node|undefined), "node" (node), "nodeGone" (node).
 * `accept(node)` limits which nodes are kept (and so who gets unicast from us).
 */
export class TcnetNode extends EventEmitter {
  constructor({ name, nodeType, options = 0, vendor, app, version = [0, 1, 0], broadcast = true, accept = () => true, log = () => {} }) {
    super();
    this.me = { nodeId: 1 + Math.floor(Math.random() * 0xfffe), name, nodeType, options, vendor, app, version, major: 3, minor: 5, seq: 0 };
    this.broadcast = broadcast; this.accept = accept; this.log = log;
    this.nodes = new Map(); // "address:nodeId" -> node
    this.sockets = [];
    this.started = Date.now();
  }

  async start() {
    for (const p of [PORT.BROADCAST, PORT.TIME, PORT.DATA]) this.sockets.push(await bind(p, true));
    for (let p = PORT.UNICAST_FIRST; p <= PORT.UNICAST_LAST && !this.uni; p++) {
      try { this.uni = await bind(p, false); this.listenerPort = p; } catch { /* taken: next */ }
    }
    if (!this.uni) throw new Error("no free TCNet unicast port (65023..65535)");
    // Waveforms arrive as a burst of up to ~5 kB packets; the default buffer drops part of it.
    try { this.uni.setRecvBufferSize(4 << 20); } catch { /* keep the default */ }
    this.sockets.push(this.uni);
    for (const s of this.sockets) s.on("message", (b, r) => this.#onMessage(b, r));
    this.timer = setInterval(() => this.#announce(), 1000);
    this.#announce();
  }

  key(address, nodeId) { return `${address}:${nodeId}`; }

  #announce() {
    const now = Date.now();
    for (const [k, n] of this.nodes) if (now - n.seen > 5000) { this.nodes.delete(k); this.emit("nodeGone", n); }
    const b = optIn(this.me, { nodeCount: this.nodes.size, listenerPort: this.listenerPort, uptime: Math.floor((now - this.started) / 1000) });
    if (this.broadcast) for (const a of broadcastAddresses()) this.out.send(b, PORT.BROADCAST, a);
    for (const n of this.nodes.values()) this.send(n, b);
  }

  #onMessage(b, r) {
    const h = parseHeader(b);
    if (!h || (h.nodeId === this.me.nodeId && h.name === this.me.name)) return; // not TCNet, or our own broadcast
    const k = this.key(r.address, h.nodeId);
    let node = this.nodes.get(k);
    if (h.type === MSG.OPT_IN) {
      const o = parseOptIn(b);
      if (!o) return;
      const fresh = { address: r.address, nodeId: h.nodeId, name: h.name, nodeType: h.nodeType, options: h.options,
        major: h.major, minor: h.minor, ...o, seen: Date.now() };
      if (!this.accept(fresh)) return;
      const isNew = !node;
      node = Object.assign(node ?? {}, fresh);
      this.nodes.set(k, node);
      if (isNew) this.emit("node", node);
    } else if (h.type === MSG.OPT_OUT) {
      if (node) { this.nodes.delete(k); this.emit("nodeGone", node); }
      return;
    } else if (h.type === MSG.TIME_SYNC) {
      const t = parseTimeSync(b);
      // Step 0 asks us for our timer; answer to the port it names.
      if (t?.step === 0) this.out.send(timeSync(this.me, { step: 1, listenerPort: this.listenerPort, remoteTimestamp: h.timestamp }), t.listenerPort, r.address);
    }
    if (node) node.seen = Date.now();
    this.emit("packet", h, b, r, node);
  }

  /** Everything goes out from the first broadcast port: PRO DJ LINK Bridge is reported to ignore other source ports. */
  get out() { return this.sockets[0]; }
  send(node, b) { this.out.send(b, node.listenerPort, node.address); }
  /** A request both ways: broadcast to 60000 (the Bridge) and unicast (the spec). A second answer does no harm. */
  ask(node, dataType, layer) {
    const b = request(this.me, dataType, layer);
    this.out.send(b, PORT.BROADCAST, broadcastAddresses(node.address)[0]);
    this.send(node, b);
  }

  /**
   * Ask `node` for data and wait for it. Resolves { data: Buffer, packets } for split data (beat grid, waveforms,
   * joined in packet order), { packet } for single packets, { error: code } on an error notification, or null on
   * timeout.
   */
  fetch(node, dataType, layer, { timeout = 3000 } = {}) {
    return new Promise(resolve => {
      const parts = new Map();
      let total = 0, size = 0;
      const done = v => { clearTimeout(t); this.off("packet", on); resolve(v); };
      const on = (h, b, r) => {
        if (r.address !== node.address || h.nodeId !== node.nodeId) return;
        if (h.type === MSG.ERROR) {
          const e = parseError(b);
          if (e && e.dataType === dataType && (e.layer === layer || e.layer === 0) && e.code !== CODE.OK) done({ error: e.code });
          return;
        }
        if (h.type !== MSG.DATA || b[24] !== dataType || b[25] !== layer) return;
        if (!MULTI.has(dataType)) return done({ packet: b });
        const c = parseChunk(b);
        if (!c) return;
        size = c.size; total = Math.max(1, c.total);
        parts.set(c.packetNo, c.payload);
        if (parts.size >= total) done(join());
      };
      const join = () => {
        const data = Buffer.concat([...parts].sort((a, b) => a[0] - b[0]).map(p => p[1]));
        return { data: size && size <= data.length ? data.subarray(0, size) : data, packets: parts.size, total };
      };
      const t = setTimeout(() => done(parts.size ? { ...join(), partial: true } : null), timeout);
      this.on("packet", on);
      this.ask(node, dataType, layer);
    });
  }

  close() {
    clearInterval(this.timer);
    try {
      const b = optOut(this.me, { nodeCount: this.nodes.size, listenerPort: this.listenerPort });
      if (this.broadcast) for (const a of broadcastAddresses()) this.out.send(b, PORT.BROADCAST, a);
      for (const n of this.nodes.values()) this.send(n, b);
    } catch { /* closing anyway */ }
    setTimeout(() => { for (const s of this.sockets) try { s.close(); } catch { /* already closed */ } }, 100);
  }
}
