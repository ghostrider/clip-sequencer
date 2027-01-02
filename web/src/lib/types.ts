// Mirrors crates/seq-app/src/engine/view.rs and the seq-core model (serde JSON shapes).
import type { CustomTheme } from './themes';

export type Uuid = string;

export interface ClipRef {
  id?: number;
  name?: string;
  file?: string;
}

/** Format v4 (SPEC §6): how a clip comes in; `length` in sixteenths (0 = cut), `blend` a Resolume blend mode. */
export interface Transition {
  length: number;
  blend?: string;
}

/** Format v4: on which passes a step plays. */
export type When =
  | { is: 'first' }
  | { is: 'not_first' }
  | { is: 'last' }
  | { is: 'not_last' }
  | { is: 'cycle'; pass: number; of: number };

export type Pick = 'random' | 'cycle';

/** One more option of a step: a clip in clip lanes, a column in slot lanes, `null` a rest. */
export type Choice = ClipRef | number | null;

/**
 * Clip lanes use `clip`, slot lanes `column` (1-based, SPEC §4.5); `null` is a rest. The format v4 fields are
 * optional; `choices` (1–3) are options 2…, `pick` only with `choices` (absent = random).
 */
export interface Step {
  clip?: ClipRef | null;
  column?: number | null;
  length: number;
  when?: When;
  choices?: Choice[];
  pick?: Pick;
  transition?: Transition;
  /** Tied to the step before: continues its clip if it still plays (SPEC §6). */
  tie?: boolean;
  /** Format v5 (SPEC §20): opacity curve of the step's clip, `[at, value]` 0–1; absent = none. */
  opacity?: CurvePoint[];
}

export type LaneMode = 'clip' | 'slot';

export type LaneEnd = 'loop_to_end' | 'hold' | 'clear';
export type AfterLastPass = 'clear' | 'hold';
export type Repeat = { mode: 'once' } | { mode: 'count'; count: number } | { mode: 'infinite' };

export interface Lane {
  layer: string;
  /** Omitted for clip lanes. */
  mode?: LaneMode;
  end: LaneEnd;
  /** Format v4: default transition of the lane's steps. */
  transition?: Transition;
  steps: Step[];
}

/** `[at, value]`: place in the step (0 = start, 1 = end) and opacity there, both 0–1. */
export type CurvePoint = [number, number];

/** Format v4 (SPEC §3.2): when a started sequence begins. `bars` ∈ 1, 2, 4, 8, 16. */
export type Start = { mode: 'immediate' } | { mode: 'beat' } | { mode: 'bar'; bars: number };

/** Format v4: a named marker, `at` in sixteenths from the start. */
export interface Section {
  at: number;
  name: string;
}

export interface Sequence {
  id: Uuid;
  name: string;
  start: Start;
  repeat: Repeat;
  after_last_pass: AfterLastPass;
  /** Sorted by `at`; omitted when empty. */
  sections?: Section[];
  lanes: Lane[];
}

export interface Methods {
  id: boolean | null;
  name: boolean | null;
  file: boolean | null;
}

export interface StepResolution {
  /** Slot steps: `slot` (the slot holds `clip_id`) or `empty` (plays as a rest). */
  state: 'rest' | 'ok' | 'unresolved' | 'slot' | 'empty';
  clip_id: number | null;
  by: 'id' | 'name' | 'file' | 'slot' | null;
  ambiguous: boolean;
  other_layer: boolean;
  methods: Methods;
}

export interface LaneResolution {
  layer: 'ok' | 'missing' | 'ambiguous' | 'seq_layer';
  steps: StepResolution[];
  /** Per step, its `choices` (options 2…) resolved one by one; empty without choices. */
  choices: StepResolution[][];
}

export interface ResolutionView {
  complete: boolean;
  lanes: LaneResolution[];
}

export interface SequenceView {
  sequence: Sequence;
  /** Length of one pass in sixteenths. */
  pass_sixteenths: number;
  binding: { column: number; clip_id: number } | null;
  resolution: ResolutionView | null;
  mosaic_key: string;
}

export interface ClipView {
  id: number;
  column: number;
  name: string;
  file: string | null;
  thumb: string | null;
  /** Follows its layer's transition; false: it uses its own (SPEC §7.7). */
  layer_determined: boolean;
}

