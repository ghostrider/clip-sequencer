// Minimal StageLinQ client for Denon Engine OS players, as observed on a Prime GO+ (see docs/stagelinq-notes.md).
// No dependencies. Read-only towards the device: it subscribes to state, receives beat info and downloads files.
import net from "node:net";
import dgram from "node:dgram";
import os from "node:os";
import crypto from "node:crypto";
import { EventEmitter } from "node:events";

export const DISCOVERY_PORT = 51337;
const SOFTWARE = "clip-sequencer deck view";
const VERSION = "0.1.0";

const u32 = v => { const b = Buffer.alloc(4); b.writeUInt32BE(v >>> 0); return b; };
const u64 = v => { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(v)); return b; };
const u16 = v => { const b = Buffer.alloc(2); b.writeUInt16BE(v); return b; };
const sleep = ms => new Promise(r => setTimeout(r, ms));
/** String on the wire: u32 BE byte length + UTF-16BE. */
export const utf16 = s => { const b = Buffer.from(s, "utf16le").swap16(); return Buffer.concat([u32(b.length), b]); };
export function readStr(b, o) {
  const n = b.readUInt32BE(o);
  return [Buffer.from(b.subarray(o + 4, o + 4 + n)).swap16().toString("utf16le"), o + 4 + n];
}
/** The device ignores peers with random tokens; this form (like Resolume's) is accepted. */
function makeToken() { const t = Buffer.alloc(16); t[6] = 0x40; t[8] = 0x80; crypto.randomBytes(4).copy(t, 12); return t; }

/** Parse a discovery datagram, or null. */
export function parseDiscovery(m) {
  if (m.length < 20 || m.subarray(0, 4).toString("latin1") !== "airD") return null;
  try {
    let o = 20; const s = [];
    for (let i = 0; i < 4; i++) { const [x, oo] = readStr(m, o); s.push(x); o = oo; }
    return { token: m.subarray(4, 20).toString("hex"), name: s[0], action: s[1], software: s[2], version: s[3], port: m.readUInt16BE(o) };
  } catch { return null; }
}

/** Wait for a player's discovery message. `accept(peer)` picks the device (default: not an analyser, not Resolume,
 *  not ourselves). Resolves { address, port, name, software, version }. */
export function discover({ timeout = 10000, accept } = {}) {
  const ok = accept ?? (p => !["OfflineAnalyzer", "Resolume Arena", SOFTWARE].includes(p.software));
  return new Promise((res, rej) => {
    const l = dgram.createSocket({ type: "udp4", reuseAddr: true });
    const t = setTimeout(() => { l.close(); rej(new Error("no StageLinQ device found")); }, timeout);
    l.on("message", (m, r) => {
      const p = parseDiscovery(m);
      if (p && p.action === "DISCOVERER_HOWDY_" && ok(p)) { clearTimeout(t); l.close(); res({ ...p, address: r.address }); }
    });
    l.on("error", e => { clearTimeout(t); rej(e); });
    l.bind(DISCOVERY_PORT);
  });
}

/** Broadcast address of the local interface on the device's subnet. */
function broadcastFor(address) {
  const ip = s => s.split(".").reduce((a, x) => (a << 8) + +x, 0) >>> 0;
  for (const list of Object.values(os.networkInterfaces())) for (const i of list ?? []) {
    if (i.family !== "IPv4" || i.internal) continue;
    const mask = ip(i.netmask);
    if ((ip(i.address) & mask) === (ip(address) & mask)) {
      const b = (ip(i.address) | ~mask) >>> 0;
      return [b >>> 24, (b >>> 16) & 255, (b >>> 8) & 255, b & 255].join(".");
    }
  }
  return "255.255.255.255";
}

/** One message per write, Nagle off: the device reads only the first message of a TCP packet. */
async function writeEach(sock, msgs) { for (const m of msgs) { sock.write(m); await sleep(30); } }

/** A session with one device: announce, directory handshake, service connections. Emits "close". */
export class Session extends EventEmitter {
  constructor(device, { log = () => {} } = {}) {
    super();
    this.device = device; this.log = log; this.token = makeToken(); this.closed = false;
    this.sockets = []; this.ownServices = {}; this.services = {};
  }

