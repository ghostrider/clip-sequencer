// App state: what the engine sends over /ws, plus local view state (selected deck tab,
// sequence, step, zoom). Selecting a deck tab only changes the view (SPEC §7.2).

import { applyTheme, resolveTheme } from './themes';
import { uuid } from './secure';
import type {
  Appearance, ClipRef, ClipView, Command, CueAt, DeckMixer, DeckPosition, LibraryView, DecksView, ClockOutView, DeckView, EditOp, FfglStatus, Lane, LogRecord, LogStats, LutsView, PatternDo, PatternView, PendingView,
  Repeat, RunView, RuntimeState, SequenceView, Start, Step, StructureState, UpdateView, Uuid, VersionInfo, VlibView, When,
} from './types';

/** Top-level tabs, in the bar's order: Ctrl+1 Sequencer, Ctrl+2 Video Library, Ctrl+3 LUTs, Ctrl+4 Decks,
 * Ctrl+5 Audio Library, Ctrl+6 Stems, Ctrl+7 Console; Patterns (second in the bar) has Ctrl+8. */
export type MainTab = 'sequencer' | 'patterns' | 'console' | 'luts' | 'stems' | 'decks' | 'library' | 'video';

export type InfoDialog = 'about' | 'licenses' | 'shortcuts' | 'quit' | 'ffgl';

const CURVES_KEY = 'seq.showCurves';
function loadShowCurves(): boolean {
  try {
    return localStorage.getItem(CURVES_KEY) === '1';
  } catch {
    return false;
  }
}

const ON_TOP_KEY = 'seq.onTop';
function loadOnTop(): boolean {
  try {
    return localStorage.getItem(ON_TOP_KEY) === '1';
  } catch {
    return false;
  }
}

const ZOOM_KEY = 'seq.uiZoom';
function loadUiZoom(): number {
  try {
    const z = Number(localStorage.getItem(ZOOM_KEY));
    return z >= 0.5 && z <= 2 ? z : 1;
  } catch {
    return 1;
  }
}
/** CSS zoom on the root (browser UI); remembered per browser. */
function applyUiZoom(z: number) {
  document.documentElement.style.zoom = z === 1 ? '' : String(z);
  try {
    localStorage.setItem(ZOOM_KEY, String(z));
  } catch {
    /* private mode: not remembered */
  }
}

/** Records the Console tab keeps (the app's ring buffer holds as many). */
export const LOG_LIMIT = 5000;

/** Step lengths are in sixteenths (file format v2); 4/4 only. */
export const SIXTEENTHS_PER_BAR = 16;
export const TICKS_PER_SIXTEENTH = 6;
/** Default resize snap: an eighth (Shift while dragging snaps to sixteenths). */
export const SNAP_SIXTEENTHS = 2;
/** Patterns (SPEC §20): the placeholders of a bank, and the lengths in bars. */
export const PLACEHOLDERS = ['A', 'B', 'C', 'D'];
export const PATTERN_BARS = [1, 2, 4, 8, 16];

/** Identifies a deck tab: its position (deck names need not be unique), or the name of an orphaned deck. */
export function deckKey(d: DeckView): string {
  return d.index !== null ? `#${d.index}` : `name:${d.name}`;
}

class AppState {
  structure = $state<StructureState | null>(null);
  runtime = $state<RuntimeState | null>(null);
  connected = $state(false);
  /** Running inside the desktop shell (`/api/version`): Ctrl+Q and the zoom keys go to it. */
  desktop = $state(false);
  version = $state<VersionInfo | null>(null);