export interface LayerView {
  id: number;
  index: number;
  name: string;
  ambiguous: boolean;
  is_seq_layer: boolean;
  clips: ClipView[];
  /** The layer's transition blend modes; empty if unknown (SPEC §7.7). */
  blend_options: string[];
}

export interface DeckView {
  name: string;
  index: number | null;
  live: boolean;
  orphaned: boolean;
  /** Several Resolume decks have this name; they share one set of sequences. */
  ambiguous: boolean;
  clips_source: 'live' | 'cached' | 'none';
  layers: LayerView[];
  /** Columns in the deck's clip data (0 without clip data). */
  columns: number;
  sequences: SequenceView[];
  unmatched_seq_clips: string[];
  /** What "Sync SEQ layer" would do (SPEC §7.6); only for the live deck. */
  seq_sync: SeqSyncPlan | null;
}

/** seq-core/src/seq_sync.rs */
export interface SeqSyncPlan {
  layer: { state: 'exists'; index: number } | { state: 'missing' } | { state: 'ambiguous'; count: number };
  /** Sequence names without a § clip. */
  add: string[];
  /** § clips without a sequence; playing ones are never cleared. */
  orphans: { name: string; clip_id: number; column: number; connected: boolean }[];
  /** [column, clip id] of empty slots on the SEQ layer. */
  empty_slots: [number, number][];
}

export interface StructureState {
  composition: string | null;
  live_deck: string | null;
  decks: DeckView[];
  model_error: string | null;
  can_undo: boolean;
  can_redo: boolean;
  seq_layer: string;
  seq_prefix: string;
  /** Resolume's LUT effects: composition, layers, live deck's clips (SPEC §14). */
  lut_effects: LutEffect[];
  /** Patterns (SPEC §20). */
  patterns: PatternsView;
}

/** Patterns: rhythms with the placeholders A–D (columns 1–4 of a layer's bank) over several layers. */
export interface PatternsView {
  patterns: PatternView[];
  /** 0-based bank per layer name; missing = 0. */
  banks: Record<string, number>;
  bank_count: number;
  can_undo: boolean;
  can_redo: boolean;
  error: string | null;
  /** SPEC §20.1: the PAT layer of `¶` clips, its prefix, its sync plan (null without a composition). */
  layer: string;
  prefix: string;
  sync: SeqSyncPlan | null;
  /** Names of the patterns that have a `¶` clip. */
  clips: string[];
}

export interface PatternView {
  bars: number;
  view: SequenceView;
}

export type PatternDo =
  | { do: 'start'; id: Uuid }
  | { do: 'stop' }
  | { do: 'new'; id: Uuid; name: string; layer: string }
  | { do: 'duplicate'; id: Uuid; new: Uuid }
  | { do: 'delete'; id: Uuid }
  | { do: 'move'; id: Uuid; to: number }
  | { do: 'set_bars'; id: Uuid; bars: number }
  | { do: 'add_lane'; id: Uuid; layer: string }
  | { do: 'set_bank'; layer: string; bank: number }
  | { do: 'set_banks'; banks: Record<string, number> }
  | { do: 'edit'; op: EditOp }
  | { do: 'to_sequence'; id: Uuid; new: Uuid }
  | { do: 'starter_set'; layers: string[] }
  | { do: 'undo' }
  | { do: 'redo' };

// ---- LUTs (SPEC §14; crates/lut-core, crates/seq-app/src/luts.rs) ----

/** A colour wheel value: master plus R, G, B (lift adds them, gamma and gain multiply). */
export interface Wheel {
  master: number;
  r: number;
  g: number;
  b: number;
}

/** lut-core Grade: every default changes nothing. */
export interface Grade {
  exposure: number;
  temperature: number;
  tint: number;
  lift: Wheel;
  gamma: Wheel;
  gain: Wheel;
  contrast: number;
  saturation: number;
}

/** Control points [x, y] in 0..1, joined by a monotone spline. */
export interface Curve {
  points: [number, number][];
}

export interface Curves {
  master: Curve;
  r: Curve;
  g: Curve;
  b: Curve;
}

export interface LutView {
  name: string;
  /** Bumped on every change (the preview fetches the table then). */
  rev: number;
  grade: Grade;
  curves: Curves;
  /** An imported table is the base under the controls. */
  has_base: boolean;
  /** Full path of the .cube file. */
  path: string;
}

/** `luts` message. */
export interface LutsView {
  /** Folder of the .cube files. */
  dir: string;
  luts: LutView[];
}

