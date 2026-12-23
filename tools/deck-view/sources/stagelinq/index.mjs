// Deck source adapter for Denon Engine OS players over StageLinQ.
// Deck state from StateMap, playhead from BeatInfo, track analysis from the library on the player's card
// (FileTransfer: m.db, overview files). Read-only towards the device.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DeckSource } from "../source.mjs";
import { Session, discover } from "./protocol.mjs";
import { EngineLibrary, decodeOverview, decodeBeatData } from "./engine.mjs";

const DECK_KEYS = ["PlayState", "Track/SongLoaded", "Track/SongName", "Track/ArtistName", "Track/TrackUri",
  "Track/TrackLength", "Track/SampleRate", "CurrentBPM"];
const sleep = ms => new Promise(r => setTimeout(r, ms));

export class StageLinqSource extends DeckSource {
  constructor({ cacheDir = path.join(os.tmpdir(), "deck-view"), log = () => {} } = {}) {
    super();
    this.cacheDir = cacheDir; this.log = log;
    this.stopped = false; this.session = null;
    this.values = {};          // StateMap path -> value
    this.decks = new Map();    // deck -> last emitted DeckState (JSON)
    this.deckCount = 2;
    this.library = null; this.libraryAt = 0; this.libraryFile = null; this.source = null;
    this.tracks = new Map();   // key -> Promise<TrackInfo|null>
    this.unanalysed = new Set(); // keys found without overview or grid
  }

  async start() {
    while (!this.stopped) {
      try {
        this.emit("status", { connected: false, message: "looking for a StageLinQ device…" });
        const dev = await discover({ timeout: 15000 });
        const s = new Session(dev, { log: this.log });
        this.session = s;
        const closed = new Promise(r => s.once("close", r));
        await s.start();
        this.emit("status", { connected: true, device: `${dev.name} (${dev.software} ${dev.version})`, message: "connected" });
        this.files = s.fileTransfer();
        this.state = s.stateMap(this.#paths(), (p, v) => this.#onValue(p, v));
        s.beatInfo(b => this.#onBeat(b));
        const why = await closed;
        this.log("session ended: " + why);
      } catch (e) {
        this.log(e.message);
        this.session?.close("error");
      }
      this.session = null; this.files = null;
      this.emit("status", { connected: false, message: "disconnected; retrying…" });
      if (!this.stopped) await sleep(3000);
    }
  }

  #paths(from = 1) {
    const out = from === 1 ? ["/Engine/DeckCount"] : [];
    for (let d = from; d <= this.deckCount; d++) for (const k of DECK_KEYS) out.push(`/Engine/Deck${d}/${k}`);
    return out;
  }

  #onValue(p, v) {
    this.values[p] = v.string ?? v.value ?? v.state;
    if (p === "/Engine/DeckCount" && v.value > this.deckCount) {
      const from = this.deckCount + 1;
      this.deckCount = v.value;
      for (const q of this.#paths(from)) this.state?.send(Buffer.concat([Buffer.from("smaa"), u32(0x7d2), utf16be(q), u32(0)]));
    }
    const m = /^\/Engine\/Deck(\d+)\//.exec(p);
    if (m) queueMicrotask(() => this.#emitDeck(+m[1]));
  }

  #deckValue(d, k) { return this.values[`/Engine/Deck${d}/${k}`]; }

  #emitDeck(d) {
    const sr = this.#deckValue(d, "Track/SampleRate") || 44100;
    const uri = this.#deckValue(d, "Track/TrackUri") || null;
    const st = {
      deck: d,
      loaded: !!this.#deckValue(d, "Track/SongLoaded"),
      playing: !!this.#deckValue(d, "PlayState"),
      trackKey: uri,
      title: this.#deckValue(d, "Track/SongName") ?? "",
      artist: this.#deckValue(d, "Track/ArtistName") ?? "",
      lengthS: (this.#deckValue(d, "Track/TrackLength") || 0) / sr,
      bpm: this.#deckValue(d, "CurrentBPM") ?? 0,
    };
    const j = JSON.stringify(st);
    if (this.decks.get(d) === j) return;
    this.decks.set(d, j);
    this.emit("deck", st);
  }

  #onBeat({ decks }) {
    const at = Date.now();
    decks.forEach((x, i) => {
      const d = i + 1, sr = this.#deckValue(d, "Track/SampleRate") || 44100;
      this.emit("position", { deck: d, seconds: x.samples / sr, bpm: x.bpm, beat: x.beat, at });
    });
  }

  /** Local copy of the library database; fetched again when a track is missing (at most every 10 s). */
  async #libraryFor(key, fresh = false) {
    if (!fresh && this.library?.find(key)) return this.library;
    // A download in progress (another deck asked a moment ago): wait for it and look again.
    if (this.libraryLoading) { await this.libraryLoading; if (!fresh && this.library?.find(key)) return this.library; }
    if (!this.files || Date.now() - this.libraryAt < 10000) return this.library;
    this.libraryAt = Date.now();
    this.libraryLoading = this.#fetchLibrary();
    try { return await this.libraryLoading; } finally { this.libraryLoading = null; }
  }