  /** Top-level tab (M12 E). Log records only flow while the Console tab is open. */
  tab = $state<MainTab>('sequencer');
  /** Decks tab: the DJ deck source and what is on each deck (`decks` message). */
  deckLink = $state<DecksView | null>(null);
  /** The clock's outputs, shift and deck (SPEC §18). */
  clockOut = $state<ClockOutView | null>(null);
  /** Decks tab: gets the playheads (`deck_positions`, only while the tab is open). Not reactive: 20 Hz. */
  onDeckPositions: ((p: DeckPosition[]) => void) | null = null;
  /** Decks tab: faders, crossfader and on air (`deck_mixer`, only while the tab is open). */
  deckMixer = $state<DeckMixer | null>(null);
  /** The track library (SPEC §17), from the `library` message. */
  library = $state<LibraryView | null>(null);
  /** Video Library (SPEC §19): folders, scan, ffmpeg; the clips themselves are fetched by the tab. */
  vlib = $state<VlibView | null>(null);
  /** The LUT library (SPEC §14), from the `luts` message. */
  luts = $state<LutsView | null>(null);
  /** LUT selected in the LUT tab. */
  selectedLut = $state<string | null>(null);
  logs = $state.raw<LogRecord[]>([]);
  logStats = $state<LogStats>({ errors: 0, dropped: 0 });
  /** Error count when the Console tab was last visible (for the badge). */
  errorsSeen = $state(0);
  /** Preferences dialog (clock source and MIDI input, theme). */
  prefsOpen = $state(false);
  /** Preferences tab shown when it opens (the clock chip opens the Clock tab). */
  prefsTab = $state<'clock' | 'outputs' | 'appearance' | 'updates' | 'recording' | 'videos' | 'remote' | 'log'>('clock');
  /** In-app update state (SPEC §15) and whether its dialog is open. */
  update = $state<UpdateView | null>(null);
  updateOpen = $state(false);
  /** Theme settings from the app (SPEC §9.7). */
  appearance = $state<Appearance>({
    theme: null,
    custom_themes: [],
    guide_lines: null,
    debug_log: false,
    remote_ui: false,
    record_quantize: 1,
    record_latency_ms: 0,
  });
  /** True while Preferences shows a theme that is not saved yet: updates from the app do not repaint. */
  themePreview = false;
  /** Info dialogs of the Help menu (M11 Phase F); one at a time. */
  dialog = $state<InfoDialog | null>(null);
  /** Status-bar hint about the bundled FFGL plugin (M11 G3): missing in Resolume's folder, or an update. */
  ffglHint = $state<'missing' | 'update' | null>(null);
  /** Browser UI only: page zoom set from the View menu (the desktop app zooms its window). */
  uiZoom = $state(loadUiZoom());
  /** Desktop app only: the window stays above other windows; remembered and set again at the next start. */
  onTop = $state(loadOnTop());
  /** The opacity curve strips under the lanes (SPEC §20); remembered. */
  showCurves = $state(loadShowCurves());

  /** Deck tab being shown (see `deckKey`); `null` = follow the live deck. */
  viewDeckKey = $state<string | null>(null);
  selectedSeq = $state<Uuid | null>(null);
  /** Pattern chosen in the Patterns tab (see `shownPattern`). */
  selectedPattern = $state<Uuid | null>(null);
  selectedStep = $state<{ lane: number; index: number } | null>(null);
  /**
   * Shift+click (SPEC §9.3): the other end (`to`) of a run of adjacent steps in the selected step's lane. It counts
   * only while the selected step is still `anchor` in `lane`, so selecting another step ends the run.
   */
  selectedRange = $state<{ lane: number; anchor: number; to: number } | null>(null);
  /** Steps copied with Ctrl+C; Ctrl+V adds them at the end of a lane (any sequence). */
  stepClipboard = $state.raw<Step[] | null>(null);
  /** Selected lane of the selected sequence (lane inspector, SPEC §9.4); a selected step wins. */
  selectedLane = $state<number | null>(null);
  /** Pixels per sixteenth in the lane grid. */
  zoom = $state(7);
  search = $state('');
  /** Waiting for a clip click in the browser to relink the selected step. */
  relinking = $state(false);
  /** Selected section marker of the selected sequence (index in its sorted list; SPEC §9.3). */
  selectedSection = $state<number | null>(null);
  /** What a clip click relinks (format v4 choices): the step itself, a new choice, or choice option `n` (1…). */
  relinkTarget = $state<'step' | 'add' | number>('step');
  /** Pending deck-switch confirmation (SPEC §7.2 step 1). */
  confirmSwitch = $state<{ seq: Uuid; name: string; deck: string; running: string[] } | null>(null);