export type LutPlace =
  | { kind: 'composition' }
  | { kind: 'layer'; layer: number; name: string }
  | { kind: 'clip'; layer: number; column: number; name: string };

/** One of Resolume's own LUT effects. */
export interface LutEffect {
  effect_id: number;
  /** The `LUT 3D` file parameter (set to point the effect at a file). */
  file_param: number;
  /** Full path of its .cube file; empty if none. */
  path: string;
  place: LutPlace;
}

export interface RunLaneView {
  state: 'idle' | 'playing' | 'yielded' | 'resume_pending' | 'taken_over';
  /** Mute and solo (SPEC §7.8); `silent`: sends nothing now (muted, or another lane is soloed). */
  mute: boolean;
  solo: boolean;
  silent: boolean;
  /** Option the current step played (0 = its own); `null` when its pass condition kept it silent. */
  option: number | null;
  step: number | null;
  not_confirmed: number[];
}

export interface RunView {
  seq: Uuid;
  name: string;
  deck: string | null;
  from_seq_clip: boolean;
  pass: number;
  passes: number | null;
  pos: number;
  pass_ticks: number;
  bar_beat: string;
  lanes: RunLaneView[];
  edited: boolean;
}

/** Where the clock comes from (SPEC §3, §3.1). */
export type ClockSource = 'midi' | 'resolume' | 'decks' | 'link';

export interface ClockView {
  source: ClockSource;
  /** The MIDI port (kept while the source is Resolume). */
  port: string | null;
  /** MIDI: the port is open. Resolume: connected and a tempo controller is known. */
  connected: boolean;
  running: boolean;
  bpm: number | null;
  /** Resolume source: `Play`, `Pause` or `Stop`. */
  transport: string | null;
  /** Resolume source: in phase with Resolume's beat since the last Resync. */
  synced: boolean;
  /** The bar phase for quantized starts comes from a MIDI Start or Resync (SPEC §3.2). */
  bar_synced: boolean;
  /** Beat within 4 bars, 1..16 (beat indicator); null while the clock stands. */
  beat: number | null;
}

/** A start waiting for its beat or bar (SPEC §3.2). */
export interface PendingView {
  seq: Uuid;
  name: string;
  from_seq_clip: boolean;
  /** The start mode boundary it waits for; `null` when a cue waits for `end_of_pass`. */
  mode: Start | null;
  /** A cue waiting for the end of the current pass of this running sequence (SPEC §3.3). */
  end_of_pass: Uuid | null;
  /** A cue: what plays stops when it starts. */
  cue: boolean;
  /** Ticks until it starts (24 per beat). */
  wait_ticks: number;
}

/** Cue points (SPEC §3.3). */
export type CueAt = { at: 'start_mode' } | { at: 'bars_8' } | { at: 'bars_16' } | { at: 'end_of_pass'; of: Uuid };

export interface RuntimeState {
  clock: ClockView;
  ws: boolean;
  ws_synced: boolean;
  rest: boolean;
  osc: boolean;
  /** Triggers sent but not confirmed several times in a row: Resolume's OSC input is probably off. */
  osc_unanswered: boolean;
  running: RunView[];
  /** Starts waiting for their boundary, in the order they were made. */
  pending: PendingView[];
  switching: { seq: Uuid; deck: string } | null;
  last_osc: { addr: string; send_us: number } | null;
  last_confirm: string | null;
  confirmations: number;
  notices: string[];
  saved: number;
  save_error: string | null;
  /** "Sync SEQ layer" is running (SPEC §7.6). */
  seq_sync_busy: boolean;
  /** The armed sequence (SPEC §7.9). */
  record?: RecordView | null;
}

