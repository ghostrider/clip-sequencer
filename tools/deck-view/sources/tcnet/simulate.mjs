// TCNet test sender: plays the master (like PRO DJ LINK Bridge) for the TCNet adapter, without Pioneer hardware.
//
//   node tools/deck-view/sources/tcnet/simulate.mjs [--decks 2..4]           synthetic decks (default 2)
//   … --mix                                                                  on air of playing decks fades
//                                                                            up and down (on-air test)
//   node tools/deck-view/sources/tcnet/simulate.mjs --from http://127.0.0.1:8097   mirror a running deck view
//                                                                            (e.g. the GO+ over StageLinQ)
//   then: node tools/deck-view/serve.mjs --source tcnet --port 8098
//
// Sends only by unicast, and only to nodes named DECKVIEW (this deck view) or SEQDECKS (the clip sequencer), so nothing simulated reaches other TCNet
// receivers on the network (Resolume, lighting desks). It doesn't broadcast its opt-in either: it finds the
// adapter by the adapter's broadcast and answers it directly.
//
// This tests the adapter against this sender, both written from the same reading of the spec; it is no proof
// against a real Bridge (docs/tcnet-notes.md).
import { TcnetNode, MSG, DATA, NODE_TYPE, STATE, CODE, LAYERS, timePacket, status, metrics, metadata,
  chunks, encodeBeatGrid, encodeWave, errorPacket } from "./protocol.mjs";

const arg = name => { const i = process.argv.indexOf("--" + name); return i > 0 ? process.argv[i + 1] : undefined; };
const from = arg("from");
const mixing = process.argv.includes("--mix");
/** On-air value of a deck: 255 while playing; with --mix it fades (decks out of phase, each silent for a while). */
const onAirOf = (d, i) => !d.playing ? 0 : !mixing ? 255
  : Math.round(255 * Math.min(1, Math.max(0, 0.5 + 0.8 * Math.sin(now() / 3 + i * 2))));
const log = m => console.log(new Date().toLocaleTimeString(), m);

// ---- Deck model: per deck { title, artist, trackId, lengthS, bpm, playing, pos, at, track: { beats, small, big } } ----
const decks = new Map();
const now = () => performance.now() / 1000;
const posOf = d => Math.min(d.lengthS, d.pos + (d.playing ? now() - d.at : 0));

function synthetic(n, title, bpm, lengthS, playing, pos) {
  const first = 0.25, spb = 60 / bpm, beats = [];
  for (let k = 0; first + k * spb < lengthS; k++) beats.push({ beat: k + 1, downbeat: k % 4 === 0, ms: (first + k * spb) * 1000 });
  // 32-bar sections, every fourth one a break (low level, lighter colour).
  const isBreak = t => Math.floor((t - first) / spb / 128) % 4 === 3;
  const wave = (points, perPoint) => {
    const level = new Uint8Array(points), color = new Uint8Array(points);
    for (let i = 0; i < points; i++) {
      const t = (i + 0.5) * perPoint, ph = (((t - first) / spb) % 1 + 1) % 1, br = isBreak(t);
      level[i] = br ? 50 + 20 * Math.sin(t * 3) : perPoint < 0.1 ? 90 + 160 * Math.exp(-ph * 6) : 210;
      color[i] = br ? 200 : perPoint < 0.1 ? 60 + 120 * ph : 70;
    }
    return { level, color };
  };
  decks.set(n, { title, artist: "TCNet simulator", trackId: 1000 + n, lengthS, bpm, playing, pos, at: now(),
    track: { beats, small: wave(1200, lengthS / 1200), big: wave(Math.round(lengthS * 150), 1 / 150) } });
}