  private ws: WebSocket | null = null;

  connect() {
    const proto = location.protocol === 'https:' ? 'wss' : 'ws';
    const ws = new WebSocket(`${proto}://${location.host}/ws`);
    this.ws = ws;
    ws.onopen = () => {
      this.connected = true;
      fetch('/api/version')
        .then((r) => r.json())
        .then((v: VersionInfo) => {
          this.version = v;
          this.desktop = v.desktop === true;
          // The browser UI's zoom from an earlier visit; the desktop window (same origin) zooms itself.
          document.documentElement.style.zoom = !this.desktop && this.uiZoom !== 1 ? String(this.uiZoom) : '';
          if (this.desktop && this.onTop) this.send({ cmd: 'shell', action: 'on_top' });
        })
        .catch(() => {});
      if (this.tab === 'console') this.send({ cmd: 'log_subscribe' });
      if (this.tab === 'decks') this.send({ cmd: 'decks_subscribe' });
      this.checkFfgl();
    };
    ws.onclose = () => {
      this.connected = false;
      setTimeout(() => this.connect(), 1000);
    };
    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.type === 'structure') this.structure = msg.data;
      else if (msg.type === 'runtime') this.runtime = msg.data;
      else if (msg.type === 'log_snapshot') {
        this.logs = msg.data.records.slice(-LOG_LIMIT);
        this.logStats = msg.data.stats;
      } else if (msg.type === 'log') this.addLogs(msg.data);
      else if (msg.type === 'log_stats') this.logStats = msg.data;
      else if (msg.type === 'luts') this.luts = msg.data;
      else if (msg.type === 'decks') this.deckLink = msg.data;
      else if (msg.type === 'clock_out') this.clockOut = msg.data;
      else if (msg.type === 'deck_positions') this.onDeckPositions?.(msg.data);
      else if (msg.type === 'deck_mixer') this.deckMixer = msg.data;
      else if (msg.type === 'library') this.library = msg.data;
      else if (msg.type === 'vlib') this.vlib = msg.data;
      else if (msg.type === 'update') {
        this.update = msg.data;
        // The start-up check found something to offer, or an install runs: show the dialog.
        if (msg.data.ask || msg.data.phase) this.updateOpen = true;
      }
      else if (msg.type === 'appearance') {
        this.appearance = msg.data;
        if (!this.themePreview) this.applySavedTheme();
      }
    };
  }

  /** Shows the theme saved in the settings. */
  applySavedTheme() {
    applyTheme(resolveTheme(this.appearance.theme, this.appearance.custom_themes));
  }

  send(cmd: Command) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(cmd));
  }

  /** The app's clock from the DJ decks: from this deck, or from the dominant one (null). */
  useDeckClock(deck: number | null) {
    this.send({ cmd: 'set_clock_deck', deck });
    if (this.runtime?.clock.source !== 'decks') this.send({ cmd: 'set_clock_source', source: 'decks' });
  }

  /** A timeline edit: of a pattern if the sequence is one (SPEC §20), else of the sequence file. */
  edit(op: EditOp) {
    if ('seq' in op && this.patterns.some((p) => p.view.sequence.id === op.seq)) this.pattern({ do: 'edit', op });
    else this.send({ cmd: 'edit', op });
  }

  pattern(d: PatternDo) {
    this.send({ cmd: 'pattern', ...d });
  }

  /** The FFGL plugin hint: only when this build bundles the plugin (a release), and only when it is missing
   *  in Resolume's plugin folder or older there. Never installs anything by itself. */
  async checkFfgl() {
    try {
      const r = await fetch('/api/ffgl');
      if (!r.ok) return;
      const s: FfglStatus = await r.json();
      if (!s.bundled_version) this.ffglHint = null;
      else if (!s.installed) this.ffglHint = 'missing';
      else if (s.installed.ours && s.action === 'update') this.ffglHint = 'update';
      else this.ffglHint = null;
    } catch {
      /* the hint is optional */
    }
  }

  // ---- menus (M11 Phase F) ----

  /** Help → Check for updates… */
  checkForUpdates() {
    this.updateOpen = true;
    this.send({ cmd: 'check_update' });
  }

  openDialog(d: InfoDialog) {
    this.prefsOpen = false;
    this.dialog = d;
  }

  /** Project links, from Cargo metadata via `/api/version` (fallbacks until it has loaded). */
  get links() {
    const repo = this.version?.repository ?? 'https://github.com/ghostrider/clip-sequencer';
    const home = this.version?.homepage ?? 'https://ghostrider.github.io/clip-sequencer/';
    const site = home.endsWith('/') ? home : `${home}/`;
    return { repo, site, manual: `${site}manual/`, issues: `${repo}/issues/new/choose` };
  }

  /** View menu of the browser UI: `step` in 10 % steps, `null` resets. */
  setShowCurves(on: boolean) {
    this.showCurves = on;
    try {
      localStorage.setItem(CURVES_KEY, on ? '1' : '0');
    } catch {
      // not remembered
    }
  }

  setOnTop(on: boolean) {
    this.onTop = on;
    try {
      localStorage.setItem(ON_TOP_KEY, on ? '1' : '0');
    } catch {
      // not remembered
    }
    this.send({ cmd: 'shell', action: on ? 'on_top' : 'not_on_top' });
  }

  zoomUi(step: number | null) {
    const z = step === null ? 1 : Math.round((this.uiZoom + step) * 10) / 10;
    this.uiZoom = Math.min(2, Math.max(0.5, z));
    applyUiZoom(this.uiZoom);
  }

  // ---- console ----

  setTab(tab: MainTab) {
    if (tab === this.tab) return;
    this.errorsSeen = this.logStats.errors;
    const wasConsole = this.tab === 'console';
    const wasDecks = this.tab === 'decks';
    // The timeline's selection belongs to the sequence or the pattern shown.
    if (tab === 'patterns' || this.tab === 'patterns') this.clearSelection();
    this.tab = tab;
    if (tab === 'console') this.send({ cmd: 'log_subscribe' });
    else if (wasConsole) this.send({ cmd: 'log_unsubscribe' });
    if (tab === 'decks') this.send({ cmd: 'decks_subscribe' });
    else if (wasDecks) this.send({ cmd: 'decks_unsubscribe' });
  }

  /** New errors since the Console tab was last visible (badge on the tab). */
  get newErrors(): number {
    return this.tab === 'console' ? 0 : Math.max(0, this.logStats.errors - this.errorsSeen);
  }

  private addLogs(records: LogRecord[]) {
    const last = this.logs.length ? this.logs[this.logs.length - 1].seq : -1;
    const fresh = records.filter((r) => r.seq > last); // the snapshot may overlap the first batch
    if (!fresh.length) return;
    const errors = fresh.filter((r) => r.level === 'ERROR').length;
    if (errors) this.logStats = { ...this.logStats, errors: this.logStats.errors + errors };
    this.logs = [...this.logs, ...fresh].slice(-LOG_LIMIT);
  }

  // ---- derived ----

  get decks(): DeckView[] {
    return this.structure?.decks ?? [];
  }

  get patterns(): PatternView[] {
    return this.structure?.patterns?.patterns ?? [];
  }

  /** The pattern shown in the Patterns tab: the chosen one, else the one that plays, else the first. */
  get shownPattern(): PatternView | null {
    const all = this.patterns;
    return (
      all.find((p) => p.view.sequence.id === this.selectedPattern) ??
      all.find((p) => this.run(p.view.sequence.id)) ??
      all[0] ??
      null
    );
  }

  /** 0-based bank of a layer. */
  bank(layer: string): number {
    return this.structure?.patterns?.banks[layer] ?? 0;
  }

  /** A pad (SPEC §20): shows the pattern and plays it from the next bar; a waiting one is cancelled. */
  tapPattern(id: Uuid) {
    this.showPattern(id);
    this.pattern({ do: 'start', id });
  }

  showPattern(id: Uuid) {
    if (this.shownPattern?.view.sequence.id !== id) this.clearSelection();
    this.selectedPattern = id;
  }

  clearSelection() {
    this.selectedStep = null;
    this.selectedRange = null;
    this.selectedLane = null;
    this.selectedSection = null;
    this.relinking = false;
  }

  get viewDeck(): DeckView | null {
    // Patterns play on the live deck.
    if (this.tab === 'patterns') return this.decks.find((d) => d.live) ?? null;
    const key = this.viewDeckKey;
    return (
      (key !== null ? this.decks.find((d) => deckKey(d) === key) : undefined) ??
      this.decks.find((d) => d.live) ??
      this.decks[0] ??
      null
    );
  }

  /** The selected steps: the Shift+click run, else the selected step alone (`from` ≤ `to`). */
  get stepSelection(): { lane: number; from: number; to: number } | null {
    const s = this.selectedStep;
    if (!s) return null;
    const r = this.selectedRange;
    if (r && r.lane === s.lane && r.anchor === s.index) {
      return { lane: s.lane, from: Math.min(r.anchor, r.to), to: Math.max(r.anchor, r.to) };
    }
    return { lane: s.lane, from: s.index, to: s.index };
  }

  /** Ctrl+C: copies the selected steps. */
  copySteps(view: SequenceView): boolean {
    const sel = this.stepSelection;
    const steps = sel && view.sequence.lanes[sel.lane]?.steps.slice(sel.from, sel.to + 1);
    if (!steps?.length) return false;
    this.stepClipboard = structuredClone($state.snapshot(steps)) as Step[];
    return true;
  }

  /** Ctrl+V: adds the copied steps at the end of the selected step's lane (or the selected lane) and selects them;
   *  in a pattern after the selected steps, since its end is fixed (SPEC §20). */
  pasteSteps(view: SequenceView): boolean {
    const lane = this.selectedStep?.lane ?? this.selectedLane;
    const steps = this.stepClipboard;
    const target = lane == null ? undefined : view.sequence.lanes[lane];
    if (lane == null || !target || !steps?.length) return false;
    const sel = this.stepSelection;
    const index = this.tab === 'patterns' && sel ? sel.to + 1 : target.steps.length;
    this.edit({ op: 'insert_steps', seq: view.sequence.id, lane, index, steps });
    this.selectedStep = { lane, index };
    this.selectedRange = { lane, anchor: index, to: index + steps.length - 1 };
    this.selectedSection = null;
    return true;
  }

  get selected(): SequenceView | null {
    if (this.tab === 'patterns') return this.shownPattern?.view ?? null;
    const deck = this.viewDeck;
    if (!deck) return null;
    return deck.sequences.find((s) => s.sequence.id === this.selectedSeq) ?? null;
  }

  run(seq: Uuid | null | undefined): RunView | null {
    if (!seq) return null;
    return this.runtime?.running.find((r) => r.seq === seq) ?? null;
  }

  /** The start of `seq` waiting for its beat or bar (SPEC §3.2). */
  pendingStart(seq: Uuid | null | undefined): PendingView | null {
    if (!seq) return null;
    return this.runtime?.pending?.find((p) => p.seq === seq) ?? null;
  }

  /** Clip of the deck being viewed, by id. */
  clip(id: number | null | undefined): ClipView | null {
    if (id == null) return null;
    for (const l of this.viewDeck?.layers ?? []) {
      const c = l.clips.find((c) => c.id === id);
      if (c) return c;
    }
    return null;
  }

  thumbUrl(c: ClipView | null): string | null {
    return c?.thumb ? `/thumbs/clip/${c.id}.png?v=${encodeURIComponent(c.thumb)}` : null;
  }

  /** Layers a lane may target in the viewed deck (not the SEQ layer, unique names). */
  get laneLayers() {
    return (this.viewDeck?.layers ?? []).filter((l) => !l.is_seq_layer);
  }

  // ---- actions ----

  /**
   * ▶ on a card or Space: start, or stop when running. A start waiting for its beat or bar starts at once
   * (the engine does that for a second start). Switching decks asks first.
   */
  toggle(view: SequenceView, deck: DeckView) {
    const id = view.sequence.id;
    if (this.run(id)) {
      this.send({ cmd: 'stop', seq: id });
      return;
    }
    const running = this.runtime?.running ?? [];
    if (!deck.live && running.length > 0) {
      this.confirmSwitch = { seq: id, name: view.sequence.name, deck: deck.name, running: running.map((r) => r.name) };
      return;
    }
    this.send({ cmd: 'start', seq: id });
  }

  /** Shift+▶ / Shift+Space / "Cue at…": cue a sequence of the live deck (SPEC §3.3). */
  cue(view: SequenceView, deck: DeckView, at: CueAt = { at: 'start_mode' }) {
    if (!deck.live) return; // a cue never switches decks
    this.send({ cmd: 'cue', seq: view.sequence.id, ...at });
  }

  /**
   * `M` (SPEC §9.3): a section at the playhead while the sequence runs, else at the selected step's start.
   * Named `Section N` with the first free N.
   */
  addSectionHere(view: SequenceView) {
    const run = this.run(view.sequence.id);
    let at: number | null = null;
    if (run) {
      at = Math.floor(run.pos / TICKS_PER_SIXTEENTH);
    } else if (this.selectedStep) {
      const { lane, index } = this.selectedStep;
      at = view.sequence.lanes[lane]?.steps.slice(0, index).reduce((a, s) => a + s.length, 0) ?? null;
    }
    if (at == null) return;
    this.addSection(view, at);
  }

  addSection(view: SequenceView, at: number) {
    const taken = new Set((view.sequence.sections ?? []).map((s) => s.name));
    let n = (view.sequence.sections?.length ?? 0) + 1;
    while (taken.has(`Section ${n}`)) n++;
    this.edit({ op: 'add_section', seq: view.sequence.id, at, name: `Section ${n}` });
  }

  /** Cancels a waiting start: the cue, or a plain start of `seq`. */
  cancelWaiting(p: PendingView) {
    this.send(p.cue ? { cmd: 'cancel_cue' } : { cmd: 'stop', seq: p.seq });
  }

  uniqueName(deck: DeckView, base: string): string {
    const taken = new Set(deck.sequences.map((s) => s.sequence.name));
    if (!taken.has(base)) return base;
    for (let i = 2; ; i++) if (!taken.has(`${base} ${i}`)) return `${base} ${i}`;
  }

  /** First eligible layer not used by the given lanes. */
  freeLayer(used: string[]): string | null {
    const names = this.laneLayers.filter((l) => !l.ambiguous).map((l) => l.name);
    return names.find((n) => !used.includes(n)) ?? null;
  }

  newSequence() {
    const deck = this.viewDeck;
    if (!deck) return;
    const id = uuid();
    this.edit({
      op: 'create_sequence',
      deck: deck.name,
      id,
      name: this.uniqueName(deck, 'New sequence'),
      layer: this.freeLayer([]) ?? 'Layer',
    });
    this.selectedSeq = id;
    this.selectedStep = null;
  }

  /** Moves a lane to position `to`; the selected step and lane stay with their lane. */
  moveLane(seq: Uuid, from: number, to: number) {
    if (from === to) return;
    this.edit({ op: 'move_lane', seq, from, to });
    // Where lane `i` ends up: the moved one at `to`, the ones between shift by one.
    const swap = (i: number) =>
      i === from ? to : from < to && i > from && i <= to ? i - 1 : to < from && i >= to && i < from ? i + 1 : i;
    const r = this.selectedRange;
    if (r) this.selectedRange = { ...r, lane: swap(r.lane) };
    const sel = this.selectedStep;
    if (sel) this.selectedStep = { lane: swap(sel.lane), index: sel.index };
    if (this.selectedLane != null) this.selectedLane = swap(this.selectedLane);
  }

  clipRef(c: ClipView): ClipRef {
    const r: ClipRef = { id: c.id };
    if (c.name) r.name = c.name;
    if (c.file) r.file = c.file;
    return r;
  }
}