// Edit operations (seq-core/src/edit.rs, tagged by "op").
export type EditOp =
  | { op: 'create_sequence'; deck: string; id: Uuid; name: string; layer: string }
  | { op: 'rename_sequence'; seq: Uuid; name: string }
  | { op: 'duplicate_sequence'; seq: Uuid; id: Uuid; name: string }
  | { op: 'delete_sequence'; seq: Uuid }
  | { op: 'move_sequence'; seq: Uuid; deck: string }
  | { op: 'set_repeat'; seq: Uuid; repeat: Repeat }
  | { op: 'set_after_last_pass'; seq: Uuid; value: AfterLastPass }
  | { op: 'add_lane'; seq: Uuid; layer: string }
  | { op: 'remove_lane'; seq: Uuid; lane: number }
  | { op: 'move_lane'; seq: Uuid; from: number; to: number }
  | { op: 'set_lane_layer'; seq: Uuid; lane: number; layer: string }
  | { op: 'set_lane_end'; seq: Uuid; lane: number; end: LaneEnd }
  | { op: 'set_lane_mode'; seq: Uuid; lane: number; mode: LaneMode }
  | { op: 'insert_step'; seq: Uuid; lane: number; index: number; step: Step }
  | { op: 'insert_steps'; seq: Uuid; lane: number; index: number; steps: Step[] }
  | { op: 'remove_step'; seq: Uuid; lane: number; index: number }
  | { op: 'remove_steps'; seq: Uuid; lane: number; index: number; count: number }
  | { op: 'set_step_length'; seq: Uuid; lane: number; index: number; length: number }
  | { op: 'move_step'; seq: Uuid; lane: number; from: number; to: number }
  | { op: 'set_step_clip'; seq: Uuid; lane: number; index: number; clip: ClipRef | null }
  | { op: 'set_step_column'; seq: Uuid; lane: number; index: number; column: number | null }
  // Format v4. Option positions: 0 = the step's own clip/column, 1… = its choices.
  | { op: 'set_start'; seq: Uuid; start: Start }
  | { op: 'set_lane_transition'; seq: Uuid; lane: number; transition: Transition | null }
  | { op: 'set_step_opacity'; seq: Uuid; lane: number; index: number; points: CurvePoint[] }
  | { op: 'set_step_transition'; seq: Uuid; lane: number; index: number; transition: Transition | null }
  | { op: 'set_step_tie'; seq: Uuid; lane: number; index: number; tie: boolean }
  | { op: 'move_step_start'; seq: Uuid; lane: number; index: number; by: number }
  | { op: 'set_step_when'; seq: Uuid; lane: number; index: number; when: When | null }
  | { op: 'add_choice'; seq: Uuid; lane: number; index: number; choice: Choice }
  | { op: 'remove_choice'; seq: Uuid; lane: number; index: number; option: number }
  | { op: 'move_choice'; seq: Uuid; lane: number; index: number; from: number; to: number }
  | { op: 'set_choice'; seq: Uuid; lane: number; index: number; option: number; choice: Choice }
  | { op: 'set_pick'; seq: Uuid; lane: number; index: number; pick: Pick | null }
  | { op: 'add_section'; seq: Uuid; at: number; name: string }
  | { op: 'move_section'; seq: Uuid; section: number; at: number }
  | { op: 'rename_section'; seq: Uuid; section: number; name: string }
  | { op: 'delete_section'; seq: Uuid; section: number };

