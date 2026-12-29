// Decks tab drawing: mirrored waveforms with beat grid, playhead and 16-bar lines (zoom view and overview).
// Ported from tools/deck-view/index.html. Plain canvas code; the tab calls it once per animation frame.

import type { DeckState, LibraryMarker, LibrarySection, TrackInfo, Waveform } from './types';

/** Waveform colours. bright: red/green/blue bands; club: for a dark booth, nothing bright (dark blue instead
 *  of red, no white where bands add up). band: low, mid, high; cap: brightest channel value; tint: colour of
 *  single-band waveforms (TCNet) for a colour value 0..255. */
export interface WaveTheme {
  band: [number, number, number][];
  cap: number;
  tint: (c: number) => [number, number, number];
  beat: string;
  bar: string;
  phrase: string;
  phraseEdge: string;
  frame: string;
  play: string;
  label: string;
  /** Section colours by label (the stem tagger's in bright). */
  section: Record<string, string>;
  /** Text on a section strip. */
  sectionText: string;
}

export const WAVE_THEMES: Record<'bright' | 'club', WaveTheme> = {
  bright: {
    band: [[230, 60, 50], [80, 210, 90], [70, 140, 255]], cap: 255, tint: (c) => [c, c, 255],
    beat: 'rgba(255,255,255,.12)', bar: 'rgba(255,255,255,.35)', phrase: '#ffc83c', phraseEdge: 'rgba(0,0,0,.65)',
    frame: 'rgba(255,255,255,.5)', play: '#ffffff', label: '#8a929c',
    section: { intro: '#3f6fb5', build: '#e0a030', main: '#d83a3a', groove: '#8e5bd0', break: '#2fa58a', outro: '#50607a' },
    sectionText: '#ffffff',
  },
  club: {
    band: [[25, 45, 150], [25, 105, 90], [85, 55, 135]], cap: 115,
    tint: (c) => [Math.round(c * 0.35), Math.round(c * 0.45), 140],
    beat: 'rgba(255,255,255,.05)', bar: 'rgba(255,255,255,.14)', phrase: '#9a7320', phraseEdge: 'rgba(0,0,0,.7)',
    frame: 'rgba(255,255,255,.22)', play: '#8d969f', label: '#4b525a',
    section: { intro: '#1d3354', build: '#5e4415', main: '#5a1c1c', groove: '#3c2858', break: '#16463b', outro: '#262d39' },
    sectionText: '#9aa3ad',
  },
};
export type WaveThemeName = keyof typeof WAVE_THEMES;

/** One deck as the tab draws it (not reactive). */
export interface DeckRt {
  n: number;
  state: DeckState | null;
  /** Last playhead and when it arrived (performance.now()). */
  pos: { seconds: number; bpm: number; recv: number } | null;
  track: TrackInfo | null;
  /** Shown bands (bass, mids, highs). */
  bands: boolean[];
  /** Bar lines moved by this many beats: device beat k is bar beat k − shift. Unlinked tracks: −1..+2 (this
   *  browser); library tracks: −(the entry's beat offset), so entry beats are device beats − shift. */
  shift: number;
  /** The library entry's sections and markers (entry beats), or null. */
  annot: { sections: LibrarySection[]; markers: LibraryMarker[] } | null;
  /** Tagging this deck: a taller section strip, the selection highlighted. */
  tagging: boolean;
  sel: { kind: 'section' | 'marker'; i: number } | null;
  /** Panned: the zoom view's centre in track seconds (stays put while the playhead moves on); null = live. */
  view: number | null;
  overImg: HTMLCanvasElement | null;
  overPx: ImageData | null;
  zoomImg: ImageData | null;
}

export function newDeck(n: number): DeckRt {
  return { n, state: null, pos: null, track: null, bands: [true, true, true], shift: 0, annot: null, tagging: false, sel: null, view: null, overImg: null, overPx: null, zoomImg: null };
}

// ---- Time and beats ----

