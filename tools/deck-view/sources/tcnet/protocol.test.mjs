// Packet layouts against the offsets in the TCNet Link Specification V3.5.1B (byte numbers below are the spec's).
//   node --test tools/deck-view/sources/tcnet/
import test from "node:test";
import assert from "node:assert/strict";
import * as P from "./protocol.mjs";

const me = () => ({ nodeId: 0x1234, name: "DECKVIEW", nodeType: P.NODE_TYPE.SLAVE, options: 0, vendor: "vendor", app: "app",
  version: [1, 2, 3], major: 3, minor: 5, seq: 0 });

test("management header: node ID 0, version 2-3, TCN 4, type 7, name 8, seq 16, node type 17, options 18, timestamp 20", () => {
  const m = me(), b = P.request(m, P.DATA.METRICS, 1);
  assert.equal(b.readUInt16LE(0), 0x1234);
  assert.deepEqual([b[2], b[3]], [3, 5]);
  assert.equal(b.toString("latin1", 4, 7), "TCN");
  assert.equal(b[7], 20);
  assert.equal(b.toString("latin1", 8, 16), "DECKVIEW");
  assert.equal(b[16], 1);
  assert.equal(b[17], 4);
  assert.ok(b.readUInt32LE(20) <= 999999);
  assert.deepEqual(P.parseHeader(b), { nodeId: 0x1234, major: 3, minor: 5, type: 20, name: "DECKVIEW", seq: 1, nodeType: 4, options: 0, timestamp: b.readUInt32LE(20) });
  assert.equal(P.parseHeader(Buffer.from("not tcnet at all, not at all")), null);
});

test("opt-in is 68 bytes: listener port 26, uptime 28, vendor 32, app 48, version 64..66", () => {
  const b = P.optIn(me(), { nodeCount: 2, listenerPort: 65023, uptime: 43201 });
  assert.equal(b.length, 68);
  assert.equal(b[7], 2);
  assert.equal(b.readUInt16LE(24), 2);
  assert.equal(b.readUInt16LE(26), 65023);
  assert.equal(b.readUInt16LE(28), 1); // rolls over every 12 hours
  assert.equal(b.toString("latin1", 32, 38), "vendor");
  assert.equal(b.toString("latin1", 48, 51), "app");
  assert.deepEqual([b[64], b[65], b[66]], [1, 2, 3]);
});

test("request is 26 bytes: data type 24, layer 25", () => {
  const b = P.request(me(), P.DATA.BIG_WAVE, 3);
  assert.equal(b.length, 26);
  assert.deepEqual([b[24], b[25]], [32, 3]);
});

test("time packet is 162 bytes: L1 time 24, LB time 44, L1 total 56, beat markers 88, states 96, on air 154", () => {
  const layers = Array.from({ length: 8 }, (_, i) => ({ timeMs: 1000 + i, totalMs: 2000 + i, beatMarker: 1 + (i % 4), state: 3, onAir: 10 + i }));
  const b = P.timePacket(me(), layers);
  assert.equal(b.length, 162);
  assert.equal(b[7], 254);
  assert.equal(b.readUInt32LE(24), 1000);
  assert.equal(b.readUInt32LE(44), 1005); // layer B
  assert.equal(b.readUInt32LE(56), 2000);
  assert.equal(b.readUInt32LE(84), 2007); // layer C total
  assert.equal(b[88], 1);
  assert.equal(b[96], 3);
  assert.equal(b[154], 10);
  const t = P.parseTime(b);
  assert.deepEqual(t.layers[1], { timeMs: 1001, totalMs: 2001, beatMarker: 2, state: 3, onAir: 11 });
});