export type Command =
  | { cmd: 'start'; seq: Uuid }
  | ({ cmd: 'cue'; seq: Uuid } & CueAt)
  | { cmd: 'cancel_cue' }
  | ({ cmd: 'pattern' } & PatternDo)
  | { cmd: 'set_guide_lines'; every: number | null }
  | { cmd: 'set_debug_log'; on: boolean }
  | { cmd: 'set_remote_ui'; on: boolean }
  | { cmd: 'set_record_options'; quantize: number; latency_ms: number }
  | { cmd: 'set_record_scope'; scope: RecordScope }
  | { cmd: 'check_update' }
  | { cmd: 'update_answer'; skip: boolean }
  | { cmd: 'install_update' }
  | { cmd: 'set_update_check'; on: boolean }
  | { cmd: 'set_armed'; seq: Uuid | null; bars?: number }
  | { cmd: 'set_lane_mute'; seq: Uuid; lane: number; on: boolean }
  | { cmd: 'set_lane_solo'; seq: Uuid; lane: number; on: boolean }
  | { cmd: 'stop'; seq: Uuid }
  | { cmd: 'stop_all' }
  | { cmd: 'resume_lane'; seq: Uuid; lane: number }
  | { cmd: 'edit'; op: EditOp }
  | { cmd: 'undo' }
  | { cmd: 'redo' }
  | { cmd: 'reload_composition' }
  | { cmd: 'save_now' }
  | { cmd: 'sync_seq_layer'; remove_orphans: boolean }
  | { cmd: 'sync_pat_layer'; remove_orphans: boolean }
  | { cmd: 'push_thumbnail'; seq: Uuid }
  | { cmd: 'shell'; action: ShellAction }
  | { cmd: 'log_subscribe' }
  | { cmd: 'log_unsubscribe' }
  | { cmd: 'set_midi_port'; port: string | null }
  | { cmd: 'set_clock_source'; source: ClockSource }
  | { cmd: 'set_theme'; id: string | null }
  | { cmd: 'save_theme'; theme: CustomTheme; select: boolean }
  | { cmd: 'delete_theme'; id: string }
  | { cmd: 'lut_create'; name: string; from?: string | null }
  | { cmd: 'lut_rename'; from: string; to: string }
  | { cmd: 'lut_delete'; name: string }
  | { cmd: 'lut_update'; name: string; grade: Grade; curves: Curves }
  | { cmd: 'lut_clear_base'; name: string }
  | { cmd: 'lut_apply'; name: string; file_param: number }
  | { cmd: 'decks_subscribe' }
  | { cmd: 'decks_unsubscribe' }
  | { cmd: 'set_deck_source'; source: DeckSource }
  | { cmd: 'decks_connect' }
  | { cmd: 'decks_disconnect' }
  | { cmd: 'set_prolink_player'; player: number }
  | { cmd: 'set_prolink_layout'; layout: string }
  | { cmd: 'set_prolink_bridge'; bridge: boolean }
  | { cmd: 'set_clock_deck'; deck: number | null }
  | { cmd: 'set_clock_shift'; source: ClockSource; ms: number }
  | { cmd: 'set_clock_outputs'; outputs: ClockOutputs }
  | { cmd: 'clock_resync' }
  | { cmd: 'deck_shift'; deck: number; shift: number }
  | { cmd: 'import_deck_shifts'; shifts: Record<string, number> }
  | { cmd: 'library_import'; folder: string }
  | { cmd: 'library_save'; entry: LibraryEntry }
  | { cmd: 'library_delete'; id: Uuid }
  | { cmd: 'library_link'; id: Uuid; deck: number }
  | { cmd: 'library_unlink'; id: Uuid; deck: number }
  | { cmd: 'library_offset'; deck: number; offset: number }
  | { cmd: 'library_analyse'; id: Uuid; bpm?: number }
  | { cmd: 'library_add_file'; path: string; bpm?: number }
  | { cmd: 'vlib_add_folder'; path: string }
  | { cmd: 'vlib_pick_folder' }
  | { cmd: 'vlib_remove_folder'; id: number }
  | { cmd: 'vlib_scan' }
  | { cmd: 'vlib_stop' }
  | { cmd: 'vlib_retry_failed' }
  | { cmd: 'vlib_purge_missing' }
  | { cmd: 'vlib_tag'; ids: number[]; add?: string[]; remove?: string[] }
  | { cmd: 'vlib_set'; ids: number[]; status?: 'draft' | 'done'; rating?: number; notes?: string }
  | { cmd: 'vlib_tag_rename'; from: string; to: string }
  | { cmd: 'vlib_tag_delete'; tag: string }
  | { cmd: 'vlib_reveal'; id: number }
  | { cmd: 'vlib_drag'; ids: number[] }
  | { cmd: 'vlib_set_ffmpeg'; path: string | null }
  | { cmd: 'vlib_set_shots'; count: number }
  | { cmd: 'vlib_reindex' }
  | { cmd: 'vlib_apply_name_tags'; choices: { tag: string; chosen: boolean }[] }
  | { cmd: 'vlib_make_loop'; ids: number[]; overlap: number }
  | { cmd: 'vlib_loop_cancel' };

// ---- Video Library (SPEC §19) ----

export interface VlibFolder { id: number; path: string; clips: number; found: boolean }
export interface VlibScan {
  running: boolean;
  phase: 'idle' | 'walk' | 'thumbs' | 'stopping';
  done: number;
  total: number;
  current?: string;
  last?: string;
}
/** The `vlib` message: folders, scan, ffmpeg; `rev` changes when the clip list does. */
export interface VlibView {
  folders: VlibFolder[];
  scan: VlibScan;
  ffmpeg: { path: string | null; configured: string | null; error: string | null };
  rev: number;
  clips: number;
  missing: number;
  failed: number;
  pending: number;
  /** Screenshots per clip wanted (Preferences); a clip has its own `shots` until its new ones are made. */
  shots: number;
  /** Make loop (SPEC §19.2): the job that runs or ran last. */
  looping: LoopJob;
  error?: string;
}
export interface LoopJob {
  running: boolean;
  done: number;
  total: number;
  current?: string;
  frames: number;
  frames_total: number;
  results: { id: number; name: string; new_id?: number; new_name?: string; error?: string }[];
}
/** `GET /api/vlib/loop-check` (SPEC §19.2). */
export interface LoopCheck {
  id: number;
  name: string;
  frames: number;
  num: number;
  den: number;
  audio: boolean;
  alpha: boolean;
  variable: boolean;
  loops_already: boolean;
  error?: string;
}
/** One clip (`GET /api/vlib/clips`). */
/** `GET /api/vlib/name-tags` (SPEC §19.1): a tag the file and folder names suggest. */
export type NameTagKind = 'source' | 'artist' | 'pack' | 'word';
export interface NameTag {
  tag: string;
  kind: NameTagKind;
  clips: number;
  chosen: boolean;
  /** Not reviewed yet: `chosen` is the default. */
  new: boolean;
}