export const lengthOf = (D: DeckRt) => D.state?.lengthS || D.track?.lengthS || 0;
/** Tempo factor of the deck against the analysed grid (pitch). */
const speed = (D: DeckRt) => (D.track?.bpm && D.state?.bpm ? D.state.bpm / D.track.bpm : 1);

/** Playhead in track seconds, interpolated between position updates. */
export function position(D: DeckRt, now = performance.now()): number {
  const p = D.pos;
  if (!p) return 0;
  if (!D.state?.playing) return p.seconds;
  return p.seconds + Math.min(0.5, (now - p.recv) / 1000) * speed(D);
}

/** Takes a new playhead: steers the running estimate towards it instead of jumping (updates jitter by tens of
 *  ms); big differences (seek, scratch, stop) are taken at once. */
export function takePosition(D: DeckRt, seconds: number, bpm: number, now = performance.now()) {
  const est = D.pos ? position(D, now) : null;
  const err = est == null ? Infinity : seconds - est;
  const s = Math.abs(err) > 0.25 || !D.state?.playing ? seconds : (est as number) + err * 0.2;
  D.pos = { seconds: s, bpm, recv: now };
}

type Markers = { seconds: number; beat: number }[];
/** Grid segment for a time or a beat: markers, constant tempo between neighbours, extended at both ends. */
function seg(m: Markers, key: 'seconds' | 'beat', v: number) {
  let i = 0;
  while (i < m.length - 2 && v >= m[i + 1][key]) i++;
  return [m[i], m[i + 1] ?? { seconds: m[i].seconds + 0.5, beat: m[i].beat + 1 }] as const;
}
export function beatAt(grid: TrackInfo['grid'] | undefined, t: number): number | null {
  if (!grid?.markers?.length) return null;
  const [a, b] = seg(grid.markers, 'seconds', t);
  return a.beat + ((t - a.seconds) * (b.beat - a.beat)) / (b.seconds - a.seconds);
}
export function timeOfBeat(grid: NonNullable<TrackInfo['grid']>, k: number): number {
  const [a, b] = seg(grid.markers, 'beat', k);
  return a.seconds + ((k - a.beat) * (b.seconds - a.seconds)) / (b.beat - a.beat);
}
/** Centre of the zoom view: where the user panned to, or the playhead. */
export const centreOf = (D: DeckRt, now = performance.now()) => D.view ?? position(D, now);

/** Pans the zoom view to `t` (clamped to the track). */
export function panTo(D: DeckRt, t: number) {
  const len = lengthOf(D);
  D.view = Math.max(0, len ? Math.min(len, t) : t);
}

export const fmtTime = (t: number) =>
  `${t < 0 ? '-' : ''}${Math.floor(Math.abs(t) / 60)}:${(Math.abs(t) % 60).toFixed(1).padStart(4, '0')}`;

// ---- Drawing ----

function fit(c: HTMLCanvasElement): [CanvasRenderingContext2D, number, number] {
  const r = c.getBoundingClientRect(), d = devicePixelRatio || 1;
  const w = Math.max(1, Math.round(r.width * d)), h = Math.max(1, Math.round(r.height * d));
  if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
  const g = c.getContext('2d')!;
  g.setTransform(d, 0, 0, d, 0, 0);
  return [g, r.width, r.height];
}

/** Band values at time t (linear between points, 0..1), or null outside the track. */
function bandsAt(ov: Waveform, t: number, out: number[]): number[] | null {
  const x = t / ov.secondsPerPoint - 0.5, i = Math.floor(x), f = x - i;
  if (i < -1 || i >= ov.points) return null;
  const B = ov.bands.length;
  for (let b = 0; b < B; b++) {
    const v0 = i >= 0 ? ov.values[i * B + b] : 0, v1 = i + 1 < ov.points ? ov.values[(i + 1) * B + b] : 0;
    out[b] = (v0 + (v1 - v0) * f) / 255;
  }
  return out;
}

/** The highest band values between t0 and t1 (linear between points, 0..1), or null outside the track. A column
 *  shows the peak of all it covers: sampling one point per column would drop peaks and make them flicker. */
