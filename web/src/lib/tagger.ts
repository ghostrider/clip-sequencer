// Library tab editor (SPEC §17): the stem tagger (tools/stem-tagger) moved into the app. Waveform with the kick,
// snare and high band envelopes, the auto lanes of `detected.json` with your overrides (lanes), the structure lane,
// markers, kick patterns, playback with clicks. Plain canvas and Web Audio code; LibraryTab.svelte owns the controls.
//
// Internally everything is in seconds of the file, as in the tagger: a grid change doesn't move sections or markers.
// The entry stores sections and markers in beats of its grid (converted at load and save, `toEntry`).

import type { LibraryEntry, LibrarySection, SectionLabel } from './types';

export const TOL = 0.02; // a removal matches an auto marker within 20 ms
export const LANES = ['kick', 'snare'] as const;
export type LaneName = (typeof LANES)[number];
export const BASES: Record<LaneName, string[]> = { kick: ['reference_kicks', 'kick_gated', 'kick', 'none'], snare: ['snare', 'none'] };
export const STRUCTURE_LABELS: SectionLabel[] = ['intro', 'build', 'main', 'groove', 'break', 'outro'];
export const SECTION_COLOURS: Record<string, string> = { intro: '#3f6fb5', build: '#e0a030', main: '#d83a3a', groove: '#8e5bd0', break: '#2fa58a', outro: '#50607a' };
export const MARKER_COLOURS = ['#e0c040', '#e06060', '#50b0e0', '#70d070', '#c080e0'];
const C = { kick: '#ff8a3d', kickadd: '#ffd23d', snare: '#4fc3f7', snareadd: '#a5f3fc', brk: '#c2185b', play: '#7cfc8a', line: '#2c3036', dim: '#8a919b' };

export interface Lane { base: string; add: number[]; remove: number[]; complete: boolean }
export interface Struct { start_s: number; end_s: number; bars: number; label: SectionLabel; kicks?: boolean; kick_pattern?: string }
export interface MarkerS { t: number; label: string; colour: string }
export interface Grid { bpm: number; beat_s: number }
/** What the editor changes (seconds); saved into the entry. */
export interface Labels {
  status: 'draft' | 'done';
  grid: Grid | null;
  lanes: Record<LaneName, Lane>;
  structure: Struct[] | null;
  markers: MarkerS[];
  notes: string;
}
/** `detected.json` (version 1). */
export interface Detected {
  bpm: number;
  beat_s: number;
  structure?: Struct[];
  [lane: string]: unknown;
}
interface Env { db: Float32Array; dt: number; top: number; bottom: number }

const r4 = (t: number) => Math.round(t * 1e4) / 1e4;
const near = (list: number[], t: number, tol: number) => list.some((x) => Math.abs(x - t) <= tol);
/** A section without kicks: a break, unless you said otherwise, or any section you marked "no kicks". */
export const noKicks = (s: Struct) => (s.kicks === undefined ? s.label === 'break' : !s.kicks);
/** Entry beats from seconds as the tagger import does: half beats when within 0.01, else to 1/1000. */
function beatsOf(t: number, g: Grid): number {
  const b = ((t - g.beat_s) * g.bpm) / 60, h = Math.round(b * 2) / 2;
  return Math.abs(b - h) < 0.01 ? h : Math.round(b * 1000) / 1000;
}
const secondsOf = (b: number, g: Grid) => g.beat_s + (b * 60) / g.bpm;

function emptyLane(base: string): Lane {
  return { base, add: [], remove: [], complete: false };
}

/** The editor's view of an entry (and its detected annotation). */
export function fromEntry(e: LibraryEntry, det: Detected | null): Labels {
  const grid: Grid | null = e.grid ? { bpm: e.grid.bpm, beat_s: e.grid.beat0_s } : det ? { bpm: det.bpm, beat_s: det.beat_s } : null;
  const lanes = (e.lanes ?? {}) as Partial<Record<LaneName, Lane>>;
  return {
    status: e.status,
    grid,
    lanes: {
      kick: lanes.kick ? { ...emptyLane('none'), ...lanes.kick } : emptyLane(det ? 'reference_kicks' : 'none'),
      snare: lanes.snare ? { ...emptyLane('none'), ...lanes.snare } : emptyLane('none'),
    },
    structure: e.sections && grid
      ? e.sections.map((s) => {
        const st: Struct = { start_s: r4(secondsOf(s.start, grid)), end_s: r4(secondsOf(s.end, grid)), bars: Math.round(s.end - s.start) / 4, label: s.label };
        if (s.kicks !== undefined && s.kicks !== null) st.kicks = s.kicks;
        if (s.kick_pattern) st.kick_pattern = s.kick_pattern;
        return st;
      })
      : null,
    markers: grid ? e.markers.map((m) => ({ t: r4(secondsOf(m.beat, grid)), label: m.label, colour: m.colour })) : [],
    notes: e.notes,
  };
}

/** The entry with the editor's changes (sections and markers back in beats of the grid). */
export function toEntry(L: Labels, base: LibraryEntry): LibraryEntry {
  const { detected_sections: _, ...e } = base;
  const g = L.grid;
  return {
    ...e,
    status: L.status,
    notes: L.notes,
    grid: g ? { bpm: g.bpm, beat0_s: g.beat_s } : e.grid,
    sections: L.structure && g
      ? L.structure.map((s) => {
        const out: LibrarySection = { start: beatsOf(s.start_s, g), end: beatsOf(s.end_s, g), label: s.label };
        if (s.kicks !== undefined) out.kicks = s.kicks;
        if (s.kick_pattern) out.kick_pattern = s.kick_pattern;
        return out;
      }).filter((s) => s.end > s.start)
      : null,
    markers: g ? L.markers.map((m) => ({ beat: beatsOf(m.t, g), label: m.label, colour: m.colour })) : e.markers,
    lanes: L.lanes as unknown as Record<string, unknown>,
  };
}

/** Sample rate from the WAV header (fmt chunk), so decoding doesn't resample and times stay exact. */
function wavRate(buf: ArrayBuffer): number {
  const v = new DataView(buf);
  for (let p = 12; p + 8 <= v.byteLength;) {
    const id = String.fromCharCode(v.getUint8(p), v.getUint8(p + 1), v.getUint8(p + 2), v.getUint8(p + 3));
    const len = v.getUint32(p + 4, true);
    if (id === 'fmt ') return v.getUint32(p + 12, true);
    p += 8 + len + (len & 1);
  }
  throw new Error('not a WAV file (no fmt chunk)');
}