/** Mirror a running deck view: deck states and positions from /events, waveforms and grids from /api/track. */
async function mirror(base) {
  const res = await fetch(base + "/events");
  const reader = res.body.getReader(), dec = new TextDecoder();
  let buf = "";
  log(`mirroring ${base}`);
  for (;;) {
    const { value, done } = await reader.read();
    if (done) throw new Error("deck view closed the event stream");
    buf += dec.decode(value, { stream: true });
    let i;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      const msg = buf.slice(0, i); buf = buf.slice(i + 2);
      const type = /^event: (.*)$/m.exec(msg)?.[1], data = /^data: (.*)$/m.exec(msg)?.[1];
      if (!type || !data) continue;
      const v = JSON.parse(data);
      if (type === "deck") onDeck(base, v);
      if (type === "positions") for (const p of v) { const d = decks.get(p.deck); if (d) { d.pos = p.seconds; d.at = now(); if (p.bpm) d.bpm = p.bpm; } }
    }
  }
}

let nextId = 1;
const ids = new Map();
function onDeck(base, s) {
  if (s.deck > 4) return;
  if (!s.loaded) { decks.delete(s.deck); return; }
  const d = decks.get(s.deck) ?? { pos: 0, at: now() };
  const changed = d.key !== s.trackKey;
  Object.assign(d, { key: s.trackKey, title: s.title, artist: s.artist, lengthS: s.lengthS, bpm: s.bpm, playing: s.playing });
  if (!ids.has(s.trackKey)) ids.set(s.trackKey, nextId++);
  d.trackId = ids.get(s.trackKey);
  decks.set(s.deck, d);
  if (changed) { d.track = null; loadMirrored(base, s.deck, s.trackKey); }
}

async function loadMirrored(base, n, key) {
  for (let tries = 0; tries < 20; tries++) {
    const r = await fetch(`${base}/api/track?key=${encodeURIComponent(key)}`);
    const t = r.ok ? await r.json() : null;
    const d = decks.get(n);
    if (!d || d.key !== key) return;
    if (t?.overview && t?.grid) { d.track = fromTrackInfo(t); log(`deck ${n}: ${t.title} ready (${d.track.beats.length} beats)`); return; }
    await new Promise(r => setTimeout(r, 3000));
  }
}

/** TrackInfo (three bands, markers) -> TCNet-like data: level = loudest band, colour = share of highs; one grid
 *  entry per beat; a "big" waveform at 150 points/s resampled from the overview. */
function fromTrackInfo(t) {
  const ov = t.overview, B = ov.bands.length;
  const at = (x, b) => ov.values[Math.min(ov.points - 1, Math.max(0, Math.floor(x))) * B + b] ?? 0;
  const wave = (points, perPoint) => {
    const level = new Uint8Array(points), color = new Uint8Array(points);
    for (let i = 0; i < points; i++) {
      const x = (i + 0.5) * perPoint / ov.secondsPerPoint;
      let m = 0; for (let b = 0; b < B; b++) m = Math.max(m, at(x, b));
      level[i] = Math.round(255 * m);
      color[i] = B >= 3 ? Math.round(255 * Math.min(1, at(x, 2) / (m || 1))) : 100;
    }
    return { level, color };
  };
  const m = t.grid.markers, beats = [];
  const time = k => { let i = 0; while (i < m.length - 2 && k >= m[i + 1].beat) i++; const a = m[i], b = m[i + 1]; return a.seconds + (k - a.beat) * (b.seconds - a.seconds) / (b.beat - a.beat); };
  let k = Math.ceil(m[0].beat);
  while (time(k) < 0) k++;
  for (let n = 1; time(k) < t.lengthS && n < 65000; k++, n++) beats.push({ beat: n, downbeat: ((k % 4) + 4) % 4 === 0, ms: time(k) * 1000 });
  return { beats, small: wave(1200, t.lengthS / 1200), big: wave(Math.round(t.lengthS * 150), 1 / 150) };
}

// ---- The node ---------------------------------------------------------------------------------------------------
const net = new TcnetNode({ name: "TCNSIM", nodeType: NODE_TYPE.MASTER, vendor: "clip-sequencer", app: "tcnet simulator",
  broadcast: false, accept: n => ["DECKVIEW", "SEQDECKS"].includes(n.name), log });