function bandsMax(ov: Waveform, t0: number, t1: number, out: number[], tmp: number[]): number[] | null {
  if (!bandsAt(ov, t0, out)) {
    if (!bandsAt(ov, t1, out)) return null;
  } else if (bandsAt(ov, t1, tmp)) {
    for (let b = 0; b < out.length; b++) if (tmp[b] > out[b]) out[b] = tmp[b];
  }
  const B = ov.bands.length;
  const i0 = Math.max(0, Math.ceil(t0 / ov.secondsPerPoint - 0.5)), i1 = Math.min(ov.points - 1, Math.floor(t1 / ov.secondsPerPoint - 0.5));
  for (let i = i0; i <= i1; i++) {
    for (let b = 0; b < B; b++) { const v = ov.values[i * B + b] / 255; if (v > out[b]) out[b] = v; }
  }
  return out;
}

/** Mirrored waveform as pixels: per column the band heights, colours added where bands overlap (an ImageData
 *  is far cheaper than thousands of 1-px rectangles). W, H in device pixels; tOf(x): time of device column x. */
function waveImage(D: DeckRt, slot: 'overPx' | 'zoomImg', W: number, H: number, ov: Waveform, tOf: (x: number) => number, T: WaveTheme, span: number) {
  let img = D[slot];
  if (!img || img.width !== W || img.height !== H) img = D[slot] = new ImageData(W, H);
  const px = new Uint32Array(img.data.buffer);
  px.fill(0);
  const mid = H / 2, v = [0, 0, 0], tmp = [0, 0, 0], h = [0, 0, 0], B = Math.min(3, ov.bands.length), on = D.bands;
  const rgb = T.band.map((c) => [...c]);
  for (let x = 0; x < W; x++) {
    const t = tOf(x);
    if (!(span > 0 ? bandsMax(ov, t - span / 2, t + span / 2, v, tmp) : bandsAt(ov, t, v))) continue;
    if (ov.tint) {
      const i = Math.min(ov.points - 1, Math.max(0, Math.floor(t / ov.secondsPerPoint)));
      [rgb[0][0], rgb[0][1], rgb[0][2]] = T.tint(ov.tint[i] ?? 0);
    }
    let hm = 0;
    for (let b = 0; b < B; b++) { h[b] = on[b] ? Math.max(0.5, v[b] * (mid - 2)) : -1; if (h[b] > hm) hm = h[b]; }
    if (hm < 0) continue;
    const y0 = Math.max(0, Math.floor(mid - hm)), y1 = Math.min(H - 1, Math.ceil(mid + hm));
    for (let y = y0; y <= y1; y++) {
      // How much of this pixel row each band covers (0..1): soft edges instead of steps.
      const d = Math.abs(y + 0.5 - mid);
      let r = 0, g = 0, bl = 0, a = 0;
      for (let b = 0; b < B; b++) {
        const c = Math.min(1, Math.max(0, h[b] - d + 0.5));
        if (c > 0) { r += rgb[b][0] * c; g += rgb[b][1] * c; bl += rgb[b][2] * c; if (c > a) a = c; }
      }
      if (a > 0) {
        const k = 1 / a; // colour at full strength, coverage as alpha
        px[y * W + x] = (Math.round(a * 255) << 24) | (Math.min(T.cap, Math.round(bl * k)) << 16) | (Math.min(T.cap, Math.round(g * k)) << 8) | Math.min(T.cap, Math.round(r * k));
      }
    }
  }
  return img;
}