/** Band envelope in dB, one value per 2 ms, from an offline render through the given filters. */
async function envelope(buffer: AudioBuffer, filters: [BiquadFilterType, number][], winS: number): Promise<Env> {
  const off = new OfflineAudioContext(1, buffer.length, buffer.sampleRate);
  const s = off.createBufferSource();
  s.buffer = buffer;
  let node: AudioNode = s;
  for (const [type, hz] of filters) {
    for (let i = 0; i < 2; i++) {
      const f = off.createBiquadFilter();
      f.type = type; f.frequency.value = hz; f.Q.value = 0.707;
      node.connect(f); node = f;
    }
  }
  node.connect(off.destination);
  s.start();
  const x = (await off.startRendering()).getChannelData(0);
  // 2 ms steps; each value is the energy over the `winS` before it (long enough not to follow a bass wave).
  const hop = Math.round(buffer.sampleRate * 0.002), win = Math.round(buffer.sampleRate * winS);
  const out = new Float32Array(Math.floor(x.length / hop));
  const sq = new Float64Array(x.length + 1);
  for (let i = 0; i < x.length; i++) sq[i + 1] = sq[i] + x[i] * x[i];
  for (let i = 0; i < out.length; i++) {
    const b = (i + 1) * hop, a = Math.max(0, b - win);
    out[i] = 10 * Math.log10((sq[b] - sq[a]) / (b - a) + 1e-12);
  }
  const sorted = Float32Array.from(out).sort();
  const top = sorted[Math.floor(sorted.length * 0.98)] ?? 0;
  return { db: out, dt: 0.002, top, bottom: top - 45 };
}

// Rows of the main canvas (CSS px): waveform, kick lane, snare lane, structure lane.
export const ROWS = { wave: [0, 110], kick: [110, 245], snare: [245, 360], structure: [360, 410] } as const;
export type Row = keyof typeof ROWS;
export const MAIN_HEIGHT = 410;
const rowAt = (y: number) => (Object.keys(ROWS) as Row[]).find((k) => y >= ROWS[k][0] && y < ROWS[k][1]);

export interface TaggerHooks {
  /** Something shown in the controls changed (state, playhead, saving). */
  changed: () => void;
  /** Save the entry (debounced here). */
  save: (e: LibraryEntry) => void;
  msg: (text: string, err?: boolean) => void;
  /** Click on a section: offer label, no kicks, kick pattern, split, merge (k: index, t: seconds, at: client point). */
  sectionMenu: (k: number, t: number, at: { x: number; y: number }) => void;
  /** Click on a marker. */
  markerMenu: (i: number, at: { x: number; y: number }) => void;
}

/** One loaded track in the editor. */
export class Tagger {
  entry: LibraryEntry;
  detected: Detected | null;
  L: Labels;
  buffer: AudioBuffer;
  mono: Float32Array;
  sr: number;
  env: { kick: Env; snare: Env; high: Env };
  private peaks: Float32Array;
  undoStack: string[] = [];
  redoStack: string[] = [];
  view = { start: 0, dur: 8 };
  // Settings from the controls.
  snap: 'onset' | 'grid' | 'off' = 'onset';
  clickKick = true;
  clickSnare = false;
  volume = 0.6;
  compare = 'kick_gated';
  pendingBreak: number | null = null;
  dirty = false;
  private ctx: AudioContext;
  private gain: GainNode;
  private src: AudioBufferSourceNode | null = null;
  playing = false;
  private playT0 = 0;
  private playOff = 0;
  pos = 0;
  private saveTimer: ReturnType<typeof setTimeout> | null = null;
  private clickTimer: ReturnType<typeof setInterval> | null = null;
  private scheduledTo = 0;
  private voices: OscillatorNode[] = [];
  private raf = 0;
  main: HTMLCanvasElement | null = null;
  over: HTMLCanvasElement | null = null;
  private drag: { row: Row | undefined; x0: number; t0: number; start0: number; moved: boolean; shift: boolean; ctrl: boolean; W: number; boundary: number; marker: number } | null = null;
  private overDrag = false;
  private disposers: (() => void)[] = [];