export interface VlibClip {
  id: number;
  root: number | null;
  /** Folder relative to the root, `/` between names; `''` = the root. */
  dir: string;
  name: string;
  path: string;
  size: number;
  duration: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  codec: string | null;
  alpha: boolean;
  /** 0 waiting, 1 done, 2 failed. */
  thumbs: 0 | 1 | 2;
  /** Screenshots it has (once `thumbs` is 1). */
  shots: number;
  v: number;
  error?: string;
  missing: boolean;
  status: 'draft' | 'done';
  rating: number;
  notes?: string;
  tags: string[];
  /** Which of `tags` are automatic. */
  auto?: string[];
}

// ---- Decks tab (deck-link crate) ----

/** The DJ system the Decks tab follows. */
export type DeckSource = 'off' | 'stagelinq' | 'tcnet' | 'prolink';

/** `decks` message: the source, its connection and what is on each deck. */
export interface DecksView {
  /** The DJ system chosen; it runs only while `active` (Connect pressed). */
  source: DeckSource;
  active: boolean;
  /** Pioneer: the player number the app announces as on Pro DJ Link (1..15). */
  prolinkPlayer: number;
  /** Diagnostics: our keep-alive's bytes 0x21/0x35 (see LAYOUTS in DecksTab); not saved. */
  prolinkLayout?: string;
  /** Pioneer (Pro DJ Link): announcing as the PRO DJ LINK Bridge (default; the mixer then sends its faders). */
  prolinkBridge?: boolean;
  status: { connected: boolean; device?: string; message: string };
  decks: DeckState[];
  /** Which library entry each deck plays (keyed by deck number). */
  matches: Record<string, DeckMatch>;
  /** Bar lines moved by this many beats, per deck (absent: 0): bar beat = device beat − shift. */
  shifts: Record<string, number>;
}

/** Where the clock goes besides the sequencer, all at once if wanted (SPEC §18). */
export interface ClockOutputs {
  /** MIDI output ports. */
  midi: string[];
  /** Press Resolume's Resync when its 16-beat count is off. */
  resync: boolean;
}

/** `clock_out` message: the clock's outputs and the deck it runs on. */
export interface ClockOutView {
  state: {
    /** The deck the clock runs on; null: another source, or it stands still. */
    deck: number | null;
    /** The deck that leads; differs from `deck` until its next bar start. */
    next: number | null;
    why: 'manual' | 'master' | 'loudest' | 'playing' | null;
    running: boolean;
    bpm: number | null;
    beat: number | null;
    outputs: { port: string; open: boolean; is_input: boolean }[];
    /** Other Ableton Link peers; null: Link is not the source. */
    link_peers: number | null;
    /** The decks' news stopped (hung network): the clock runs on at the last tempo. */
    lost: boolean;
  };
  settings: { deck: number | null; shift_ms: Record<ClockSource, number>; outputs: ClockOutputs };
}

/** A deck's track is this library entry (SPEC §17). */
export interface DeckMatch {
  entry: Uuid;
  /** How it was found. */
  by: 'source' | 'file_name' | 'names';
  /** Entry beat = the deck's beat + this. */
  beat_offset: number;
}

// ---- Track library (SPEC §17) ----

export type SectionLabel = 'intro' | 'main' | 'groove' | 'break' | 'build' | 'outro';

export interface LibrarySection {
  /** Beats of the entry. */
  start: number;
  end: number;
  label: SectionLabel;
  /** Absent: a break has no kicks, everything else has. */
  kicks?: boolean;
  kick_pattern?: string;
}

