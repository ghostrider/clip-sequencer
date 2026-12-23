// Engine DJ library files as found on the player's card (see docs/stagelinq-notes.md): the SQLite database m.db,
// overview waveforms OverviewData/<library uuid>/<track id>.rgb, beat grids in PerformanceData.beatData.
import zlib from "node:zlib";
import fs from "node:fs";
import { DatabaseSync } from "node:sqlite";

/** Qt qCompress: u32 BE uncompressed size, then zlib. */
const qUncompress = b => zlib.inflateSync(Buffer.from(b).subarray(4));

export class EngineLibrary {
  /** @param file path of a local copy of m.db */
  constructor(file) {
    this.db = new DatabaseSync(file, { readOnly: true });
    const info = this.db.prepare("select uuid from Information").get();
    this.uuid = info?.uuid;
    this.byUri = this.db.prepare(
      "select t.id, t.title, t.artist, t.length, t.bpmAnalyzed, p.beatData from Track t " +
      "left join PerformanceData p on p.trackId = t.id where t.uri = ?");
    this.byPath = this.db.prepare(
      "select t.id, t.title, t.artist, t.length, t.bpmAnalyzed, p.beatData from Track t " +
      "left join PerformanceData p on p.trackId = t.id where t.path like ?");
  }
  close() { this.db.close(); }

  /** Track row for a deck's track URI (streaming URI, or a file path at the end of it), or null. */
  find(uri) {
    let r = this.byUri.get(uri);
    if (!r && uri && !uri.startsWith("streaming:")) r = this.byPath.get("%" + uri.split("/").pop());
    return r ?? null;
  }

  /** Path of the overview file of a track on the source, e.g. "/NO NAME (SD)". */
  overviewPath(source, id) { return `${source}/Engine Library/Database2/OverviewData/${this.uuid}/${id}.rgb`; }
}

/** Decode an overview file: 3 bands (low, mid, high) per point, scaled to 0..1 by the largest value. */
export function decodeOverview(buf) {
  const d = qUncompress(buf);
  const n = Number(d.readBigUInt64BE(0));
  const samplesPerPoint = d.readDoubleBE(16);
  const data = d.subarray(24, 24 + n * 3), max = d.subarray(24 + n * 3, 24 + n * 3 + 3);
  // The 3 trailing bytes are not the data maxima (the data goes higher): scale by the real maximum.
  let top = 1; for (const v of data) if (v > top) top = v;
  return { bands: ["low", "mid", "high"], points: n, samplesPerPoint, values: Array.from(data, v => v / top) };
}

/** Decode PerformanceData.beatData: { sampleRate, samples, markers: [{ sample, beat }] } (the adjusted grid). */
export function decodeBeatData(blob) {
  if (!blob) return null;
  const b = qUncompress(blob);
  let o = 0;
  const sampleRate = b.readDoubleBE(o); o += 8;
  const samples = b.readDoubleBE(o); o += 8;
  o += 1; // "beat data set" flag
  const grid = () => {
    const n = Number(b.readBigUInt64BE(o)); o += 8;
    const m = [];
    for (let i = 0; i < n; i++) { m.push({ sample: b.readDoubleLE(o), beat: Number(b.readBigInt64LE(o + 8)) }); o += 24; }
    return m;
  };
  const def = grid(), adjusted = grid();
  return { sampleRate, samples, markers: adjusted.length ? adjusted : def };
}

/** Write a buffer to a new file next to `base` and return its path (old copies are removed by the caller). */
export function saveCopy(dir, name, buf) {
  fs.mkdirSync(dir, { recursive: true });
  const p = `${dir}/${name}`;
  fs.writeFileSync(p, buf);
  return p;
}
