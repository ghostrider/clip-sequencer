// Deck source adapter for TCNet: Pioneer players through PRO DJ LINK Bridge, ShowKontrol, or anything else that
// sends TCNet. Joins the network as a slave, follows the master that sends time packets, asks it for metrics,
// metadata, beat grids and waveforms. Read-only: sends only opt-in/opt-out, time sync answers and data requests.
// Layers 1..4 are decks 1..4. Protocol: ./protocol.mjs, docs/tcnet-notes.md.
import { DeckSource } from "../source.mjs";
import { TcnetNode, MSG, DATA, NODE_TYPE, OPTION, STATE, CODE, parseTime, parseMetrics, parseMetadata, parseStatus,
  bpmOf, decodeBeatGrid, decodeWave, request as requestPacket } from "./protocol.mjs";

const DECKS = 4;
const sleep = ms => new Promise(r => setTimeout(r, ms));
const CODE_TEXT = { [CODE.UNKNOWN]: "request unknown", [CODE.NOT_POSSIBLE]: "request not possible", [CODE.EMPTY]: "no data" };

export class TcnetSource extends DeckSource {
  constructor({ log = () => {} } = {}) {
    super();
    this.log = log;
    this.master = null;     // node key of the node whose time packets we follow
    this.lastTime = 0;
    this.layers = new Map(); // deck -> layer state
    this.decks = new Map();  // deck -> last emitted DeckState (JSON)
    this.tracks = new Map(); // key -> Promise<TrackInfo|null>
    this.warned = new Set();
  }