/** Zoom view: `zoomS` seconds left and right of its centre (the playhead, or where the user panned to). */
export function drawZoom(D: DeckRt, c: HTMLCanvasElement, zoomS: number, T: WaveTheme) {
  const [g, W, H] = fit(c);
  g.clearRect(0, 0, W, H);
  if (!D.state?.loaded) return;
  const play = position(D), pos = D.view ?? play, px = W / 2, sPerPx = (2 * zoomS) / W;
  const tOf = (x: number) => pos + (x - px) * sPerPx;
  const grid = D.track?.grid, dpr = devicePixelRatio || 1;
  const zw = D.track?.detail ?? D.track?.overview;
  if (zw) {
    // Columns at fixed times (multiples of one column's span): the picture moves by whole pixels as the track plays,
    // so a column always shows the same part of the track and nothing shimmers.
    const span = sPerPx / dpr, k0 = Math.round(tOf(0) / span);
    g.putImageData(waveImage(D, 'zoomImg', c.width, c.height, zw, (x) => (k0 + x) * span, T, span), 0, 0);
  }
  if (grid?.markers?.length) {
    const b0 = Math.ceil(beatAt(grid, tOf(0))!), b1 = Math.floor(beatAt(grid, tOf(W))!);
    const phrases: [number, number][] = [];
    for (let k = b0; k <= b1 && k - b0 < 2000; k++) {
      const kb = k - D.shift; // beat number counted from the (shifted) downbeat
      const x = px + (timeOfBeat(grid, k) - pos) / sPerPx;
      const bar = ((kb % 4) + 4) % 4 === 0, phrase = ((kb % 64) + 64) % 64 === 0;
      if (phrase) { phrases.push([x, Math.floor(kb / 4) + 1]); continue; }
      g.fillStyle = bar ? T.bar : T.beat;
      g.fillRect(Math.round(x), 0, 1, H);
      if (bar && zoomS < 30) { g.fillStyle = T.label; g.font = '10px system-ui'; g.fillText(String(Math.floor(kb / 4) + 1), x + 3, 11); }
    }
    // Every 16 bars: solid line with a dark edge (stands out on a bright waveform too), drawn over the rest.
    for (const [x, n] of phrases) {
      const xi = Math.round(x);
      g.fillStyle = T.phraseEdge; g.fillRect(xi - 2, 0, 7, H);
      g.fillStyle = T.phrase; g.fillRect(xi - 1, 0, 3, H);
      g.font = 'bold 11px system-ui'; g.fillText(String(n), xi + 5, 12);
    }
  }
  if (grid?.markers?.length && D.annot) drawAnnot(g, D, grid, (t) => px + (t - pos) / sPerPx, W, H, stripOf(D), T, true);
  // Before the start and after the end of the track.
  g.fillStyle = 'rgba(0,0,0,.45)';
  const len = lengthOf(D), xs = px - pos / sPerPx, xe = px + (len - pos) / sPerPx;
  if (xs > 0) g.fillRect(0, 0, xs, H);
  if (len && xe < W) g.fillRect(xe, 0, W - xe, H);
  const xp = px + (play - pos) / sPerPx;
  if (D.view != null) {
    // Panned: a dashed line marks the view's centre; the playhead moves on through the view.
    g.fillStyle = T.frame;
    for (let y = 0; y < H; y += 8) g.fillRect(px, y, 1, 4);
  }
  if (xp > -2 && xp < W + 2) {
    g.fillStyle = T.play;
    g.fillRect(xp - 1, 0, 2, H);
  }
}