export const app = new AppState();

/** A step plays nothing of its own: a rest in either lane mode. */
export function isRest(step: Step): boolean {
  return !step.clip && step.column == null;
}

export function isSlotLane(lane: Lane): boolean {
  return lane.mode === 'slot';
}

/**
 * Layer label as Resolume shows it. Unnamed layers all report the raw name "Layer #" through the
 * API; Resolume displays the "#" as the layer number. Lanes cannot target them (SPEC §4.4).
 */
export function layerLabel(l: { name: string; index: number; ambiguous: boolean }): string {
  if (l.name.includes('#')) return `${l.name.replace('#', String(l.index))} · unnamed, rename in Resolume to use it`;
  if (l.ambiguous) return `${l.name} · name used twice, rename in Resolume`;
  return l.name;
}

/** `starts in 3 beats`, `starts in 2 bars` for waits of more than a bar (SPEC §3.2). */
export function startsIn(waitTicks: number): string {
  const beats = Math.ceil(waitTicks / 24);
  if (beats <= 4) return `starts in ${beats} ${beats === 1 ? 'beat' : 'beats'}`;
  const bars = Math.ceil(waitTicks / 96);
  return `starts in ${bars} bars`;
}

/** Step badge for a pass condition (SPEC §9.3): `1st`, `!1st`, `last`, `!last`, `2:4`. */
export function whenLabel(w: When): string {
  switch (w.is) {
    case 'first':
      return '1st';
    case 'not_first':
      return '!1st';
    case 'last':
      return 'last';
    case 'not_last':
      return '!last';
    case 'cycle':
      return `${w.pass}:${w.of}`;
  }
}