export interface LibraryMarker {
  beat: number;
  label: string;
  /** #rrggbb */
  colour: string;
}

export type LibrarySource =
  | { kind: 'file'; path: string; hash?: string | null; beat_offset: number }
  | { kind: 'engine'; uri: string; beat_offset: number }
  | { kind: 'tcnet'; media?: string | null; track_id: number; beat_offset: number };

/** `entry.json` as the `library` message sends it (without the kick/snare overrides). */
export interface LibraryEntry {
  version: number;
  id: Uuid;
  title: string;
  artist: string;
  duration_s: number;
  grid: { bpm: number; beat0_s: number } | null;
  sources: LibrarySource[];
  /** null: the detected structure (`detected_sections`). */
  sections: LibrarySection[] | null;
  markers: LibraryMarker[];
  status: 'draft' | 'done';
  notes: string;
  detected_sections?: LibrarySection[];
  /** Bumped by every analysis while the app runs (`library` message only). */
  detected_rev?: number;
  /** The tagger's kick/snare overrides (seconds of the file); only in `/api/library/entry`, not in `library`. */
  lanes?: Record<string, unknown>;
}

/** `library` message. */
export interface LibraryView {
  dir: string;
  entries: LibraryEntry[];
}

export interface DeckState {
  /** 1-based */
  deck: number;
  loaded: boolean;
  playing: boolean;
  /** Key for /api/decks/track (null: nothing loaded). */
  trackKey: string | null;
  title: string;
  artist: string;
  lengthS: number;
  /** Current tempo on the deck (with pitch). */
  bpm: number;
}

/** `deck_positions` message (20 times a second while the Decks tab is open). */
export interface DeckPosition {
  deck: number;
  /** Playhead in track time. */
  seconds: number;
  bpm: number;
}

/** `deck_mixer` message (on change, only while the Decks tab is open). Values 0..1; maps are keyed by deck. */
export interface DeckMixer {
  /** 0 = fully left, 1 = fully right; absent: not reported. */
  crossfader?: number;
  /** Crossfader side per deck (-1 left, 1 right, 0 not on it); empty: not known (the crossfader doesn't count). */
  sides: Record<string, number>;
  /** Channel fader per deck (StageLinQ). */
  faders: Record<string, number>;
  /** How audible each deck is, as the device works it out (TCNet); empty: not reported. */
  onAir: Record<string, number>;
}

/** A whole-track waveform: `points` columns, `bands.length` values per column (0..255, interleaved). */
export interface Waveform {
  bands: string[];
  points: number;
  secondsPerPoint: number;
  values: number[];
  /** Single-band waveforms: a colour value per column (0..255). */
  tint?: number[];
}

/** /api/library/align: a library entry compared with a deck's track (SPEC §17). */
export interface AlignView {
  /** The same recording (score ≥ 0.6). */
  same: boolean;
  /** The entry's time = the deck track's time + this. */
  offset_s: number;
  score: number;
  margin: number;
  /** The deck source's beat offset that puts the entry's grid on the deck's; null without an entry grid. */
  beat_offset: number | null;
  /** How far the grids are apart beyond whole beats (−0.5..0.5). */
  beat_phase: number | null;
}

/** /api/decks/track: what the DJ device knows about a track. */
export interface TrackInfo {
  key: string;
  title: string;
  artist: string;
  lengthS: number;
  /** Analysed tempo (without pitch). */
  bpm: number;
  overview: Waveform | null;
  /** Finer waveform for the zoom view, if the device has one. */
  detail?: Waveform;
  /** Beat grid: constant tempo between neighbours; beat numbers as the device counts them. */
  grid: { markers: { seconds: number; beat: number }[] } | null;
}

/** In-app update (SPEC §15), `update` message. */
export interface Release {
  version: string;
  notes: string;
  page: string;
  zip_name: string;
  zip_url: string;
  zip_size: number;
  sums_url: string;
}

export type CheckResult =
  | { state: 'up_to_date'; current: string }
  | { state: 'available'; current: string; release: Release }
  | { state: 'error'; current: string; message: string };

export type UpdatePhase =
  | { state: 'downloading'; done: number; total: number }
  | { state: 'restarting' }
  | { state: 'failed'; message: string };