await net.start();
log(`TCNet simulator on unicast port ${net.listenerPort}; waiting for a deck view with --source tcnet`);
net.on("node", n => log(`deck view joined: ${n.address}:${n.listenerPort}`));
net.on("nodeGone", n => log(`deck view left: ${n.address}`));

// --bridge: like PRO DJ LINK Bridge, only take requests sent from the first broadcast port (docs/tcnet-notes.md).
const likeBridge = process.argv.includes("--bridge"), BASE = +(process.env.TCNET_PORT_BASE ?? 60000);

const layerList = () => Array.from({ length: LAYERS }, (_, i) => {
  const d = decks.get(i + 1);
  if (!d || i >= 4) return { state: STATE.IDLE };
  const p = posOf(d), spb = 60 / d.bpm;
  return { timeMs: p * 1000, totalMs: d.lengthS * 1000, state: d.playing ? STATE.PLAYING : STATE.PAUSED,
    beatMarker: (Math.floor(p / spb) % 4) + 1, onAir: onAirOf(d, i), trackId: d.trackId, name: `DECK ${i + 1}` };
});

setInterval(() => { const b = timePacket(net.me, layerList()); for (const n of net.nodes.values()) net.send(n, b); }, 20);
setInterval(() => { const b = status(net.me, { nodeCount: net.nodes.size, listenerPort: net.listenerPort, layers: layerList() }); for (const n of net.nodes.values()) net.send(n, b); }, 1000);

net.on("packet", (h, b, r, node) => {
  if (h.type !== MSG.REQUEST || !node) return;
  if (likeBridge && r.port !== BASE) return;
  const type = b[24], layer = b[25], d = decks.get(layer);
  const reply = pkts => { for (const p of [].concat(pkts)) net.send(node, p); };
  const fail = code => reply(errorPacket(net.me, { dataType: type, layer, code, messageType: MSG.REQUEST }));
  if (!d) return fail(CODE.EMPTY);
  const p = posOf(d);
  switch (type) {
    case DATA.METRICS:
      return reply(metrics(net.me, { layer, state: d.playing ? STATE.PLAYING : STATE.PAUSED, lengthMs: d.lengthS * 1000,
        positionMs: p * 1000, bpm: d.bpm, beatNumber: Math.floor(p / (60 / d.bpm)) + 1, trackId: d.trackId }));
    case DATA.METADATA:
      return reply(metadata(net.me, { layer, artist: d.artist ?? "", title: d.title ?? "", trackId: d.trackId }));
    case DATA.BEAT_GRID:
      return d.track ? reply(chunks(net.me, type, layer, encodeBeatGrid(d.track.beats), 2400)) : fail(CODE.EMPTY);
    case DATA.SMALL_WAVE:
      return d.track ? reply(chunks(net.me, type, layer, encodeWave(d.track.small.level, d.track.small.color), 2400)) : fail(CODE.EMPTY);
    case DATA.BIG_WAVE:
      return d.track ? reply(chunks(net.me, type, layer, encodeWave(d.track.big.level, d.track.big.color), 4800)) : fail(CODE.EMPTY);
    default:
      return fail(CODE.NOT_POSSIBLE);
  }
});

if (from) mirror(from).catch(e => { log(e.message); process.exit(1); });
else {
  const n = Math.min(4, Math.max(1, +(arg("decks") ?? 2)));
  const all = [["Synthetic Groove", 128, 300, true, 20], ["Synthetic Break", 140, 240, false, 61.5],
    ["Synthetic Roller", 132, 360, true, 95], ["Synthetic Outro", 124, 280, false, 200]];
  all.slice(0, n).forEach((a, i) => synthetic(i + 1, ...a));
  log(`${n} synthetic decks`);
}

const stop = () => { log("stopping"); net.close(); setTimeout(() => process.exit(0), 300); };
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
