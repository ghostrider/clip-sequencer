// A library entry's own waveform (`waveform.bin`, SPEC §17) for the Decks tab: decoded and turned into the
// player's waveform shape (overview of 1024 columns + a detail at 10 ms), on the deck's time axis. Used when the
// player sends no waveform of its own.

import type { Waveform } from './types';

export interface OwnWave {
  /** Seconds per frame. */
  step: number;
  /** Frames × 3 (bass, mids, highs). */
  values: Uint8Array;
  frames: number;
}

/** Parses `waveform.bin` (`SQWF`, version 1, 3 bands); null if it isn't one. */
export function decode(buf: ArrayBuffer): OwnWave | null {
  const v = new DataView(buf);
  if (buf.byteLength < 16 || String.fromCharCode(v.getUint8(0), v.getUint8(1), v.getUint8(2), v.getUint8(3)) !== 'SQWF') return null;
  if (v.getUint8(4) !== 1 || v.getUint8(5) !== 3) return null;
  const step = v.getFloat32(8, true), frames = v.getUint32(12, true);
  if (!(step > 0) || buf.byteLength < 16 + frames * 3) return null;
  return { step, frames, values: new Uint8Array(buf, 16, frames * 3) };
}

/** The waveform on the deck's time axis: deck time t shows our time t + `delta` (s). `points` columns over
 *  `lengthS`, each the maximum per band of the frames in it (1024: the overview; lengthS / step: the detail). */
export function onDeck(w: OwnWave, lengthS: number, delta: number, points: number): Waveform {
  const sp = lengthS / points, values = new Array<number>(points * 3).fill(0);
  for (let i = 0; i < points; i++) {
    const a = Math.max(0, Math.floor((i * sp + delta) / w.step));
    const e = Math.min(w.frames, Math.max(a + 1, Math.floor(((i + 1) * sp + delta) / w.step)));
    for (let f = a; f < e; f++) {
      for (let b = 0; b < 3; b++) values[i * 3 + b] = Math.max(values[i * 3 + b], w.values[f * 3 + b]);
    }
  }
  return { bands: ['low', 'mid', 'high'], points, secondsPerPoint: sp, values };
}