  #layer(d) {
    if (!this.layers.has(d)) this.layers.set(d, { timeMs: 0, totalMs: 0, state: 0, trackId: 0, bpm: 0, speed: 32768,
      title: "", artist: "", metaFor: null, metaAsked: 0 });
    return this.layers.get(d);
  }

  async start() {
    this.net = new TcnetNode({ name: "DECKVIEW", nodeType: NODE_TYPE.SLAVE, vendor: "clip-sequencer", app: "deck view", log: this.log });
    await this.net.start();
    this.log(`TCNet node DECKVIEW on unicast port ${this.net.listenerPort}`);
    this.emit("status", { connected: false, message: "looking for a TCNet master (PRO DJ LINK Bridge, ShowKontrol…)" });
    this.net.on("node", n => { if (this.net.key(n.address, n.nodeId) === this.master) this.#announceMaster(n); });
    this.net.on("node", n => this.log(`TCNet node: ${n.name} "${n.app}" ${n.vendor} ${n.version.join(".")} (type ${n.nodeType}, options ${n.options}) at ${n.address}:${n.listenerPort}`));
    this.net.on("nodeGone", n => this.log(`TCNet node gone: ${n.name} at ${n.address}`));
    this.net.on("packet", (h, b, r, node) => this.#onPacket(h, b, r, node));
    // Metrics (BPM, track ID) once a second per deck; the master also sends them on changes.
    this.poll = setInterval(() => this.#poll(), 1000);
    this.watch = setInterval(() => {
      if (this.master && Date.now() - this.lastTime > 3000) {
        this.master = null;
        this.emit("status", { connected: false, message: "no time packets from the TCNet master; waiting…" });
      }
    }, 1000);
  }

  #announceMaster(n) {
    if (n.options & OPTION.NEED_AUTH) this.#warn("auth", `${n.name} says it needs authentication; that part is not in the public spec, so data requests may be refused`);
    this.emit("status", { connected: true, device: `${n.app || n.name}${n.vendor ? ` (${n.vendor} ${n.version.join(".")})` : ""}`, message: "connected" });
  }

  #masterNode() { return this.master ? this.net.nodes.get(this.master) : undefined; }

  #onPacket(h, b, r, node) {
    const key = this.net.key(r.address, h.nodeId);
    if (h.type === MSG.TIME) {
      if (this.master !== key) {
        if (this.master && Date.now() - this.lastTime < 3000) return; // keep following the first master
        this.master = key;
        this.#announceMaster(node ?? { name: h.name });
      }
      this.lastTime = Date.now();
      this.#onTime(parseTime(b));
      return;
    }
    if (key !== this.master) return;
    if (h.type === MSG.STATUS) {
      const s = parseStatus(b);
      s?.layers.slice(0, DECKS).forEach((l, i) => this.#setTrackId(i + 1, l.trackId));
    } else if (h.type === MSG.DATA && b[24] === DATA.METRICS) {
      const m = parseMetrics(b);
      if (!m || m.layer < 1 || m.layer > DECKS) return;
      const L = this.#layer(m.layer);
      if (!this.warned.has("bpm") && m.bpmRaw) this.#warn("bpm", `first metrics: BPM value ${m.bpmRaw} read as ${bpmOf(m.bpmRaw)} (hundredths assumed)`);
      L.bpm = bpmOf(m.bpmRaw); L.speed = m.speed || 32768;
      this.#setTrackId(m.layer, m.trackId);
      this.#emitDeck(m.layer);
    } else if (h.type === MSG.DATA && b[24] === DATA.METADATA) {
      const m = parseMetadata(b, h);
      if (!m || m.layer < 1 || m.layer > DECKS) return;
      const L = this.#layer(m.layer);
      Object.assign(L, { title: m.title, artist: m.artist, metaFor: this.#trackKey(m.layer) });
      this.#emitDeck(m.layer);
    }
  }

  #onTime(t) {
    if (!t) return;
    const at = Date.now();
    for (let d = 1; d <= DECKS; d++) {
      const l = t.layers[d - 1], L = this.#layer(d);
      const changed = l.state !== L.state || l.totalMs !== L.totalMs;
      L.timeMs = l.timeMs; L.state = l.state;
      if (l.totalMs !== L.totalMs) { L.totalMs = l.totalMs; this.#askMeta(d); }
      if (changed) this.#emitDeck(d);
      if (this.#loaded(d)) this.emit("position", { deck: d, seconds: l.timeMs / 1000, bpm: L.bpm, at });
    }
  }

  #setTrackId(d, id) {
    const L = this.#layer(d);
    if (!id || id === L.trackId) return;
    L.trackId = id;
    this.#askMeta(d);
    this.#emitDeck(d);
  }

  #loaded(d) { const L = this.#layer(d); return L.totalMs > 0 || L.trackId > 0; }
  /** Stable key for a deck's current track: the master, the layer and the track ID (or the length while the
   *  track ID is unknown). Data is per layer in TCNet, so the key only works while the track is still loaded. */
  #trackKey(d) {
    const L = this.#layer(d);
    return this.#loaded(d) ? `tcnet:${this.master}:${d}:${L.trackId || "len" + L.totalMs}` : null;
  }

  #askMeta(d) {
    const n = this.#masterNode(), L = this.#layer(d);
    if (!n || Date.now() - L.metaAsked < 500) return;
    L.metaAsked = Date.now();
    this.net.send(n, this.#req(DATA.METADATA, d));
    this.net.send(n, this.#req(DATA.METRICS, d));
  }
  #req(type, layer) { return requestPacket(this.net.me, type, layer); }

  #poll() {
    const n = this.#masterNode();
    if (!n) return;
    for (let d = 1; d <= DECKS; d++) {
      if (!this.#loaded(d)) continue;
      this.net.send(n, this.#req(DATA.METRICS, d));
      if (this.#layer(d).metaFor !== this.#trackKey(d)) this.#askMeta(d);
    }
  }

  #emitDeck(d) {
    const L = this.#layer(d), key = this.#trackKey(d), meta = L.metaFor === key;
    const st = { deck: d, loaded: this.#loaded(d), playing: L.state === STATE.PLAYING || L.state === STATE.LOOPING,
      trackKey: key, title: meta ? L.title : "", artist: meta ? L.artist : "", lengthS: L.totalMs / 1000, bpm: L.bpm };
    const j = JSON.stringify(st);
    if (this.decks.get(d) === j) return;
    this.decks.set(d, j);
    this.emit("deck", st);
  }

  #warn(id, msg) { if (!this.warned.has(id)) { this.warned.add(id); this.log("TCNet: " + msg); } }

  getTrack(key) {
    if (!key) return Promise.resolve(null);
    const hit = this.tracks.get(key);
    if (hit) return hit;
    const p = this.#loadTrack(key);
    this.tracks.set(key, p);
    p.then(t => { if (!(t && t.overview && t.grid)) setTimeout(() => this.tracks.delete(key), 10000); }, () => this.tracks.delete(key));
    return p;
  }

  async #loadTrack(key) {
    const d = +key.split(":").at(-2), n = this.#masterNode();
    if (!n || this.#trackKey(d) !== key) return null;
    const L = this.#layer(d), lengthS = L.totalMs / 1000;
    // One after the other (not all at once: fewer packets in flight), each tried up to three times. Incomplete
    // data is not used: a waveform with packets missing would be stretched over the whole track.
    const got = [];
    for (const type of [DATA.BEAT_GRID, DATA.SMALL_WAVE, DATA.BIG_WAVE]) {
      let data = null;
      for (let attempt = 1; attempt <= 3 && !data && this.#trackKey(d) === key; attempt++) {
        const r = await this.net.fetch(n, type, d, { timeout: 4000 });
        if (!r) this.#warn(`none${type}`, `no answer to data request ${type} (layer ${d})`);
        else if (r.error) { this.#warn(`err${type}:${r.error}`, `data request ${type} (layer ${d}): ${CODE_TEXT[r.error] ?? "code " + r.error}`); break; }
        else if (r.partial) this.log(`TCNet: data ${type} (layer ${d}) incomplete (${r.packets} of ${r.total} packets), attempt ${attempt}`);
        else data = r.data;
      }
      got.push(data);
    }
    const [grid, small, big] = got;
    if (this.#trackKey(d) !== key) return null; // another track was loaded meanwhile
    const beats = grid ? decodeBeatGrid(grid) : [];
    const markers = gridMarkers(beats);
    // Analysed tempo: average over the whole grid (grid times are whole milliseconds, single gaps are too coarse).
    const span = markers.length >= 2 ? markers.at(-1).seconds - markers[0].seconds : 0;
    const bpm = span > 0 ? 60 * (markers.at(-1).beat - markers[0].beat) / span : L.bpm * 32768 / (L.speed || 32768);
    return {
      key, title: L.metaFor === key ? L.title : "", artist: L.metaFor === key ? L.artist : "", lengthS, bpm,
      overview: small?.length && lengthS ? waveform(small, lengthS) : null,
      detail: big?.length && lengthS ? waveform(big, lengthS) : null,
      grid: markers.length >= 2 ? { markers } : null,
    };
  }

  async close() {
    clearInterval(this.poll); clearInterval(this.watch);
    this.net?.close();
    await sleep(200);
  }
}

/** Beat grid entries -> facade markers. Beats are renumbered so that downbeats fall on multiples of 4 (the page
 *  draws bar lines there). One marker per beat; tempo changes come through as they are. */
function gridMarkers(beats) {
  const sorted = beats.filter(b => b.ms > 0 || b.beat > 0).sort((a, b) => a.beat - b.beat);
  if (!sorted.length) return [];
  const down = sorted.find(b => b.downbeat) ?? sorted[0];
  return sorted.map(b => ({ seconds: b.ms / 1000, beat: b.beat - down.beat }));
}

/** Waveform data -> facade overview: one band (the bar level, scaled by the largest level) and a tint per point
 *  (the bar colour value, 0..1: drawn blue to white, the way the spec describes Pioneer's look). */
function waveform(data, lengthS) {
  const { level, color } = decodeWave(data);
  let max = 1;
  for (const v of level) if (v > max) max = v;
  return { bands: ["level"], points: level.length, secondsPerPoint: lengthS / level.length,
    values: Array.from(level, v => v / max), tint: Array.from(color, v => v / 255) };
}