  async #fetchLibrary() {
    if (!this.source) {
      for (const s of (await this.files.sources()) ?? []) {
        if ((await this.files.list(`/${s}`))?.includes("Engine Library")) { this.source = `/${s}`; break; }
      }
      if (!this.source) { this.log("no Engine Library on the device's sources"); return null; }
    }
    const buf = await this.files.get(`${this.source}/Engine Library/Database2/m.db`);
    if (!buf) { this.log("could not download m.db"); return this.library; }
    fs.mkdirSync(this.cacheDir, { recursive: true });
    const file = path.join(this.cacheDir, `m-${Date.now()}.db`);
    fs.writeFileSync(file, buf);
    const old = [this.library, this.libraryFile];
    this.library = new EngineLibrary(file); this.libraryFile = file;
    if (old[0]) { old[0].close(); fs.rmSync(old[1], { force: true }); }
    this.log(`library ${this.library.uuid}: ${buf.length} bytes`);
    return this.library;
  }

  getTrack(key) {
    if (!key) return Promise.resolve(null);
    const hit = this.tracks.get(key);
    if (hit) return hit;
    const p = (async () => {
      // Tracks seen before without analysis: look in a fresh copy (the player may have analysed them since).
      const lib = await this.#libraryFor(key, this.unanalysed.has(key));
      const row = lib?.find(key);
      if (!row) return null;
      const ov = await this.files?.get(lib.overviewPath(this.source, row.id));
      const grid = decodeBeatData(row.beatData);
      return {
        key, title: row.title ?? "", artist: row.artist ?? "", lengthS: Number(row.length) || 0, bpm: row.bpmAnalyzed ?? 0,
        overview: ov?.length ? (({ bands, points, samplesPerPoint, values }) =>
          ({ bands, points, secondsPerPoint: samplesPerPoint / (grid?.sampleRate || 44100), values }))(decodeOverview(ov)) : null,
        grid: grid ? { markers: grid.markers.map(m => ({ seconds: m.sample / grid.sampleRate, beat: m.beat })) } : null,
      };
    })();
    this.tracks.set(key, p);
    // A miss or a track without analysis is not kept for long: the player may add or analyse it shortly.
    p.then(t => {
      const complete = t && t.overview && t.grid;
      if (complete) this.unanalysed.delete(key); else { if (t) this.unanalysed.add(key); setTimeout(() => this.tracks.delete(key), 10000); }
    }, () => this.tracks.delete(key));
    return p;
  }

  async close() {
    this.stopped = true;
    this.session?.close("stopped");
    await sleep(200);
    this.library?.close();
    if (this.libraryFile) fs.rmSync(this.libraryFile, { force: true });
  }
}

const u32 = v => { const b = Buffer.alloc(4); b.writeUInt32BE(v >>> 0); return b; };
const utf16be = s => { const b = Buffer.from(s, "utf16le").swap16(); return Buffer.concat([u32(b.length), b]); };
