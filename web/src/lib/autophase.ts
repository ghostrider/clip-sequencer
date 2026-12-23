// Auto phases (SPEC §16): a track's sections from the DJ player's overview waveform and beat grid, for tracks the
// library has no sections for. The stem tagger's rules (stems-core `tune … detected`) on what the device sends:
// per beat the band levels of the overview (3 bands on Denon, 1 on Pioneer) instead of stem levels.
//
// 1. Per entry beat: band levels in dB; "kick" where the bass is near its usual level in full parts.
// 2. Novelty at each bar: the 4 bars before against the 4 bars after.
// 3. Cuts at bars where the novelty peaks and is clearly above average. (The tagger only cuts on 4-bar phrases;
//    with the device's coarse waveform that picked the wrong phrase phase: on Uli's 3 tagged tracks 6 of 16
//    boundaries within ±2 bars, with peaks on any bar 14 of 16. Labels: 80 % of the time the same.)
// 4. Labels: main (kick, bass and full level), break (no kick between mains), build (rising highs leading into a
//    main), intro / outro (before the first / after the last main), groove (kick, not full).

import type { LibrarySection, SectionLabel } from './types';

/** Band levels (0..1) per entry beat, from beat `first` on. */
export interface BeatLevels {
  first: number;
  levels: number[][];
}

const db = (v: number) => 20 * Math.log10(Math.max(v, 0.001));

/** Section boundaries and labels in entry beats. Empty if the track is too short to tell (under 16 bars). */
export function autoSections(input: BeatLevels): LibrarySection[] {
  const { first, levels } = input;
  const nb = levels.length;
  if (nb < 64 || !levels[0]?.length) return [];
  const B = levels[0].length;
  const bassOf = (v: number[]) => v[0];
  const loud = (v: number[]) => 10 * Math.log10(v.reduce((s, x) => s + 10 ** (x / 10), 0));
  // Per beat in dB.
  const fdb = levels.map((v) => v.map(db));
  // Kick (bass present): within 6 dB of the bass level the loudest quarter of the track has.
  const bassSorted = fdb.map(bassOf).sort((a, b) => a - b);
  const bassRef = bassSorted[Math.floor(bassSorted.length * 0.75)];
  const kick = fdb.map((v) => bassOf(v) >= bassRef - 6);
  const feat = fdb.map((v, i) => [...v, kick[i] ? 12 : 0]);
  const mean = (a: number, b: number) => {
    const m = new Array(feat[0].length).fill(0);
    for (let i = a; i < b; i++) for (let k = 0; k < m.length; k++) m[k] += feat[i][k] / (b - a);
    return m;
  };
  const dist = (x: number[], y: number[]) => Math.sqrt(x.reduce((s, v, k) => s + (v - y[k]) ** 2, 0));

  // Bars start on entry beats that are multiples of 4 (beat 0 is a downbeat); beats before the first join it.
  const off = (((-first) % 4) + 4) % 4; // index of the first downbeat
  const barStarts = [0, ...Array.from({ length: Math.ceil((nb - off) / 4) }, (_, k) => off + 4 * k).filter((i) => i > 0 && i < nb)];
  const nbars = barStarts.length;
  const w = 16;
  const bn = barStarts.map((i) => (i < w || i + w > nb ? 0 : dist(mean(i - w, i), mean(i, i + w))));
  const mu = bn.reduce((s, x) => s + x, 0) / nbars;
  const sd = Math.sqrt(bn.reduce((s, x) => s + (x - mu) ** 2, 0) / nbars);
  const cuts = [0];
  for (let b = 1; b + 2 <= nbars; b++) {
    const peak = bn[b] >= bn[b - 1] && bn[b] >= (bn[b + 1] ?? 0);
    if (peak && bn[b] >= mu + 0.5 * sd) cuts.push(b);
  }
  cuts.push(nbars);
  const beatOfBar = (b: number) => (b < nbars ? barStarts[b] : nb);
  const spans = cuts.slice(1).map((c, k) => [beatOfBar(cuts[k]), beatOfBar(c)] as const).filter(([a, b]) => b > a);

  const best = (f: (m: number[]) => number) =>
    spans.filter(([a, b]) => b - a >= 16).reduce((x, [a, b]) => Math.max(x, f(mean(a, b))), -Infinity);
  const levelsOf = (m: number[]) => m.slice(0, B);
  const refLoud = best((m) => loud(levelsOf(m)));
  const refBass = best((m) => m[0]);
  // "Top": mids and highs (all there is with one band).
  const top = (a: number, b: number) => {
    const m = mean(a, b);
    return B > 1 ? m.slice(1, B).reduce((s, x) => s + x, 0) / (B - 1) : m[0];
  };
  const secs = spans.map(([a, b]) => {
    const m = mean(a, b);
    let k = 0;
    for (let i = a; i < b; i++) if (kick[i]) k++;
    const hasKick = k * 2 >= b - a;
    const full = hasKick && loud(levelsOf(m)) >= refLoud - 3 && m[0] >= refBass - 6;
    const q = Math.max(1, Math.floor((b - a) / 4));
    const rising = top(b - q, b) - top(a, a + q) > 4;
    return { a, b, kick: hasKick, full, rising };
  });
  const firstFull = secs.findIndex((s) => s.full);
  let lastFull = -1;
  secs.forEach((s, i) => { if (s.full) lastFull = i; });
  const out: LibrarySection[] = [];
  secs.forEach((s, i) => {
    const nextFull = !!secs[i + 1]?.full;
    let label: SectionLabel;
    if (firstFull < 0) label = 'intro';
    else if (i < firstFull) label = s.rising && nextFull ? 'build' : 'intro';
    else if (i > lastFull) label = 'outro';
    else if (s.full) label = 'main';
    else if (s.rising && nextFull) label = 'build';
    else if (!s.kick) label = 'break';
    else label = 'groove';
    const start = first + s.a, end = first + s.b;
    const last = out[out.length - 1];
    if (last && last.label === label) last.end = end; // neighbours with the same label are one section
    else out.push({ start, end, label });
  });
  return out;
}

/** Band levels per entry beat from an overview (values 0..255, `bands` per point, `secondsPerPoint`).
 *  timeOf(k): track time of entry beat k; [b0, b1): the entry beats inside the track. */
export function beatLevels(
  ov: { points: number; secondsPerPoint: number; values: ArrayLike<number>; bands: unknown[] },
  timeOf: (k: number) => number, b0: number, b1: number,
): BeatLevels {
  const B = Math.min(3, ov.bands.length), levels: number[][] = [];
  for (let k = b0; k < b1; k++) {
    const t0 = timeOf(k), t1 = timeOf(k + 1);
    let i0 = Math.max(0, Math.floor(t0 / ov.secondsPerPoint)), i1 = Math.min(ov.points, Math.ceil(t1 / ov.secondsPerPoint));
    if (i1 <= i0) i1 = Math.min(ov.points, i0 + 1);
    const v = new Array(B).fill(0);
    for (let i = i0; i < i1; i++) for (let b = 0; b < B; b++) v[b] = Math.max(v[b], ov.values[i * ov.bands.length + b] / 255);
    levels.push(v);
  }
  return { first: b0, levels };
}