/** Overview of the whole track: played part darker, the zoom view's window framed. */
export function drawOver(D: DeckRt, c: HTMLCanvasElement, zoomS: number, T: WaveTheme) {
  const [g, W, H] = fit(c);
  g.clearRect(0, 0, W, H);
  const len = lengthOf(D);
  if (!D.state?.loaded || !len) return;
  const ov = D.track?.overview;
  if (ov && (!D.overImg || D.overImg.width !== c.width)) {
    const o = document.createElement('canvas');
    o.width = c.width; o.height = c.height;
    const og = o.getContext('2d')!, d = devicePixelRatio || 1;
    og.putImageData(waveImage(D, 'overPx', o.width, o.height, ov, (x) => ((x + 0.5) / o.width) * len, T, len / o.width), 0, 0);
    og.setTransform(d, 0, 0, d, 0, 0);
    const grid = D.track!.grid;
    if (grid?.markers?.length) {
      for (let k = Math.ceil((beatAt(grid, 0)! - D.shift) / 64) * 64 + D.shift; timeOfBeat(grid, k) < len; k += 64) {
        const xi = Math.round((timeOfBeat(grid, k) / len) * W);
        og.fillStyle = T.phraseEdge; og.fillRect(xi - 1, 0, 4, H);
        og.fillStyle = T.phrase; og.fillRect(xi, 0, 2, H);
      }
      if (D.annot) drawAnnot(og, D, grid, (t) => (t / len) * W, W, H, 7, T, false);
    }
    D.overImg = o;
  }
  if (D.overImg) g.drawImage(D.overImg, 0, 0, W, H);
  const x = (position(D) / len) * W, xc = (centreOf(D) / len) * W;
  g.fillStyle = 'rgba(0,0,0,.5)'; g.fillRect(0, 0, x, H);
  g.fillStyle = T.play; g.fillRect(x - 1, 0, 2, H);
  g.strokeStyle = T.frame;
  g.strokeRect(xc - (zoomS / len) * W, 0.5, ((2 * zoomS) / len) * W, H - 1);
}

/** Height of the zoom view's section strip (CSS px): taller while tagging, to grab and click. */
export const stripOf = (D: DeckRt) => (D.tagging ? 22 : 14);

/** Library sections as a strip of `strip` px along the bottom (labels if `text`), markers as lines with labels.
 *  xOf: canvas x of a track time. Entry beats → device beats: + D.shift. */
function drawAnnot(g: CanvasRenderingContext2D, D: DeckRt, grid: NonNullable<TrackInfo['grid']>, xOf: (t: number) => number,
  W: number, H: number, strip: number, T: WaveTheme, text: boolean) {
  const a = D.annot!, sel = text ? D.sel : null;
  const xb = (b: number) => xOf(timeOfBeat(grid, b + D.shift));
  g.font = '10px system-ui';
  a.sections.forEach((s, i) => {
    const x0 = Math.max(0, xb(s.start)), x1 = Math.min(W, xb(s.end));
    if (x1 <= 0 || x0 >= W || x1 <= x0) return;
    g.fillStyle = T.section[s.label] ?? T.label;
    g.fillRect(x0, H - strip, x1 - x0, strip);
    g.fillStyle = 'rgba(0,0,0,.6)'; g.fillRect(Math.round(x0), H - strip, 1, strip); // boundary
    if (text && x1 - x0 > 30) {
      g.fillStyle = T.sectionText;
      const noKicks = s.kicks === false || (s.kicks == null && s.label === 'break');
      g.fillText(s.label + (noKicks && s.label !== 'break' ? ' · no kicks' : ''), x0 + 4, H - Math.max(3, (strip - 10) / 2));
    }
    if (sel?.kind === 'section' && sel.i === i) {
      g.strokeStyle = T.play; g.lineWidth = 2;
      g.strokeRect(x0 + 1, H - strip + 1, x1 - x0 - 2, strip - 2);
    }
  });
  a.markers.forEach((m, i) => {
    const x = xb(m.beat);
    if (x < -2 || x > W + 2) return;
    const on = sel?.kind === 'marker' && sel.i === i;
    g.fillStyle = m.colour;
    g.fillRect(Math.round(x) - (on ? 2 : 1), 0, on ? 4 : 2, H - strip);
    if (on) g.fillRect(Math.round(x) - 5, 0, 10, 4);
    if (text && m.label) {
      g.fillStyle = m.colour;
      g.fillText(m.label, x + 4, 24);
    }
  });
}

/** Mixed colour of some bands, as waveImage() draws it (for the legend). */
export function mix(T: WaveTheme, ...bands: number[]): string {
  const c = [0, 0, 0];
  for (const b of bands) for (let k = 0; k < 3; k++) c[k] = Math.min(T.cap, c[k] + T.band[b][k]);
  return `rgb(${c})`;
}
