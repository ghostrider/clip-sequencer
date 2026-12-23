// The deck source facade: what the deck view needs from any DJ system, in neutral terms (seconds, beats, 0..1).
// Adapters live next to this file: `stagelinq/` (Denon Engine OS), `tcnet/` (Pioneer via PRO DJ LINK Bridge, ShowKontrol). The server and
// the page only use what is defined here.
import { EventEmitter } from "node:events";

/**
 * @typedef {object} DeckState  What is on a deck (sent when it changes).
 * @property {number} deck            1-based
 * @property {boolean} loaded
 * @property {boolean} playing
 * @property {string|null} trackKey   adapter-specific stable key for getTrack() (StageLinQ: the track URI; TCNet: master, layer, track ID)
 * @property {string} title
 * @property {string} artist
 * @property {number} lengthS         track length in seconds (0 if unknown)
 * @property {number} bpm             current tempo on the deck (with pitch)
 *
 * @typedef {object} DeckPosition  Where the playhead is (sent often, ~10–30 times a second).
 * @property {number} deck
 * @property {number} seconds         position in the track, in track time (not affected by pitch)
 * @property {number} bpm             current tempo on the deck
 * @property {number} [beat]          the device's own beat counter, if it has one
 * @property {number} at              Date.now() when the adapter received it
 *
 * @typedef {object} TrackInfo  Analysis of a track, as far as the device offers it.
 * @property {string} key
 * @property {string} title
 * @property {string} artist
 * @property {number} lengthS
 * @property {number} bpm             analysed tempo (without pitch)
 * @property {{ bands: string[], points: number, secondsPerPoint: number, values: number[], tint?: number[] } | null} overview
 *           whole-track waveform: `points` columns, `bands.length` values per column, 0..1, interleaved. Optional
 *           `tint` (one 0..1 value per column, single-band waveforms): drawn from blue (0) to white (1).
 * @property {object | null} [detail]  optional finer waveform of the whole track, same shape; the zoom view uses
 *           it instead of the overview when present
 * @property {{ markers: { seconds: number, beat: number }[] } | null} grid
 *           beat grid as markers; constant tempo between neighbours; beat numbers as the device counts them
 *           (multiples of 4 are taken as downbeats)
 */

/**
 * Base class for adapters. Emits:
 * - "status" ({ connected: boolean, device?: string, message: string })
 * - "deck"   (DeckState)
 * - "position" (DeckPosition)
 */
export class DeckSource extends EventEmitter {
  /** Start; keep reconnecting until close(). */
  async start() { throw new Error("not implemented"); }
  /** Analysis of a track by its key, or null if the device has none. May take a while (downloads). */
  async getTrack(_key) { throw new Error("not implemented"); }
  /** Stop and leave the network politely. */
  async close() {}
}

/** Adapters by name, loaded on demand. */
export const SOURCES = {
  stagelinq: () => import("./stagelinq/index.mjs").then(m => m.StageLinqSource),
  tcnet: () => import("./tcnet/index.mjs").then(m => m.TcnetSource),
};