/** Why a condition is odd with this repeat setting (no last pass with ∞), or `null`. */
export function whenWarning(w: When | undefined, repeat: Repeat): string | null {
  if (!w || repeat.mode !== 'infinite') return null;
  if (w.is === 'last') return 'Never plays: with repeat ∞ there is no last pass';
  if (w.is === 'not_last') return 'Always plays: with repeat ∞ there is no last pass';
  return null;
}

/** `CUED · in 2 bars`, `CUED · at end of pass`, or `starts in 3 beats` for a plain waiting start. */
export function waitLabel(p: PendingView): string {
  if (!p.cue) return startsIn(p.wait_ticks);
  if (p.end_of_pass) return 'CUED · at end of pass';
  return `CUED · ${startsIn(p.wait_ticks).replace('starts ', '')}`;
}

/** Start modes in the editor header (SPEC §9.3): now, beat, bar, 2 · 4 · 8 · 16 bars. */
export const START_MODES: { label: string; title: string; start: Start }[] = [
  { label: 'now', title: 'Start on the tick ▶ is pressed', start: { mode: 'immediate' } },
  { label: 'beat', title: 'Start on the next beat', start: { mode: 'beat' } },
  { label: 'bar', title: 'Start on the next bar', start: { mode: 'bar', bars: 1 } },
  ...[2, 4, 8, 16].map((bars) => ({
    label: String(bars),
    title: `Start on the next bar that is a multiple of ${bars} bars`,
    start: { mode: 'bar' as const, bars },
  })),
];

export function sameStart(a: Start, b: Start): boolean {
  return a.mode === b.mode && (a.mode !== 'bar' || b.mode !== 'bar' || a.bars === b.bars);
}

/** Length in sixteenths as whole bars, else eighths, else sixteenths: `2 bars`, `3/8`, `5/16`. */
export function formatLength(sixteenths: number): string {
  const bars = sixteenths / SIXTEENTHS_PER_BAR;
  if (sixteenths % SIXTEENTHS_PER_BAR === 0) return `${bars} ${bars === 1 ? 'bar' : 'bars'}`;
  if (sixteenths % 2 === 0) return `${sixteenths / 2}/8`;
  return `${sixteenths}/16`;
}

export function repeatLabel(r: SequenceView['sequence']['repeat']): string {
  return r.mode === 'once' ? 'once' : r.mode === 'infinite' ? '∞' : `×${r.count}`;
}