  private constructor(
    private hooks: TaggerHooks, entry: LibraryEntry, det: Detected | null, ctx: AudioContext, buffer: AudioBuffer,
    env: { kick: Env; snare: Env; high: Env },
  ) {
    this.entry = entry;
    this.detected = det;
    this.L = fromEntry(entry, det);
    this.ctx = ctx;
    this.gain = ctx.createGain();
    this.gain.connect(ctx.destination);
    this.buffer = buffer;
    this.sr = buffer.sampleRate;
    this.mono = new Float32Array(buffer.length);
    for (let c = 0; c < buffer.numberOfChannels; c++) {
      const d = buffer.getChannelData(c);
      for (let i = 0; i < d.length; i++) this.mono[i] += d[i] / buffer.numberOfChannels;
    }
    this.env = env;
    this.view = { start: 0, dur: Math.min(8, buffer.duration) };
    const n = 3000, per = Math.ceil(this.mono.length / n);
    this.peaks = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      let m = 0;
      for (let k = i * per, e = Math.min(this.mono.length, k + per); k < e; k++) m = Math.max(m, Math.abs(this.mono[k]));
      this.peaks[i] = m;
    }
  }

  /** Loads an entry's audio and analysis (audio from the app: `/api/library/audio`). */
  static async load(hooks: TaggerHooks, entry: LibraryEntry, det: Detected | null, audio: ArrayBuffer): Promise<Tagger> {
    const sr = wavRate(audio);
    const ctx = new AudioContext({ sampleRate: sr });
    const buffer = await ctx.decodeAudioData(audio);
    const [kick, snare, high] = await Promise.all([
      envelope(buffer, [['lowpass', 120], ['highpass', 40]], 0.010),
      envelope(buffer, [['highpass', 800], ['lowpass', 5000]], 0.005),
      envelope(buffer, [['highpass', 5000]], 0.005),
    ]);
    return new Tagger(hooks, entry, det, ctx, buffer, { kick, snare, high });
  }

  /** Attaches the canvases (pointer and wheel handling). */
  attach(main: HTMLCanvasElement, over: HTMLCanvasElement) {
    this.detach();
    this.main = main; this.over = over;
    const on = <K extends keyof WindowEventMap>(t: Window | HTMLElement, ev: K, f: (e: WindowEventMap[K]) => void, o?: AddEventListenerOptions) => {
      t.addEventListener(ev, f as EventListener, o);
      this.disposers.push(() => t.removeEventListener(ev, f as EventListener, o));
    };
    on(main, 'mousemove', (e) => this.hover(e));
    on(main, 'mousedown', (e) => this.down(e));
    on(window, 'mousemove', (e) => this.move(e));
    on(window, 'mouseup', (e) => this.up(e));
    on(main, 'wheel', (e) => this.wheel(e), { passive: false });
    on(over, 'mousedown', (e) => { this.overDrag = true; this.overSeek(e); });
    on(window, 'mousemove', (e) => this.overDrag && this.overSeek(e));
    on(window, 'mouseup', () => { this.overDrag = false; });
    on(window, 'resize', () => this.draw());
    this.draw();
  }
  detach() {
    for (const d of this.disposers) d();
    this.disposers = [];
  }
  /** Stops playback and saves pending changes; the editor is closed. */
  dispose() {
    this.stop();
    this.flush();
    this.detach();
    void this.ctx.close();
  }

  // ---- Data ----
  grid = (): Grid | null => this.L.grid;
  structure = (): Struct[] => this.L.structure ?? this.detected?.structure ?? [];
  private noKickAt = (t: number) => this.structure().some((s) => noKicks(s) && t >= s.start_s && t < s.end_s);
  /** Auto markers of a lane, each with its state: kept, removed by you, or inside a section without kicks (kick only). */
  autoMarkers(lane: LaneName): { t: number; state: 'kept' | 'removed' | 'break' }[] {
    const Ln = this.L.lanes[lane];
    const raw = Ln.base !== 'none' && this.detected ? this.detected[Ln.base] : null;
    const base = Array.isArray(raw) ? (raw as number[]) : [];
    return base.map((t) => ({
      t,
      state: near(Ln.remove, t, TOL) ? 'removed' : lane === 'kick' && this.noKickAt(t) ? 'break' : 'kept',
    }));
  }
  /** What counts as the truth for a lane: kept auto markers plus your additions. */
  effective(lane: LaneName): number[] {
    return this.autoMarkers(lane).filter((m) => m.state === 'kept').map((m) => m.t)
      .concat(this.L.lanes[lane].add).sort((a, b) => a - b);
  }
  /** Auto lanes of `detected.json` (for "from" and "compare"). */
  autoLanes(): string[] {
    return this.detected ? Object.keys(this.detected).filter((k) => Array.isArray(this.detected![k]) && k !== 'structure') : [];
  }

  change(fn: (L: Labels) => void) {
    this.undoStack.push(JSON.stringify(this.L));
    if (this.undoStack.length > 300) this.undoStack.shift();
    this.redoStack = [];
    fn(this.L);
    this.afterChange();
  }
  undo(redo = false) {
    const [from, to] = redo ? [this.redoStack, this.undoStack] : [this.undoStack, this.redoStack];
    const s = from.pop();
    if (!s) return;
    to.push(JSON.stringify(this.L));
    this.L = JSON.parse(s);
    this.afterChange();
  }
  /** Names, typed in the header: saved with the next save. */
  setNames(title: string, artist: string) {
    this.entry = { ...this.entry, title, artist };
    this.afterChange();
  }
  private afterChange() {
    this.dirty = true;
    this.draw();
    this.hooks.changed();
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.flush(), 800);
  }
  /** Saves now if anything is pending. */
  flush() {
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    if (!this.dirty) return;
    this.dirty = false;
    this.entry = toEntry(this.L, this.entry);
    this.hooks.save(this.entry);
    this.hooks.changed();
  }
  /** The library sent a newer version of the entry (another tab, the Decks tab, an analysis): take it unless there
   *  are unsaved edits here. */
  update(e: LibraryEntry, det: Detected | null) {
    if (this.dirty) return;
    this.entry = e;
    this.detected = det;
    this.L = fromEntry(e, det);
    this.draw();
    this.hooks.changed();
  }

  setGrid(bpm: number, beat: number) {
    if (!(bpm > 0) || !isFinite(beat)) return;
    this.change((L) => { L.grid = { bpm: +bpm.toFixed(3), beat_s: +beat.toFixed(4) }; });
  }
  autoGrid() {
    const d = this.detected;
    if (d) this.change((L) => { L.grid = { bpm: d.bpm, beat_s: d.beat_s }; });
  }

  // ---- Structure ----
  barLen = () => (this.grid() ? 240 / this.grid()!.bpm : 2);
  /** Nearest eighth note on the beat grid, or with `bars` (Shift) the nearest bar start (counted from the detected
   *  section boundaries, which are on downbeats). */
  snapStruct(t: number, bars: boolean): number {
    const g = this.grid();
    if (!g) return t;
    const step = bars ? this.barLen() : 30 / g.bpm;
    const anchor = bars ? this.detected?.structure?.[1]?.start_s ?? g.beat_s : g.beat_s;
    return anchor + Math.round((t - anchor) / step) * step;
  }
  /** Your own copy of the structure (from the detected one, or one "main" section over the track), edited by fn. */
  private ownStructure(L: Labels, fn: (list: Struct[]) => void) {
    if (!L.structure) L.structure = JSON.parse(JSON.stringify(this.detected?.structure ?? []));
    const list = L.structure!;
    if (!list.length) list.push({ start_s: 0, end_s: this.buffer.duration, bars: 0, label: 'main' });
    fn(list);
    L.structure = list.filter((s) => s.end_s - s.start_s > 0.01).sort((a, b) => a.start_s - b.start_s);
    for (const s of L.structure) {
      s.start_s = r4(s.start_s); s.end_s = r4(s.end_s);
      s.bars = Math.max(0, Math.round(((s.end_s - s.start_s) / this.barLen()) * 4) / 4);
      if (s.kicks !== undefined && s.kicks === (s.label !== 'break')) delete s.kicks; // same as the label's default
    }
  }
  editStructure(fn: (list: Struct[]) => void) {
    this.change((L) => this.ownStructure(L, fn));
  }
  /** Back to the detected structure. */
  resetStructure() {
    this.change((L) => { L.structure = null; });
  }
  /** Mark [a, b) as a break: split the sections at a and b (edges within 0.12 s are reused), label what is inside. */
  private breakRange(list: Struct[], a: number, b: number) {
    for (const at of [a, b]) {
      const s = list.find((s) => at > s.start_s + 0.12 && at < s.end_s - 0.12);
      if (s) { list.push({ ...s, start_s: at }); s.end_s = at; }
    }
    for (const s of list) {
      if (s.start_s >= a - 0.12 && s.end_s <= b + 0.12) { s.label = 'break'; delete s.kicks; }
    }
  }
  /** Break over [a, b), snapped to eighth notes (bars with Shift). */
  markBreak(a: number, b: number, bars: boolean) {
    [a, b] = [this.snapStruct(Math.max(0, a), bars), this.snapStruct(Math.min(this.buffer.duration, b), bars)];
    if (b - a > 0.05) this.editStructure((list) => this.breakRange(list, a, b));
    else this.draw();
  }
  /** Section menu actions. */
  sectionAction(k: number, v: string, t: number, shift: boolean) {
    this.editStructure((list) => {
      const s = list[k];
      if (!s) return;
      if ((STRUCTURE_LABELS as string[]).includes(v)) { s.label = v as SectionLabel; delete s.kicks; }
      else if (v === 'nokicks') s.kicks = noKicks(s);
      else if (v === 'split') {
        const at = this.snapStruct(t, shift);
        if (at > s.start_s + 0.05 && at < s.end_s - 0.05) { list.push({ ...s, start_s: at }); s.end_s = at; }
      } else if (v === 'merge' && k > 0) { list[k - 1].end_s = s.end_s; s.end_s = s.start_s; }
    });
  }
  private boundaryAt(x: number, W: number): number {
    const st = this.structure();
    for (let i = 1; i < st.length; i++) if (Math.abs(this.X(st[i].start_s, W) - x) <= 6) return i;
    return -1;
  }
  private markerAt(x: number, W: number): number {
    let best = -1, bd = 6;
    this.L.markers.forEach((m, i) => { const d = Math.abs(this.X(m.t, W) - x); if (d < bd) { bd = d; best = i; } });
    return best;
  }

  // ---- Markers ----
  addMarker(t: number) {
    const at = r4(this.snapStruct(t, false));
    if (this.L.markers.some((m) => Math.abs(m.t - at) < 0.01)) return this.hooks.msg('there is a marker here already');
    this.change((L) => { L.markers.push({ t: at, label: '', colour: MARKER_COLOURS[0] }); L.markers.sort((a, b) => a.t - b.t); });
  }
  setMarker(i: number, patch: Partial<MarkerS>) {
    if (this.L.markers[i]) this.change((L) => { L.markers[i] = { ...L.markers[i], ...patch }; });
  }
  removeMarker(i: number) {
    if (this.L.markers[i]) this.change((L) => { L.markers.splice(i, 1); });
  }

  // ---- Kick pattern ----
  // A section's kick pattern: one character per eighth note ("x" kick, "." none), 1–8 bars long, repeated from the
  // first bar line of the section to its end. Applying it writes ordinary removes/adds to the kick lane (auto kicks
  // on a pattern step stay, the others are removed, missing ones are added at the nearest attack), so the truth
  // rule stays the same; the pattern itself is kept on the section (kick_pattern) to edit it again.
  private eighth = () => 30 / this.grid()!.bpm;
  private patAnchor = (s: Struct) => { const g = this.grid()!, b = this.barLen(); return g.beat_s + Math.round((s.start_s - g.beat_s) / b) * b; };
  patternFromKicks(s: Struct, bars: number): string {
    const a = this.patAnchor(s), e = this.eighth(), p = Array<string>(bars * 8).fill('.');
    for (const t of this.effective('kick')) {
      const k = Math.round((t - a) / e);
      if (k >= 0 && k < p.length && Math.abs(t - (a + k * e)) < e / 3 && t < s.end_s) p[k] = 'x';
    }
    return p.join('');
  }
  /** Kick times of the pattern over the section, each at the nearest detected kick or attack. */
  private patternTimes(s: Struct, pat: string): number[] {
    const a = this.patAnchor(s), e = this.eighth(), out: number[] = [];
    const num = (k: string) => (Array.isArray(this.detected?.[k]) ? (this.detected![k] as number[]) : []);
    const det = [...num('kick'), ...num('reference_kicks')];
    for (let k = 0; a + k * e < s.end_s - e / 2; k++) {
      const t = a + k * e;
      if (t < s.start_s - e / 2 || pat[k % pat.length] !== 'x') continue;
      let best: number | null = null;
      for (const x of det) if (Math.abs(x - t) <= 0.04 && (best == null || Math.abs(x - t) < Math.abs(best - t))) best = x;
      out.push(r4(best ?? this.snapOnset('kick', t, 0.025, 0.025)));
    }
    return out;
  }
  private applyPattern(L: Labels, s: Struct, pat: string) {
    const K = L.lanes.kick, inS = (t: number) => t >= s.start_s && t < s.end_s, want = this.patternTimes(s, pat);
    const hit = (t: number) => want.findIndex((w) => Math.abs(w - t) <= 0.04);
    K.add = K.add.filter((t) => !inS(t));
    if (noKicks(s)) s.kicks = true; // a pattern means kicks here
    for (const m of this.autoMarkers('kick')) {
      if (!inS(m.t)) continue;
      const i = hit(m.t);
      if (i >= 0) { want.splice(i, 1); K.remove = K.remove.filter((r) => Math.abs(r - m.t) > TOL); }
      else if (m.state === 'kept') K.remove.push(r4(m.t));
    }
    K.add.push(...want);
    K.add.sort((a, b) => a - b);
    s.kick_pattern = pat;
  }
  applyPatternTo(k: number, pat: string, all: boolean) {
    const label = this.structure()[k]?.label;
    this.change((L) => this.ownStructure(L, (list) => {
      for (const [i, s] of list.entries()) if (i === k || (all && s.label === label)) this.applyPattern(L, s, pat);
    }));
    this.hooks.msg(all ? `pattern applied to all "${label}" sections` : 'pattern applied');
  }

  // ---- Range brush ----
  /** Ctrl+drag: remove every marker in [a, b]; with Shift: bring back the auto markers there. */
  private brush(lane: LaneName, a: number, b: number, restore: boolean) {
    this.change((L) => {
      const X = L.lanes[lane], inR = (t: number) => t >= a && t <= b;
      if (restore) { X.remove = X.remove.filter((t) => !inR(t)); return; }
      X.add = X.add.filter((t) => !inR(t));
      for (const m of this.autoMarkers(lane)) if (inR(m.t) && m.state === 'kept') X.remove.push(r4(m.t));
    });
  }

  // ---- Playback and clicks ----
  now = () => (this.playing ? this.playOff + (this.ctx.currentTime - this.playT0) : this.pos);
  play() {
    if (this.playing) return;
    void this.ctx.resume();
    this.gain.gain.value = this.volume;
    const src = this.ctx.createBufferSource();
    src.buffer = this.buffer;
    src.connect(this.gain);
    this.playT0 = this.ctx.currentTime + 0.05;
    this.playOff = this.pos;
    src.start(this.playT0, this.pos);
    src.onended = () => { if (this.playing && this.now() >= this.buffer.duration - 0.01) { this.stop(); this.pos = 0; this.draw(); } };
    this.src = src;
    this.playing = true;
    this.scheduledTo = this.pos;
    this.clickTimer = setInterval(() => this.scheduleClicks(), 25);
    this.scheduleClicks();
    this.hooks.changed();
    this.raf = requestAnimationFrame(() => this.tick());
  }
  stop() {
    if (!this.playing) return;
    this.pos = this.now();
    this.playing = false;
    try { this.src?.stop(); } catch { /* already stopped */ }
    if (this.clickTimer) clearInterval(this.clickTimer);
    for (const v of this.voices) try { v.stop(); } catch { /* ended */ }
    this.voices = [];
    cancelAnimationFrame(this.raf);
    this.hooks.changed();
  }
  toggle = () => (this.playing ? this.stop() : this.play());
  seek(t: number) {
    const was = this.playing;
    this.stop();
    this.pos = Math.max(0, Math.min(this.buffer.duration, t));
    if (was) this.play(); else { this.draw(); this.hooks.changed(); }
  }
  setVolume(v: number) {
    this.volume = v;
    this.gain.gain.value = v;
  }
  private beep(at: number, hz: number, amp: number) {
    const o = this.ctx.createOscillator(), g = this.ctx.createGain();
    o.frequency.value = hz;
    g.gain.setValueAtTime(amp, at);
    g.gain.exponentialRampToValueAtTime(0.001, at + 0.03);
    o.connect(g); g.connect(this.ctx.destination);
    o.start(at); o.stop(at + 0.035);
    this.voices.push(o);
    o.onended = () => { this.voices = this.voices.filter((v) => v !== o); };
  }
  private scheduleClicks() {
    const until = this.now() + 0.15;
    const toCtx = (t: number) => this.playT0 + (t - this.playOff);
    const lanes: [LaneName, boolean, number, number][] = [['kick', this.clickKick, 1500, 0.3], ['snare', this.clickSnare, 3000, 0.2]];
    for (const [lane, on, hz, amp] of lanes) {
      if (!on) continue;
      for (const t of this.effective(lane)) if (t >= this.scheduledTo && t < until) this.beep(Math.max(this.ctx.currentTime, toCtx(t)), hz, amp);
    }
    this.scheduledTo = until;
  }
  private tick() {
    if (!this.playing) return;
    const t = this.now(), v = this.view;
    if (t > v.start + v.dur * 0.85 || t < v.start) v.start = Math.max(0, t - v.dur * 0.15);
    this.draw();
    this.hooks.changed();
    this.raf = requestAnimationFrame(() => this.tick());
  }
  /** Moves the playhead by bars (or beats) and keeps it in view. */
  step(beats: number) {
    const g = this.grid(), beat = g ? 60 / g.bpm : 0.5;
    this.seek(this.now() + beats * beat);
    const v = this.view;
    if (this.now() < v.start || this.now() > v.start + v.dur) { v.start = Math.max(0, this.now() - v.dur * 0.15); this.draw(); }
  }

  // ---- Editing ----
  /** Steepest rise of a lane's band envelope in [t - before, t + after]: where the attack is. */
  snapOnset(lane: LaneName, t: number, before = 0.06, after = 0.06): number {
    const env = this.env[lane], d = env.db;
    const a = Math.max(3, Math.floor((t - before) / env.dt)), b = Math.min(d.length - 3, Math.ceil((t + after) / env.dt));
    let best = -Infinity, at = t;
    for (let i = a; i <= b; i++) {
      const r = d[i + 2] - d[i - 3];
      if (r > best) { best = r; at = i * env.dt; }
    }
    return at;
  }
  private snapped(lane: LaneName, t: number, mode: string, before?: number, after?: number): number {
    if (mode === 'onset') return this.snapOnset(lane, t, before, after);
    const g = this.grid();
    if (mode === 'grid' && g) { const p = 60 / g.bpm; return g.beat_s + Math.round((t - g.beat_s) / p) * p; }
    return t;
  }
  private laneClick(lane: LaneName, t: number, W: number, raw: boolean) {
    const Ln = this.L.lanes[lane];
    const hitTol = (7 / W) * this.view.dur;
    const adds = Ln.add.map((x, i) => ({ x, i })).filter((a) => Math.abs(a.x - t) <= hitTol).sort((p, q) => Math.abs(p.x - t) - Math.abs(q.x - t));
    const autos = this.autoMarkers(lane).filter((m) => m.state !== 'break' && Math.abs(m.t - t) <= hitTol).sort((p, q) => Math.abs(p.t - t) - Math.abs(q.t - t));
    if (adds.length) return this.change((L) => { L.lanes[lane].add.splice(adds[0].i, 1); });
    if (autos.length) {
      const m = autos[0];
      return this.change((L) => {
        const X = L.lanes[lane];
        if (m.state === 'removed') X.remove = X.remove.filter((r) => Math.abs(r - m.t) > TOL);
        else X.remove.push(r4(m.t));
      });
    }
    const at = r4(this.snapped(lane, t, raw ? 'off' : this.snap));
    this.change((L) => { L.lanes[lane].add.push(at); L.lanes[lane].add.sort((a, b) => a - b); });
  }
  /** K / S while listening: the attack is usually just before the key press. */
  addAtPlayhead(lane: LaneName) {
    const at = r4(this.snapped(lane, this.now(), this.snap, 0.25, 0.04));
    if (near(this.effective(lane), at, 0.08)) return this.hooks.msg(lane + ' already marked there');
    this.change((L) => { L.lanes[lane].add.push(at); L.lanes[lane].add.sort((a, b) => a - b); });
  }
  /** B: start, then end a break at the playhead. */
  breakAtPlayhead() {
    const t = r4(this.now());
    if (this.pendingBreak == null) {
      this.pendingBreak = t;
      this.hooks.msg(`break starts at ${t.toFixed(2)} s; press B again at its end`);
      this.draw();
      return;
    }
    const [a, b] = [Math.min(this.pendingBreak, t), Math.max(this.pendingBreak, t)];
    this.pendingBreak = null;
    this.markBreak(a, b, false);
  }

  // ---- Pointer ----
  private X = (t: number, W: number) => ((t - this.view.start) / this.view.dur) * W;
  private T = (x: number, W: number) => this.view.start + (x / W) * this.view.dur;
  private hover(e: MouseEvent) {
    if (this.drag || !this.main) return;
    const r = this.main.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    const row = rowAt(y);
    this.main.style.cursor = (row === 'structure' && this.boundaryAt(x, r.width) > 0) ? 'col-resize'
      : row === 'wave' && this.markerAt(x, r.width) >= 0 ? 'pointer' : 'crosshair';
  }
  private down(e: MouseEvent) {
    if (!this.main || e.button !== 0) return;
    const r = this.main.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top, W = r.width;
    const row = rowAt(y), t = this.T(x, W);
    this.drag = {
      row, x0: x, t0: t, start0: this.view.start, moved: false, shift: e.shiftKey, ctrl: e.ctrlKey, W,
      boundary: row === 'structure' ? this.boundaryAt(x, W) : -1, marker: row === 'wave' ? this.markerAt(x, W) : -1,
    };
  }
  private move(e: MouseEvent) {
    const d = this.drag;
    if (!d || !this.main) return;
    const r = this.main.getBoundingClientRect(), x = e.clientX - r.left;
    if (Math.abs(x - d.x0) > 3) d.moved = true;
    if (!d.moved) return;
    if (d.row === 'wave' && d.marker >= 0) {
      this.draw();
      const [g, W] = this.fit(this.main), mx = this.X(this.snapStruct(this.T(x, W), e.shiftKey), W);
      g.strokeStyle = '#fff'; g.lineWidth = 2;
      g.beginPath(); g.moveTo(mx, 0); g.lineTo(mx, ROWS.structure[0]); g.stroke(); g.lineWidth = 1;
    } else if (d.row === 'wave') {
      this.view.start = Math.max(0, Math.min(this.buffer.duration - this.view.dur, d.start0 - ((x - d.x0) / d.W) * this.view.dur));
      this.draw();
    } else if (d.row === 'structure' && d.boundary > 0) {
      this.draw();
      const [g, W] = this.fit(this.main), bx = this.X(this.snapStruct(this.T(x, W), e.shiftKey), W);
      g.strokeStyle = '#fff'; g.lineWidth = 2;
      g.beginPath(); g.moveTo(bx, 0); g.lineTo(bx, ROWS.structure[0]); g.stroke(); g.lineWidth = 1;
    } else if (d.row === 'structure') {
      this.draw();
      const [g, W] = this.fit(this.main);
      const a = this.X(this.snapStruct(d.t0, e.shiftKey), W), b = this.X(this.snapStruct(this.T(x, W), e.shiftKey), W);
      g.fillStyle = 'rgba(194,24,91,0.6)';
      g.fillRect(Math.min(a, b), ROWS.structure[0] + 6, Math.abs(b - a), ROWS.structure[1] - ROWS.structure[0] - 12);
    } else if ((d.row === 'kick' || d.row === 'snare') && d.ctrl) {
      this.draw();
      const [g] = this.fit(this.main), [y0, y1] = ROWS[d.row];
      g.fillStyle = e.shiftKey ? 'rgba(120,220,120,0.25)' : 'rgba(255,80,80,0.25)';
      g.fillRect(Math.min(d.x0, x), y0, Math.abs(x - d.x0), y1 - y0);
    }
  }
  private up(e: MouseEvent) {
    const d = this.drag;
    if (!d || !this.main) return;
    this.drag = null;
    const r = this.main.getBoundingClientRect(), x = e.clientX - r.left, t = this.T(x, d.W);
    if (d.row === 'wave') {
      const i = d.marker, at = r4(this.snapStruct(t, e.shiftKey));
      if (i >= 0 && d.moved) this.change((L) => { L.markers[i].t = at; L.markers.sort((a, b) => a.t - b.t); });
      else if (i >= 0) this.hooks.markerMenu(i, { x: e.clientX, y: e.clientY });
      else if (!d.moved) this.seek(t);
      return;
    }
    if (d.row === 'structure') {
      if (d.boundary > 0 && d.moved) {
        const i = d.boundary, at = this.snapStruct(t, e.shiftKey), st = this.structure();
        const lo = st[i - 1].start_s + 0.05, hi = st[i].end_s - 0.05;
        if (at > lo && at < hi) this.editStructure((list) => { list[i - 1].end_s = at; list[i].start_s = at; });
        else this.draw();
      } else if (d.moved) this.markBreak(Math.min(d.t0, t), Math.max(d.t0, t), e.shiftKey);
      else {
        const k = this.structure().findIndex((s) => t >= s.start_s && t < s.end_s);
        if (k >= 0) this.hooks.sectionMenu(k, t, { x: e.clientX, y: e.clientY });
      }
      return;
    }
    if ((d.row === 'kick' || d.row === 'snare') && d.moved && d.ctrl) this.brush(d.row, Math.min(d.t0, t), Math.max(d.t0, t), e.shiftKey);
    else if ((d.row === 'kick' || d.row === 'snare') && !d.moved) this.laneClick(d.row, d.t0, d.W, d.shift);
  }
  private wheel(e: WheelEvent) {
    if (!this.main) return;
    e.preventDefault();
    const r = this.main.getBoundingClientRect(), x = e.clientX - r.left, W = r.width, v = this.view, dur = this.buffer.duration;
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      v.start = Math.max(0, Math.min(dur - v.dur, v.start + ((e.deltaX || e.deltaY) / W) * v.dur));
    } else {
      const at = this.T(x, W), k = Math.exp(e.deltaY * 0.0015);
      v.dur = Math.max(0.5, Math.min(dur, v.dur * k));
      v.start = Math.max(0, Math.min(dur - v.dur, at - (x / W) * v.dur));
    }
    this.draw();
  }
  zoom(k: number) {
    const v = this.view, dur = this.buffer.duration, c = v.start + v.dur / 2;
    v.dur = Math.max(0.5, Math.min(dur, v.dur * k));
    v.start = Math.max(0, Math.min(dur - v.dur, c - v.dur / 2));
    this.draw();
  }
  private overSeek(e: MouseEvent) {
    if (!this.over) return;
    const r = this.over.getBoundingClientRect(), t = ((e.clientX - r.left) / r.width) * this.buffer.duration;
    this.view.start = Math.max(0, Math.min(this.buffer.duration - this.view.dur, t - this.view.dur / 2));
    this.draw();
  }

  // ---- Drawing ----
  private fit(c: HTMLCanvasElement): [CanvasRenderingContext2D, number, number] {
    const r = c.getBoundingClientRect(), d = devicePixelRatio || 1;
    if (c.width !== Math.round(r.width * d) || c.height !== Math.round(r.height * d)) {
      c.width = Math.round(r.width * d); c.height = Math.round(r.height * d);
    }
    const g = c.getContext('2d')!;
    g.setTransform(d, 0, 0, d, 0, 0);
    return [g, r.width, r.height];
  }
  /** Waveform colour at [t0, t1): bass red, mids green, highs blue (each band against its own loud level). */
  private bandColour(t0: number, t1: number): string {
    const lvl = (e: Env) => {
      const a = Math.max(0, Math.floor(t0 / e.dt)), b = Math.min(e.db.length, Math.max(a + 1, Math.ceil(t1 / e.dt)));
      let m = -Infinity;
      for (let i = a; i < b; i++) m = Math.max(m, e.db[i]);
      return Math.max(0, Math.min(1, Math.pow(10, (m - e.top) / 20)));
    };
    const r = lvl(this.env.kick), g = lvl(this.env.snare), b = lvl(this.env.high);
    const k = 255 / Math.max(r, g, b, 0.2);
    return `rgb(${Math.round(r * k * 0.95 + 30)},${Math.round(g * k * 0.8 + 30)},${Math.round(b * k + 30)})`;
  }
  draw() {
    if (!this.main || !this.over) return;
    this.drawOverview(this.over);
    const [g, W, H] = this.fit(this.main);
    g.clearRect(0, 0, W, H);
    const v = this.view, t0 = v.start, t1 = v.start + v.dur, X = (t: number) => this.X(t, W);
    // Sections without kicks: tinted behind everything.
    for (const s of this.structure()) {
      const a = X(s.start_s), b = X(s.end_s);
      if (b < 0 || a > W || !noKicks(s)) continue;
      g.fillStyle = 'rgba(194,24,91,0.13)';
      g.fillRect(a, 0, b - a, ROWS.structure[0]);
    }
    // Beat grid: bar lines stronger, bar numbers in the waveform row.
    const gr = this.grid();
    if (gr) {
      const p = 60 / gr.bpm;
      let k = Math.ceil((t0 - gr.beat_s) / p);
      for (let t = gr.beat_s + k * p; t <= t1; t += p, k++) {
        const x = X(t), bar = ((k % 4) + 4) % 4 === 0;
        g.strokeStyle = bar ? 'rgba(255,255,255,0.28)' : 'rgba(255,255,255,0.10)';
        g.beginPath(); g.moveTo(x, 0); g.lineTo(x, ROWS.structure[0]); g.stroke();
        if (bar && v.dur < 40) {
          g.fillStyle = C.dim; g.font = '10px system-ui';
          g.fillText(String(Math.floor(k / 4) + 1), x + 3, 11);
        }
      }
    }
    // Waveform.
    const [wy0, wy1] = ROWS.wave, mid = (wy0 + wy1) / 2, amp = (wy1 - wy0) / 2 - 4;
    const spp = (v.dur * this.sr) / W;
    for (let x = 0; x < W; x++) {
      const a = Math.max(0, Math.floor((t0 + (x / W) * v.dur) * this.sr)), b = Math.min(this.mono.length, a + Math.max(1, Math.ceil(spp)));
      let lo = 0, hi = 0;
      const step = Math.max(1, Math.floor((b - a) / 200));
      for (let i = a; i < b; i += step) { const s = this.mono[i]; if (s < lo) lo = s; if (s > hi) hi = s; }
      g.fillStyle = this.bandColour(this.T(x, W), this.T(x + 1, W));
      g.fillRect(x, mid - hi * amp, 1, Math.max(1, (hi - lo) * amp));
    }
    // Structure: yours, or the detected one.
    const [sy0, sy1] = ROWS.structure;
    for (const s of this.structure()) {
      const a = X(s.start_s), b = X(s.end_s);
      if (b < 0 || a > W) continue;
      g.fillStyle = SECTION_COLOURS[s.label] ?? '#666';
      g.fillRect(a + 1, sy0 + 6, b - a - 2, sy1 - sy0 - 12);
      if (noKicks(s)) { g.fillStyle = C.brk; g.fillRect(a + 1, sy1 - 12, b - a - 2, 6); }
      g.fillStyle = '#fff'; g.font = '11px system-ui';
      g.fillText(`${s.label} ${s.bars}${noKicks(s) && s.label !== 'break' ? ' · no kicks' : ''}`, Math.max(a, 0) + 5, sy0 + 24);
    }
    if (!this.L.structure && this.structure().length) {
      g.fillStyle = C.dim; g.font = '10px system-ui';
      g.fillText('detected', W - 52, sy1 - 2);
    }
    // Lanes.
    this.laneDraw(g, W, 'kick', C.kick, C.kickadd);
    this.laneDraw(g, W, 'snare', C.snare, C.snareadd);
    // Markers: lines over the waveform with their labels.
    for (const m of this.L.markers) {
      const x = X(m.t);
      if (x < -2 || x > W + 2) continue;
      g.fillStyle = m.colour;
      g.fillRect(Math.round(x) - 1, 0, 2, ROWS.wave[1]);
      g.fillRect(Math.round(x) - 5, 0, 10, 4);
      if (m.label) { g.font = '11px system-ui'; g.fillText(m.label, x + 5, 24); }
    }
    // Row separators and labels.
    g.strokeStyle = C.line;
    g.fillStyle = C.dim; g.font = '11px system-ui';
    for (const [name, [a]] of Object.entries(ROWS)) {
      g.beginPath(); g.moveTo(0, a + 0.5); g.lineTo(W, a + 0.5); g.stroke();
      if (name === 'kick' || name === 'snare') g.fillText(`${name} (${this.effective(name).length})`, 6, a + 13);
    }
    // Playhead.
    const px = X(this.now());
    g.strokeStyle = C.play; g.lineWidth = 1.5;
    g.beginPath(); g.moveTo(px, 0); g.lineTo(px, H); g.stroke(); g.lineWidth = 1;
    if (this.pendingBreak != null) {
      const a = X(this.pendingBreak);
      g.fillStyle = 'rgba(194,24,91,0.35)';
      g.fillRect(Math.min(a, px), ROWS.structure[0] + 6, Math.abs(px - a), ROWS.structure[1] - ROWS.structure[0] - 12);
    }
  }
  private laneDraw(g: CanvasRenderingContext2D, W: number, lane: LaneName, autoCol: string, addCol: string) {
    const [y0, y1] = ROWS[lane], env = this.env[lane];
    const h = y1 - y0 - 18, base = y1 - 4;
    // Band envelope.
    g.strokeStyle = 'rgba(255,255,255,0.45)';
    g.beginPath();
    for (let x = 0; x < W; x++) {
      const a = Math.floor(this.T(x, W) / env.dt), b = Math.max(a + 1, Math.floor(this.T(x + 1, W) / env.dt));
      let m = -Infinity;
      for (let i = Math.max(0, a); i < Math.min(env.db.length, b); i++) m = Math.max(m, env.db[i]);
      const v = Math.max(0, Math.min(1, (m - env.bottom) / (env.top - env.bottom)));
      if (x) g.lineTo(x, base - v * h); else g.moveTo(x, base - v * h);
    }
    g.stroke();
    // Comparison lane from the analyser: small ticks at the top.
    const cmp = this.compare, raw = this.detected?.[cmp];
    if (cmp !== 'none' && Array.isArray(raw) && cmp !== this.L.lanes[lane].base && cmp.startsWith(lane)) {
      g.strokeStyle = 'rgba(255,255,255,0.6)';
      for (const t of raw as number[]) {
        const x = this.X(t, W);
        if (x < -2 || x > W + 2) continue;
        g.beginPath(); g.moveTo(x, y0 + 16); g.lineTo(x, y0 + 26); g.stroke();
      }
    }
    const my = y0 + 40;
    for (const m of this.autoMarkers(lane)) {
      const x = this.X(m.t, W);
      if (x < -6 || x > W + 6) continue;
      g.strokeStyle = autoCol; g.fillStyle = autoCol;
      g.globalAlpha = m.state === 'kept' ? 1 : 0.45;
      g.beginPath(); g.moveTo(x, my); g.lineTo(x, base); g.stroke();
      g.beginPath(); g.arc(x, my, 5, 0, 2 * Math.PI);
      if (m.state === 'kept') g.fill(); else g.stroke();
      if (m.state === 'removed') { g.beginPath(); g.moveTo(x - 5, my - 5); g.lineTo(x + 5, my + 5); g.moveTo(x + 5, my - 5); g.lineTo(x - 5, my + 5); g.stroke(); }
      g.globalAlpha = 1;
    }
    g.fillStyle = addCol; g.strokeStyle = addCol;
    for (const t of this.L.lanes[lane].add) {
      const x = this.X(t, W);
      if (x < -6 || x > W + 6) continue;
      g.beginPath(); g.moveTo(x, my); g.lineTo(x, base); g.stroke();
      g.beginPath(); g.moveTo(x, my - 7); g.lineTo(x + 6, my); g.lineTo(x, my + 7); g.lineTo(x - 6, my); g.closePath(); g.fill();
    }
  }
  private drawOverview(c: HTMLCanvasElement) {
    const [g, W, H] = this.fit(c);
    g.clearRect(0, 0, W, H);
    const dur = this.buffer.duration, ox = (t: number) => (t / dur) * W;
    for (const s of this.structure()) {
      if (!noKicks(s)) continue;
      g.fillStyle = 'rgba(194,24,91,0.4)';
      g.fillRect(ox(s.start_s), 0, ox(s.end_s) - ox(s.start_s), H);
    }
    for (let x = 0; x < W; x++) {
      const v = this.peaks[Math.floor((x / W) * this.peaks.length)];
      g.fillStyle = this.bandColour((x / W) * dur, ((x + 1) / W) * dur);
      g.fillRect(x, H / 2 - v * (H / 2 - 6), 1, Math.max(1, v * (H - 12)));
    }
    for (const s of this.structure()) {
      g.fillStyle = SECTION_COLOURS[s.label] ?? '#666';
      g.fillRect(ox(s.start_s), 0, ox(s.end_s) - ox(s.start_s) - 1, 5);
    }
    for (const m of this.L.markers) { g.fillStyle = m.colour; g.fillRect(ox(m.t), 0, 2, H); }
    g.fillStyle = C.kick;
    for (const t of this.effective('kick')) g.fillRect(ox(t), H - 4, 1, 4);
    g.strokeStyle = '#fff';
    g.strokeRect(ox(this.view.start) + 0.5, 0.5, Math.max(2, ox(this.view.dur)) - 1, H - 1);
    g.fillStyle = C.play;
    g.fillRect(ox(this.now()), 0, 1.5, H);
  }
}