  async start() {
    // Idle listeners announced as our own services (the device opens them; nothing is sent there).
    for (const n of ["StateMap", "FileTransfer", "BeatInfo", "TimeSynchronization"]) {
      this.ownServices[n] = await this.#listen(s => s.on("error", () => {}));
    }
    // Our directory: the device connects and asks for our services.
    const dirPort = await this.#listen(s => this.#directory(s, false));
    // Announce on the device's subnet once a second.
    const mk = a => Buffer.concat([Buffer.from("airD"), this.token, utf16("clip-sequencer"), utf16(a), utf16(SOFTWARE), utf16(VERSION), u16(dirPort)]);
    this.udp = dgram.createSocket("udp4");
    const bcast = broadcastFor(this.device.address);
    await new Promise(r => this.udp.bind(() => { this.udp.setBroadcast(true); r(); }));
    this.howdy = setInterval(() => this.udp.send(mk("DISCOVERER_HOWDY_"), DISCOVERY_PORT, bcast), 1000);
    this.udp.send(mk("DISCOVERER_HOWDY_"), DISCOVERY_PORT, bcast);
    this.exitMsg = mk("DISCOVERER_EXIT_"); this.bcast = bcast;
    await sleep(1200);
    // Directory handshake with the device.
    const c = net.connect(this.device.port, this.device.address);
    c.setNoDelay(true);
    this.sockets.push(c);
    await new Promise((res, rej) => {
      const t = setTimeout(() => rej(new Error("the device did not list its services")), 10000);
      this.#directory(c, true, () => { clearTimeout(t); res(); });
      c.on("error", e => { clearTimeout(t); rej(e); });
    });
    this.log(`connected to ${this.device.name} (${this.device.software} ${this.device.version}), services: ${Object.keys(this.services).join(", ")}`);
  }