test("metrics: state 27, length 32, position 36, speed 40, beat number 57, BPM 112, pitch 116, track ID 118", () => {
  const b = Buffer.alloc(122);
  b.write("TCN", 4, "latin1"); b[7] = 200; b[24] = 2; b[25] = 1; b[27] = 3;
  b.writeUInt32LE(300000, 32); b.writeUInt32LE(61500, 36); b.writeUInt32LE(32768, 40);
  b.writeUInt32LE(131, 57); b.writeUInt32LE(12800, 112); b.writeUInt16LE(32768, 116); b.writeUInt32LE(77, 118);
  const m = P.parseMetrics(b);
  assert.deepEqual(m, { layer: 1, state: 3, syncMaster: 0, beatMarker: 0, lengthMs: 300000, positionMs: 61500, speed: 32768,
    beatNumber: 131, bpmRaw: 12800, pitchBend: 32768, trackId: 77 });
  assert.equal(P.bpmOf(m.bpmRaw), 128);
  assert.deepEqual(P.parseMetrics(P.metrics(me(), { layer: 1, state: 3, lengthMs: 300000, positionMs: 61500, bpm: 128, beatNumber: 131, trackId: 77 })),
    { ...m, pitchBend: 32768 });
});

test("metadata: artist 29, title 285 (UTF-16 from 3.5, UTF-8 before), key 541, track ID 543", () => {
  const b = P.metadata(me(), { layer: 2, artist: "Künstler", title: "Titel", key: 5, trackId: 9 });
  assert.equal(b.length, 548);
  assert.equal(b.toString("utf16le", 29, 29 + 16), "Künstler");
  assert.deepEqual(P.parseMetadata(b, { major: 3, minor: 5 }), { layer: 2, artist: "Künstler", title: "Titel", key: 5, trackId: 9 });
  const old = Buffer.alloc(548);
  old[25] = 1; old.write("Ärtist", 29, "utf8"); old.write("Song", 285, "utf8");
  assert.equal(P.parseMetadata(old, { major: 3, minor: 4 }).artist, "Ärtist");
  assert.equal(P.parseMetadata(old, { major: 3, minor: 4 }).title, "Song");
});

test("split data: size 26, total 30, packet number 34, payload 42; beat grid entry at beat number x 8", () => {
  const beats = Array.from({ length: 400 }, (_, i) => ({ beat: i + 1, downbeat: i % 4 === 0, ms: 250 + i * 468.75 }));
  const data = P.encodeBeatGrid(beats);
  assert.equal(data.readUInt16LE(8), 1);            // beat 1 at offset 8
  assert.equal(data[8 + 2], 20);                   // downbeat
  assert.equal(data.readUInt32LE(8 + 4), 250);
  const pk = P.chunks(me(), P.DATA.BEAT_GRID, 1, data, 2400);
  assert.equal(pk.length, 2);
  assert.equal(pk[0].length, 2442);                // max packet size in the spec
  const c = P.parseChunk(pk[1]);
  assert.deepEqual([c.dataType, c.layer, c.size, c.total, c.packetNo], [8, 1, data.length, 2, 1]);
  const back = P.decodeBeatGrid(Buffer.concat(pk.map(p => P.parseChunk(p).payload)));
  assert.equal(back.length, 400);
  assert.deepEqual(back[4], { beat: 5, downbeat: true, ms: 2125 });
});

test("waveform: pairs of level and colour; small waveform is one packet of 2400 bytes", () => {
  const level = Uint8Array.from({ length: 1200 }, (_, i) => i % 256), color = Uint8Array.from({ length: 1200 }, () => 7);
  const pk = P.chunks(me(), P.DATA.SMALL_WAVE, 1, P.encodeWave(level, color), 2400);
  assert.equal(pk.length, 1);
  assert.equal(pk[0].length, 2442);
  assert.deepEqual([pk[0][42], pk[0][43], pk[0][44]], [0, 7, 1]);
  const w = P.decodeWave(P.parseChunk(pk[0]).payload);
  assert.equal(w.level[300], 300 % 256);
  assert.equal(w.color[300], 7);
});

test("status: layer states 42, track IDs 50, names 172; error: code 26", () => {
  const layers = Array.from({ length: 8 }, (_, i) => ({ state: i, trackId: 100 + i, name: `L${i + 1}` }));
  const s = P.parseStatus(P.status(me(), { listenerPort: 65024, layers }));
  assert.equal(s.listenerPort, 65024);
  assert.deepEqual(s.layers[3], { source: 4, state: 3, trackId: 103, name: "L4" });
  const e = P.parseError(P.errorPacket(me(), { dataType: 16, layer: 2, code: 14, messageType: 20 }));
  assert.deepEqual(e, { dataType: 16, layer: 2, code: 14, messageType: 20 });
});