export interface UpdateView {
  current: string;
  checking: boolean;
  result: CheckResult | null;
  /** The start-up check found a version to offer: ask Download and install / Skip this version / Later. */
  ask: boolean;
  phase: UpdatePhase | null;
  /** Why this copy can't update itself (not a release folder, folder not writable). */
  blocked: string | null;
  startup_check: boolean;
  releases_page: string;
}

/** Theme settings from the app (`appearance` message, SPEC §9.7). */
export interface Appearance {
  /** Editor guide lines every 8, 16 or 32 bars, or `null` = off (SPEC §9.3). */
  guide_lines: number | null;
  /** Preferences → Log debug messages. */
  debug_log: boolean;
  /** Preferences → Remote: the UI answers other computers too (saved; applies at the next start). */
  remote_ui: boolean;
  /** Recording: quantize in sixteenths (1, 2, 4) and latency offset in ms (SPEC §7.9). */
  record_quantize: number;
  record_latency_ms: number;
  /** Selected theme id; `null` = the default. */
  theme: string | null;
  custom_themes: CustomTheme[];
}

/** Window actions for the desktop shell (ignored in a browser). */
export type ShellAction =
  | 'quit' | 'zoom_in' | 'zoom_out' | 'zoom_reset' | 'on_top' | 'not_on_top' | 'open_logs' | 'open_ffgl_dir' | 'open_data_dir' | 'open_manual' | 'open_issue';

/** One log record (Console tab, M12 E). */
export interface LogRecord {
  seq: number;
  ts: string;
  level: 'ERROR' | 'WARN' | 'INFO' | 'DEBUG' | 'TRACE';
  target: string;
  message: string;
}

export interface LogStats {
  errors: number;
  dropped: number;
}

/** `GET /api/version`. */
export interface VersionInfo {
  app: string;
  name: string;
  version: string;
  build: string;
  commit: string;
  /** UTC build time, ISO 8601. */
  build_date: string;
  /** Target triple, e.g. `x86_64-pc-windows-msvc`. */
  target: string;
  /** `Copyright (c) 2026 …` (same as LICENSE). */
  copyright: string;
  /** GitHub repository URL (Cargo `repository`). */
  repository: string;
  /** Project site URL (Cargo `homepage`); the manual is under `manual/`. */
  homepage: string;
  ui_port: number;
  desktop: boolean;
}

/** One third-party component in the notices (`THIRD_PARTY_LICENSES.json`, scripts/third-party-licenses.mjs). */
export interface NoticePackage {
  name: string;
  version: string;
  license: string;
  part: string;
  url: string;
  /** Indexes into `Notices.texts`. */
  texts: number[];
}

export interface Notices {
  /** Set when the notices were not generated for this build (dev builds). */
  placeholder?: boolean;
  note?: string;
  packages: NoticePackage[];
  texts: string[];
}

/** `GET /api/licenses`. */
export interface LicensesInfo {
  /** The project's MIT license text. */
  license: string;
  notices: Notices;
}

/** `FILEVERSION` of a plugin DLL. */
export interface DllVersion {
  major: number;
  minor: number;
  patch: number;
  build: number;
}

/** `GET /api/ffgl`: the bundled FFGL plugin vs. the one in Resolume's plugin folder (SPEC §12.1). */
export interface FfglStatus {
  plugin_name: string;
  bundled_path: string | null;
  bundled_version: DllVersion | null;
  dir: string | null;
  dir_is_default: boolean;
  dir_exists: boolean;
  dir_source: 'command_line' | 'saved' | 'default';
  installed: { version: DllVersion | null; ours: boolean } | null;
  action: 'install' | 'update' | 'reinstall' | 'downgrade' | null;
  resolume_running: boolean;
  can_detect_resolume: boolean;
}

/** Result of `POST /api/ffgl/install`, `/remove`, `/dir`. */
export interface FfglResult {
  ok: boolean;
  message?: string;
  error?: string;
  status: FfglStatus;
}

/** Recording from Resolume (SPEC §7.9). */
export interface RecordView {
  seq: Uuid;
  /** Its run goes and records; else armed, waiting for its start. */
  recording: boolean;
  pass: number;
  clicks: number;
  /** Where this pass's clicks landed (sixteenths). */
  take: { layer: string; at: number; rest: boolean }[];
  /** Layers with a clip held down (Piano). */
  held: string[];
  /** What is recorded: lanes off, new lanes, replace instead of punch in. */
  scope: RecordScope;
}

export interface RecordScope {
  off: string[];
  new_lanes: boolean;
  replace: boolean;
}