  #listen(onConn) {
    return new Promise(r => {
      const s = net.createServer(c => { this.sockets.push(c); onConn(c); });
      s.listen(0, () => r(s.address().port));
      this.sockets.push(s);
    });
  }

  /** Directory protocol on a socket; `ours` = the connection we opened to the device. */
  #directory(s, ours, onServices) {
    let buf = Buffer.alloc(0), answered = false, done = false, lastEcho = 0;
    const ann = (name, port) => Buffer.concat([u32(0), this.token, utf16(name), u16(port)]);
    s.setNoDelay(true);
    s.on("error", () => {});
    if (ours) s.on("close", () => this.close("directory closed"));
    s.on("data", d => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4) {
        const id = buf.readUInt32BE(0);
        if (id === 2) { // services request: answer with ours (and ask back on our own connection)
          if (buf.length < 20) return;
          const their = Buffer.from(buf.subarray(4, 20)); buf = buf.subarray(20);
          if (answered) continue;
          answered = true;
          const msgs = Object.entries(this.ownServices).map(([n, p]) => ann(n, p));
          msgs.push(ann("DirectoryService", s.localPort));
          if (ours) msgs.push(Buffer.concat([u32(2), this.token]));
          else msgs.push(Buffer.concat([u32(1), this.token, their, u64(process.hrtime.bigint())]));
          writeEach(s, msgs);
        } else if (id === 1) { // timestamp: echo it
          if (buf.length < 44) return;
          const their = Buffer.from(buf.subarray(4, 20)), ts = buf.readBigUInt64BE(36); buf = buf.subarray(44);
          // The device sends one every 5 s. Answer at most once a second: an echo for every message can turn into
          // an endless ping-pong with the device that keeps this process at 100 % CPU.
          const now = Date.now();
          if (ours && now - lastEcho >= 1000) { lastEcho = now; s.write(Buffer.concat([u32(1), this.token, their, u64(ts)])); }
        } else if (id === 0) { // service announcement
          if (buf.length < 24) return;
          const n = buf.readUInt32BE(20); if (buf.length < 26 + n) return;
          const [name, o] = readStr(buf, 20); const port = buf.readUInt16BE(o); buf = buf.subarray(o + 2);
          if (ours) {
            this.services[name] = port;
            if (!done && this.services.StateMap && this.services.BeatInfo && this.services.FileTransfer) {
              done = true; setTimeout(onServices, 200);
            }
          }
        } else { buf = Buffer.alloc(0); }
      }
    });
  }

  /** Open a service connection: intro message, then u32-length-framed messages to onMsg. */
  openService(name, onMsg) {
    const port = this.services[name];
    if (!port) throw new Error("device has no " + name);
    const c = net.connect(port, this.device.address, () => c.write(Buffer.concat([u32(0), this.token, utf16(name), u16(0)])));
    c.setNoDelay(true);
    this.sockets.push(c);
    let buf = Buffer.alloc(0);
    c.on("data", d => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4) {
        const n = buf.readUInt32BE(0); if (buf.length < 4 + n) return;
        const m = buf.subarray(4, 4 + n); buf = buf.subarray(4 + n);
        try { onMsg(m); } catch (e) { this.log(name + ": " + e.message); }
      }
    });
    c.on("error", () => {});
    c.on("close", () => this.close(name + " closed"));
    c.send = body => c.write(Buffer.concat([u32(body.length), body]));
    return c;
  }

  /** StateMap: subscribe to paths; onValue(path, value) with the parsed JSON. */
  stateMap(paths, onValue) {
    const c = this.openService("StateMap", m => {
      if (m.subarray(0, 4).toString("latin1") !== "smaa" || m.readUInt32BE(4) !== 0) return;
      const [p, o] = readStr(m, 8); const [v] = readStr(m, o);
      onValue(p, JSON.parse(v));
    });
    c.once("connect", async () => { await sleep(300); for (const p of paths) c.send(Buffer.concat([Buffer.from("smaa"), u32(0x7d2), utf16(p), u32(0)])); });
    return c;
  }

  /** BeatInfo: about 30 messages a second; onBeat({ clock, decks: [{ beat, totalBeats, bpm, samples }] }). */
  beatInfo(onBeat) {
    const c = this.openService("BeatInfo", m => {
      if (m.readUInt32BE(0) !== 2) return;
      const clock = m.readBigUInt64BE(4), n = m.readUInt32BE(12), decks = [];
      for (let i = 0; i < n; i++) {
        const o = 16 + i * 24;
        decks.push({ beat: m.readDoubleBE(o), totalBeats: m.readDoubleBE(o + 8), bpm: m.readDoubleBE(o + 16),
                     samples: m.readDoubleBE(16 + n * 24 + i * 8) });
      }
      onBeat({ clock, decks });
    });
    c.once("connect", async () => { await sleep(300); c.send(Buffer.alloc(4)); });
    return c;
  }

  /** FileTransfer: returns { sources(), list(path), get(path) }, one request at a time.
   *  Each request has its own number (the device answers under it) and is closed with 0x7d3, like Resolume does;
   *  without that the device does not serve the same file twice. */
  fileTransfer() {
    let waiter = null, queue = Promise.resolve(), nextReq = 0x100, req = 0;
    const c = this.openService("FileTransfer", m => { if (waiter) waiter(m); });
    const fltx = (...p) => Buffer.concat([Buffer.from("fltx"), u32(req), ...p]);
    const finish = () => c.send(fltx(u32(0x7d3)));
    const ready = new Promise(r => c.once("connect", () => setTimeout(r, 300)));
    /** Send, then collect messages until `take(m)` returns a result (not undefined). */
    const ask = (make, take, timeout = 5000, keep = false) => (queue = queue.then(async () => {
      await ready;
      req = nextReq++;
      const msg = make();
      return new Promise(res => {
        const t = setTimeout(() => { waiter = null; if (!keep) finish(); res(null); }, timeout);
        waiter = m => { if (m.subarray(0, 4).toString("latin1") !== "fltx" || m.readUInt32BE(4) !== req) return;
          const r = take(m, m.readUInt32BE(8));
          if (r !== undefined) { clearTimeout(t); waiter = null; if (!keep) finish(); res(r); } };
        c.send(msg);
      });
    }));
    const names = m => { const n = m.readUInt32BE(12); let o = 16; const out = [];
      for (let i = 0; i < n; i++) { const [x, oo] = readStr(m, o); out.push(x); o = oo; } return out; };
    const CHUNK = 65536;
    return {
      sources: () => ask(() => fltx(u32(0x7d2), u32(0)), (m, id) => id === 3 ? names(m) : undefined),
      // Note: folders and files come in two separate answers; this returns the first (folders, if any).
      list: path => ask(() => fltx(u32(0x7d2), utf16(path), u32(0)), (m, id) => id === 3 ? names(m) : undefined),
      get: async path => {
        let tx = 0, size = 0, data = null, got = 0;
        // One request: transfer id, then the chunks under the same request number, then close it.
        const ok = await ask(() => fltx(u32(0x7d4), utf16(path), u32(0)), (m, id) => {
          if (id === 4) {
            size = Number(m.readBigUInt64BE(12)); tx = m.readUInt32BE(20);
            if (size === 0) return true;
            data = Buffer.alloc(size);
            c.send(fltx(u32(0x7d5), u32(0), u32(tx), u64(0), u64(Math.ceil(size / CHUNK) - 1)));
            return undefined;
          }
          if (id !== 5 || !data) return undefined;
          const off = Number(m.readBigUInt64BE(12)), len = m.readUInt32BE(20);
          m.copy(data, off, 24, 24 + len); got += len;
          return got >= size ? true : undefined;
        }, 30000);
        return ok ? (data ?? Buffer.alloc(0)) : null;
      },
    };
  }

  /** Say goodbye on the network and close everything. */
  close(why = "closed") {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.howdy);
    const done = () => { for (const s of this.sockets) { try { s.destroy ? s.destroy() : s.close(); } catch {} } try { this.udp?.close(); } catch {} };
    if (this.udp && this.exitMsg) this.udp.send(this.exitMsg, DISCOVERY_PORT, this.bcast, done); else done();
    this.emit("close", why);
  }
}
