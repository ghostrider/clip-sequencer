<script lang="ts">
  // Decks tab: what the DJ decks play (track, waveform, playhead, beat grid), from the app's deck source
  // (deck-link crate: StageLinQ for Denon, TCNet for Pioneer through PRO DJ LINK Bridge). Read-only towards the device;
  // tagging (sections, markers) writes to the track library.
  import { onDestroy, onMount, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import {
    WAVE_THEMES, beatAt, centreOf, drawOver, drawZoom, fmtTime, lengthOf, mix, newDeck, panTo, position, stripOf,
    takePosition, timeOfBeat, type DeckRt, type WaveThemeName,
  } from '../lib/deckdraw';
  import * as Tag from '../lib/decktag';
  import { autoSections, beatLevels } from '../lib/autophase';
  import * as Own from '../lib/ownwave';
  import type { AlignView, DeckMatch, DeckSource, DeckState, LibraryEntry, SectionLabel, TrackInfo } from '../lib/types';

  /** Bar shifts an older version kept here; the app has them now. */
  const OLD_SHIFT_KEY = 'seq.decks.shift';
  const WAVE_KEY = 'seq.decks.wave';
  const store = {
    get<T>(k: string, def: T): T {
      try {
        const v = localStorage.getItem(k);
        return v === null ? def : (JSON.parse(v) as T);
      } catch {
        return def;
      }
    },
    set(k: string, v: unknown) {
      try {
        localStorage.setItem(k, JSON.stringify(v));
      } catch {
        /* private mode: not remembered */
      }
    },
  };

  const SOURCES: { id: DeckSource; label: string }[] = [
    { id: 'stagelinq', label: 'Denon (StageLinQ)' },
    { id: 'prolink', label: 'Pro DJ Link direct' },
  ];

  let waveName = $state<WaveThemeName>(store.get<WaveThemeName>(WAVE_KEY, 'bright') === 'club' ? 'club' : 'bright');
  const T = $derived(WAVE_THEMES[waveName]);
  let legend = $state(false);
  /** Seconds shown left and right of the playhead. */
  let zoomS = 12;

  // Per deck: drawing state (not reactive) and the few reactive bits the panel shows.
  const rts = new Map<number, DeckRt>();
  type Els = { zoom?: HTMLCanvasElement; over?: HTMLCanvasElement; time?: HTMLElement; bar?: HTMLElement; bpm?: HTMLElement; pitch?: HTMLElement };
  /** The panel's canvases and number fields per deck (an entry appears on first use). */
  const els = new Proxy({} as Record<number, Els>, { get: (t, k) => (t[k as unknown as number] ??= {}) });
  let shifts = $state<Record<number, number>>({});
  let bandsOn = $state<Record<number, boolean[]>>({});
  let notes = $state<Record<number, string>>({});
  let threeBands = $state<Record<number, boolean>>({});
  /** Title and artist from the track's analysis (e.g. the player's database), for decks whose source sent none. */
  let analysed = $state<Record<number, { key: string; title: string; artist: string }>>({});
  const analysedOf = (n: number, s: DeckState | undefined) => (s?.trackKey && analysed[n]?.key === s.trackKey ? analysed[n] : null);
  /** Decks whose zoom view is panned away from the playhead. */
  let panned = $state<Record<number, boolean>>({});

  const view = $derived(app.deckLink);
  const states = $derived(new Map((view?.decks ?? []).map((d) => [d.deck, d])));
  /** TCNet always reports 4 layers: decks 3 and 4 count as there once they had a track (until the source changes). */
  let used = $state<number[]>([]);
  $effect(() => {
    void view?.source;
    untrack(() => (used = []));
  });
  $effect(() => {
    for (const s of states.values()) if (s.loaded && !untrack(() => used).includes(s.deck)) used.push(s.deck);
  });
  /** Decks 1 and 2 always (nothing jumps when tracks change), more when the device has them. */
  const deckNums = $derived(
    [...new Set([1, 2, ...[...states.keys()].filter((n) => (view?.source !== 'tcnet' && view?.source !== 'prolink') || used.includes(n))])].sort((a, b) => a - b),
  );

  // ---- Mixer: fader levels, crossfader, on air ----
  const mixer = $derived(app.deckMixer);
  /** Below this a fader counts as closed. */
  const CLOSED = 0.02;
  /** How audible a deck is (0..1), or null if the device doesn't say. TCNet works it out itself (on air); for
   *  StageLinQ the channel fader, times the crossfader where the deck's side is known (Prime GO+). */
  function level(n: number): number | null {
    const m = mixer;
    if (!m) return null;
    if (Object.keys(m.onAir).length) return m.onAir[n] ?? 0;
    const f = m.faders[n];
    if (f == null) return null;
    return f * xfGain(m.crossfader, m.sides[n]);
  }
  /** Crossfader gain of a deck on `side` (−1 left, 1 right): full up to the middle, then down to 0 at the far
   *  side (the real curve is the mixer's; this only has to say "cut" at the end). */
  function xfGain(x: number | undefined, side: number | undefined): number {
    if (x == null || !side) return 1;
    const away = side < 0 ? x : 1 - x; // 0 = at the deck's side, 1 = at the other end
    return Math.min(1, 2 * (1 - away));
  }
  /** On air: playing and audible. null: not known (nothing is highlighted then). */
  function onAir(n: number): boolean | null {
    const l = level(n), s = states.get(n);
    if (l == null) return null;
    return !!s?.loaded && !!s.playing && l > CLOSED;
  }

  function rt(n: number): DeckRt {
    let D = rts.get(n);
    if (!D) {
      D = newDeck(n);
      rts.set(n, D);
    }
    return D;
  }

  // Deck states: a new track key resets the deck and loads the track's analysis.
  $effect(() => {
    for (const n of deckNums) {
      const D = rt(n), s: DeckState | null = states.get(n) ?? null;
      const changed = (D.state?.trackKey ?? null) !== (s?.trackKey ?? null);
      D.state = s;
      if (changed) {
        D.track = null;
        D.overImg = null;
        notes[n] = '';
        delete local[n];
        hist.delete(n);
        delete histLen[n];
        if (tagging === n) setSel(n, null);
        const key = s?.trackKey ?? null;
        threeBands[n] = true;
        D.view = null;
        panned[n] = false;
        if (key) loadTrack(D, key);
      }
    }
  });

  // ---- Track library (SPEC §17): which entry each deck plays; its sections and markers; its beat offset ----
  const entries = $derived(new Map((app.library?.entries ?? []).map((e) => [e.id, e])));
  const matchOf = (n: number): DeckMatch | null => view?.matches?.[n] ?? null;
  const entryOf = (n: number): LibraryEntry | null => {
    const m = matchOf(n);
    return m ? (entries.get(m.entry) ?? null) : null;
  };
  /** Edits made here, per deck, until the library sends them back (or a new entry before the deck matches it):
   *  quick edits build on each other instead of on an older library state. */
  let local = $state<Record<number, { entry: LibraryEntry; at: number }>>({});
  const sameAnnot = (a: LibraryEntry, b: LibraryEntry) =>
    JSON.stringify([a.sections, a.markers]) === JSON.stringify([b.sections, b.markers]);
  /** The entry a deck shows: the local edit while the library hasn't caught up (at most 5 s), else the match. */
  function shownEntry(n: number): LibraryEntry | null {
    const l = local[n], e = entryOf(n);
    if (l && !(e && e.id === l.entry.id && sameAnnot(e, l.entry)) && performance.now() - l.at < 5000) return l.entry;
    return e;
  }
  // The library caught up: drop the local copy.
  $effect(() => {
    for (const [k, l] of Object.entries(local)) {
      const e = entryOf(+k);
      if (e && e.id === l.entry.id && sameAnnot(e, l.entry)) delete local[+k];
    }
  });
  /** What a deck's library annotation was built from (redraw only when it changes). */
  const libKeys = new Map<number, string>();
  $effect(() => {
    for (const n of deckNums) {
      const D = rt(n), m0 = matchOf(n), e = shownEntry(n);
      const m = m0 && e && m0.entry === e.id ? m0 : null;
      const key = e ? JSON.stringify([e.id, m?.beat_offset, e.sections ?? e.detected_sections ?? [], e.markers]) : '';
      if (libKeys.get(n) === key) continue;
      const was = libKeys.get(n);
      libKeys.set(n, key);
      if (e) {
        D.annot = Tag.annotOf(e);
        annotRev++;
      } else {
        D.annot = null;
      }
      D.overImg = null;
    }
  });
  // Bar shifts (which beat is 1): from the app, so its clock and every UI agree.
  $effect(() => {
    for (const n of deckNums) {
      const D = rt(n), s = view?.shifts?.[n] ?? 0;
      if (D.shift !== s) D.overImg = null;
      D.shift = s;
      shifts[n] = s;
    }
  });
  $effect(() => {
    if (!app.connected) return;
    const old = store.get<Record<string, number>>(OLD_SHIFT_KEY, {});
    if (!Object.keys(old).length) return;
    app.send({ cmd: 'import_deck_shifts', shifts: old });
    store.set(OLD_SHIFT_KEY, {});
  });

  // ---- The app's clock from the decks (SPEC §18) ----
  const deckClock = $derived(app.runtime?.clock.source === 'decks');
  const clk = $derived(app.clockOut?.state ?? null);
  const clockDeck = $derived(app.clockOut?.settings.deck ?? null);
  const WHY = { manual: 'chosen by hand', master: 'tempo master', loudest: 'loudest', playing: 'playing' } as const;
  const clockText = $derived.by(() => {
    if (!deckClock || !clk) return '';
    if (clk.next == null && clk.deck == null) return clockDeck ? `waiting for deck ${clockDeck}` : 'no deck plays';
    if (clk.next != null && clk.next !== clk.deck) return `deck ${clk.next} from its next bar`;
    return `deck ${clk.deck}${clk.why && clk.why !== 'manual' ? ` (${WHY[clk.why]})` : ''} · ${clk.bpm?.toFixed(1) ?? '–'} BPM`;
  });

  /** "Link…" popover: the deck it is open for, and its filter. */
  let linking = $state<number | null>(null);
  let linkFilter = $state('');
  let importFolder = $state('');
  const linkable = (n: number) => view?.source === 'stagelinq' && !!states.get(n)?.trackKey;
  const filtered = $derived.by(() => {
    const f = linkFilter.trim().toLowerCase();
    const all = app.library?.entries ?? [];
    return (f ? all.filter((e) => `${e.artist} ${e.title}`.toLowerCase().includes(f)) : all).slice(0, 200);
  });
  function openLink(n: number) {
    linking = linking === n ? null : n;
    linkFilter = states.get(n)?.title.replace(/\s*\(.*?\)\s*$/, '') ?? '';
  }
  function link(n: number, id: string) {
    app.send({ cmd: 'library_link', id, deck: n });
    // The bar shift set for this track becomes the entry's offset for it.
    const s = rt(n).shift;
    if (s) app.send({ cmd: 'library_offset', deck: n, offset: -s });
    linking = null;
  }
  /** Removes the deck's own source from the entry (only links by source can be undone here). */
  function unlink(n: number) {
    const m = matchOf(n);
    if (m) app.send({ cmd: 'library_unlink', id: m.entry, deck: n });
  }
  function importTagger() {
    const folder = importFolder.trim();
    if (folder) app.send({ cmd: 'library_import', folder });
  }
  /** Score from which two waveforms count as the same recording (track_lib::align::SAME_TRACK). */
  const SAME = 0.6;
  const BY = { source: 'linked', file_name: 'same file name', names: 'same title, artist and length' } as const;

  // ---- Tagging (SPEC §16): sections and markers at the playhead by key, edited in place by mouse ----
  /** The deck being tagged (one at a time: the keys go to it). */
  let tagging = $state<number | null>(null);
  /** Label for the next section ("I"). */
  let label = $state<SectionLabel>('main');
  let sel = $state<Tag.Sel>(null);
  /** Bumped when a shown annotation changes (DeckRt is not reactive; the tag bar reads it). */
  let annotRev = $state(0);
  /** Undo and redo per deck (annotations of one entry; cleared when the track changes). */
  const hist = new Map<number, { id: string; undo: Tag.Annot[]; redo: Tag.Annot[] }>();
  let histLen = $state<Record<number, [number, number]>>({});
  const HIST_MAX = 100;

  function setSel(n: number, s: Tag.Sel) {
    annotRev++;
    sel = s;
    rt(n).sel = s;
    const a = rt(n).annot;
    if (s?.kind === 'section' && a?.sections[s.i]) label = a.sections[s.i].label;
  }
  function toggleTagging(n: number) {
    for (const D of rts.values()) { D.tagging = false; D.sel = null; }
    sel = null;
    tagging = tagging === n ? null : n;
    if (tagging != null) rt(tagging).tagging = true;
  }
  /** Why a deck can't be tagged, or null. */
  function cantTag(n: number): string | null {
    const s = states.get(n), D = rt(n);
    if (!s?.loaded) return 'no track loaded';
    if (!D.track?.grid?.markers?.length) return 'tagging needs the beat grid';
    if (!shownEntry(n) && !deckNamesOk(s)) return 'the track has no title: it could not be found again';
    return null;
  }
  const deckNamesOk = (s: DeckState) => !!Tag.deckNames(s).title;

  /** Entry beat at track time t (entry beats are device beats − shift). */
  function beatOfTime(D: DeckRt, t: number): number | null {
    const b = beatAt(D.track?.grid, t);
    return b == null ? null : b - D.shift;
  }
  /** Where the keys act: the playhead, or the view's centre when panned; snapped to the beat. */
  function hereBeat(n: number): number | null {
    const b = beatOfTime(rt(n), centreOf(rt(n)));
    return b == null ? null : Tag.snap(b, 1);
  }
  const endBeat = (D: DeckRt) => Math.floor(beatOfTime(D, lengthOf(D)) ?? 0);

  /** Saves new sections and markers for the deck's entry (a new entry when the track has none yet). */
  function commit(n: number, a: Tag.Annot, s: Tag.Sel = sel, record = true) {
    const D = rt(n), st = states.get(n);
    let e = shownEntry(n);
    if (!e) {
      if (!st?.loaded || !view) return;
      e = Tag.newEntry(st, view.source, -D.shift);
      notes[n] = 'new library entry for this track';
    }
    let h = hist.get(n);
    if (!h || h.id !== e.id) hist.set(n, (h = { id: e.id, undo: [], redo: [] }));
    if (record) {
      h.undo.push(D.annot ?? { sections: [], markers: [] });
      if (h.undo.length > HIST_MAX) h.undo.shift();
      h.redo = [];
    }
    histLen[n] = [h.undo.length, h.redo.length];
    const next = Tag.withAnnot(e, Tag.tidy(a));
    local[n] = { entry: next, at: performance.now() };
    D.annot = Tag.annotOf(next);
    D.overImg = null;
    setSel(n, s);
    app.send({ cmd: 'library_save', entry: next });
  }
  function undo(n: number, redo = false) {
    const h = hist.get(n), D = rt(n);
    const from = redo ? h?.redo : h?.undo, to = redo ? h?.undo : h?.redo;
    const a = from?.pop();
    if (!a || !h || !to) return;
    to.push(D.annot ?? { sections: [], markers: [] });
    commit(n, a, null, false);
  }

  const cur = (n: number): Tag.Annot => rt(n).annot ?? { sections: [], markers: [] };
  function tagKey(n: number, what: 'in' | 'out' | 'marker') {
    if (cantTag(n)) { notes[n] = cantTag(n)!; return; }
    const b = hereBeat(n);
    if (b == null) return;
    const r = what === 'in' ? Tag.startAt(cur(n), b, label, endBeat(rt(n)))
      : what === 'out' ? Tag.endAt(cur(n), b) : Tag.addMarker(cur(n), b);
    if (r.annot === cur(n)) setSel(n, r.sel);
    else commit(n, r.annot, r.sel);
  }
  function pickLabel(n: number, l: SectionLabel) {
    label = l;
    if (sel?.kind === 'section' && cur(n).sections[sel.i]) commit(n, Tag.relabel(cur(n), sel.i, l));
  }
  /** "Auto structure": sections found in the device's overview waveform replace the deck's sections (markers stay;
   *  undo brings the old ones back). */
  function autoStructure(n: number) {
    const D = rt(n), ov = D.track?.overview, grid = D.track?.grid;
    if (cantTag(n) || !ov || !grid?.markers?.length) { notes[n] = cantTag(n) ?? 'auto structure needs the waveform'; return; }
    // From the beat the track starts in (the first section begins at the very start).
    const b0 = Math.floor(beatOfTime(D, 0) ?? 0), b1 = endBeat(D);
    const found = autoSections(beatLevels(ov, (k) => timeOfBeat(grid, k + D.shift), b0, b1));
    if (!found.length) { notes[n] = 'auto structure: the track is too short (under 16 bars)'; return; }
    commit(n, { sections: found, markers: cur(n).markers }, null);
    notes[n] = `auto structure: ${found.length} sections from the waveform; check them (Ctrl+Z: back)`;
  }
  function removeSel(n: number) {
    if (sel) commit(n, Tag.remove(cur(n), sel), null);
  }
  /** Marker label typed: saved when the field is left (or Enter). */
  function setMarker(n: number, patch: { label?: string; colour?: string }) {
    if (sel?.kind === 'marker' && cur(n).markers[sel.i]) commit(n, Tag.setMarker(cur(n), sel.i, patch));
  }
  /** "bar.beat" of an entry beat. */
  const barBeat = (b: number) => `${Math.floor(b / 4) + 1}.${Math.round((((b % 4) + 4) % 4) * 10) / 10 + 1}`;

  /** Grip under the pointer in the zoom view: a marker anywhere, a section edge in the strip. */
  function gripAt(n: number, c: HTMLCanvasElement, clientX: number, clientY: number): { grip: Tag.Grip | null; beat: number | null; inStrip: boolean } {
    const D = rt(n), r = c.getBoundingClientRect(), grid = D.track?.grid;
    const x = clientX - r.left, inStrip = clientY > r.bottom - stripOf(D) - 4;
    const t = centreOf(D) + (x - r.width / 2) * sPerPx(c);
    const beat = beatOfTime(D, t);
    if (!grid?.markers?.length || !D.annot) return { grip: null, beat, inStrip };
    const xOf = (b: number) => r.width / 2 + (timeOfBeat(grid, b + D.shift) - centreOf(D)) / sPerPx(c);
    let best: Tag.Grip | null = null, bd = 6;
    const take = (g: Tag.Grip) => { const d = Math.abs(xOf(g.beat) - x); if (d < bd) { bd = d; best = g; } };
    D.annot.markers.forEach((m, i) => take({ kind: 'marker', i, beat: m.beat }));
    if (inStrip) Tag.edges(D.annot).forEach(take);
    return { grip: best, beat, inStrip };
  }

  // Colours changed: redraw the cached overviews.
  $effect(() => {
    void T;
    for (const D of rts.values()) D.overImg = null;
  });

  async function loadTrack(D: DeckRt, key: string) {
    const still = () => D.state?.trackKey === key;
    notes[D.n] = 'loading waveform and beat grid…';
    let t: TrackInfo | null = null;
    try {
      const r = await fetch('/api/decks/track?key=' + encodeURIComponent(key));
      if (r.ok) t = await r.json();
    } catch {
      /* app gone: retried below */
    }
    if (!still()) return;
    if (!t) {
      notes[D.n] = "not in the device's library yet; trying again…";
      setTimeout(() => still() && loadTrack(D, key), 5000);
      return;
    }
    D.track = t;
    D.overImg = null;
    ownWaveOf.delete(D.n);
    compared.delete(D.n);
    // Not analysed yet (no waveform or grid): ask again until it is.
    if (!t.overview || !t.grid) setTimeout(() => still() && loadTrack(D, key), 6000);
    void compare(D.n);
    threeBands[D.n] = (t.overview?.bands.length ?? 3) >= 3;
    analysed[D.n] = { key, title: t.title, artist: t.artist };
    notes[D.n] = [
      t.overview ? `overview ${t.overview.points} points` + (t.detail ? `, detail ${t.detail.points}` : '') : 'no waveform',
      t.grid ? `beat grid, ${t.bpm.toFixed(2)} BPM analysed` : 'no beat grid',
    ].join(' · ');
  }

  // ---- The library entry's own waveform (M33): compared with the player's, or shown instead of a missing one ----
  /** Per deck: the comparison with the matched entry (`/api/library/align`), for "track key | entry id". */
  let aligns = $state<Record<number, { k: string; v: AlignView | null; err?: string }>>({});
  /** What `compare` last ran for, per deck (track key | entry id | grid offset). */
  const compared = new Map<number, string>();
  /** Decks showing the entry's waveform because the player has none: the key it was made for. */
  const ownWaveOf = new Map<number, string>();
  /** Decoded waveforms per entry id (they only change when the entry's audio does: never). */
  const ownWaves = new Map<string, Own.OwnWave>();
  const hasAudio = (e: LibraryEntry | null) => !!e?.sources.some((s) => s.kind === 'file');
  /** Our time minus the deck's time for a matched entry, from both grids and the offset (0 when unknown). */
  function gridDelta(D: DeckRt, e: LibraryEntry, m: DeckMatch): number {
    const t = (D.track?.lengthS ?? 0) / 2, b = beatAt(D.track?.grid, t);
    return b == null || !e.grid ? 0 : e.grid.beat0_s + ((b + m.beat_offset) * 60) / e.grid.bpm - t;
  }
  async function compare(n: number) {
    const D = rt(n), m = matchOf(n), e = entryOf(n), key = D.state?.trackKey;
    if (!m || !e || !key || !D.track || !hasAudio(e) || m.entry !== e.id) {
      compared.delete(n);
      if (aligns[n]) delete aligns[n];
      return;
    }
    const k = `${key}|${e.id}`;
    if (compared.get(n) === `${k}|${m.beat_offset}`) return;
    compared.set(n, `${k}|${m.beat_offset}`);
    const q = `?id=${encodeURIComponent(e.id)}`;
    if (!D.track.overview || ownWaveOf.has(n)) {
      // The player has no waveform: draw ours, placed by the two grids.
      let w = ownWaves.get(e.id) ?? null;
      if (!w) {
        const r = await fetch('/api/library/waveform' + q).catch(() => null);
        w = r?.ok ? Own.decode(await r.arrayBuffer()) : null;
        if (w) ownWaves.set(e.id, w);
      }
      if (!w || D.state?.trackKey !== key || !D.track) return;
      const len = D.track.lengthS || w.frames * w.step, delta = gridDelta(D, e, m);
      D.track = { ...D.track, overview: Own.onDeck(w, len, delta, 1024), detail: Own.onDeck(w, len, delta, Math.round(len / w.step)) };
      ownWaveOf.set(n, key);
      D.overImg = null;
      threeBands[n] = true;
      notes[n] = 'waveform from the library (the player sends none)' + (D.track.grid ? ` · beat grid, ${D.track.bpm.toFixed(2)} BPM analysed` : '');
      return;
    }
    if (aligns[n]?.k === k && aligns[n].v) return; // the offset changed only: the comparison stays
    aligns[n] = { k, v: null };
    try {
      const r = await fetch(`/api/library/align${q}&key=${encodeURIComponent(key)}`);
      if (aligns[n]?.k !== k) return;
      aligns[n] = r.ok ? { k, v: await r.json() } : { k, v: null, err: await r.text() };
    } catch {
      if (aligns[n]?.k === k) aligns[n] = { k, v: null, err: 'app not reachable' };
    }
  }
  // A deck gets (or loses) a library match: compare again.
  $effect(() => {
    for (const n of deckNums) {
      void matchOf(n);
      void entryOf(n);
      void states.get(n)?.trackKey;
      untrack(() => void compare(n));
    }
  });
  /** Puts the entry's grid where the waveforms say (the deck source's beat offset). */
  function applyAlign(n: number) {
    const v = aligns[n]?.v;
    if (v?.beat_offset != null) app.send({ cmd: 'library_offset', deck: n, offset: v.beat_offset });
  }

  function toggleBand(n: number, b: number) {
    const D = rt(n);
    D.bands[b] = !D.bands[b];
    bandsOn[n] = [...D.bands];
    D.overImg = null;
  }

  /** Moves the bar lines by one beat. A library track: the entry's beat offset for this track (saved in the
   *  library; sections and markers move with it). Otherwise the app remembers it per track. The clock follows on the
   *  next bar start. */
  function shiftBars(n: number, by: number) {
    const D = rt(n), key = D.state?.trackKey, lm = matchOf(n);
    if (!key) return;
    if (lm) {
      app.send({ cmd: 'library_offset', deck: n, offset: lm.beat_offset - by });
      return;
    }
    app.send({ cmd: 'deck_shift', deck: n, shift: D.shift + by });
  }

  function setWave(name: WaveThemeName) {
    waveName = name;
    store.set(WAVE_KEY, name);
  }

  function setSource(source: DeckSource) {
    app.send({ cmd: 'set_deck_source', source });
  }

  function zoomBy(f: number) {
    zoomS = Math.min(60, Math.max(1, zoomS * f));
  }

  // ---- Panning: the zoom view stays where it was put; the playhead moves on through it ----
  function pan(n: number, t: number) {
    const D = rt(n);
    if (!D.state?.loaded) return;
    panTo(D, t);
    panned[n] = true;
  }
  function backToLive(n?: number) {
    for (const [k, D] of rts) {
      if (n != null && k !== n) continue;
      D.view = null;
      panned[k] = false;
    }
  }
  /** Seconds per CSS pixel in the zoom view. */
  const sPerPx = (c: HTMLCanvasElement) => (2 * zoomS) / Math.max(1, c.clientWidth);

  /** A pan, or (tagging) a section edge or marker being moved; `start`: the annotation before the move. */
  let drag: { n: number; x: number; t: number; moved: boolean; grip: Tag.Grip | null; start: Tag.Annot | null; beat: number | null; inStrip: boolean } | null = null;
  /** Cursor over the zoom view while tagging (a grip can be moved). */
  let gripHover = $state(false);
  function zoomDown(e: PointerEvent, n: number) {
    if (e.button !== 0 || !rt(n).state?.loaded) return;
    const c = e.currentTarget as HTMLCanvasElement;
    const hit = tagging === n ? gripAt(n, c, e.clientX, e.clientY) : { grip: null, beat: null, inStrip: false };
    drag = { n, x: e.clientX, t: centreOf(rt(n)), moved: false, grip: hit.grip, start: hit.grip ? cur(n) : null, beat: hit.beat, inStrip: hit.inStrip };
    c.setPointerCapture(e.pointerId);
  }
  function zoomMove(e: PointerEvent, n: number) {
    const c = e.currentTarget as HTMLCanvasElement;
    if (!drag) {
      if (tagging === n) gripHover = !!gripAt(n, c, e.clientX, e.clientY).grip;
      return;
    }
    const dx = e.clientX - drag.x;
    if (!drag.moved && Math.abs(dx) < 3) return; // a click is no pan
    drag.moved = true;
    if (drag.grip && drag.start) {
      // Moving an edge or marker: on 1/8 notes (half beats), saved on release.
      const b = gripAt(drag.n, c, e.clientX, e.clientY).beat;
      if (b == null) return;
      const D = rt(drag.n);
      D.annot = Tag.moveGrip(drag.start, drag.grip, Tag.snap(b, 0.5));
      D.overImg = null;
      return;
    }
    pan(drag.n, drag.t - dx * sPerPx(c));
  }
  function zoomUp() {
    const d = drag;
    drag = null;
    if (!d || tagging !== d.n) return;
    const D = rt(d.n);
    if (d.grip && d.start && d.moved) {
      const moved = D.annot!;
      D.annot = d.start; // the undo step starts from before the move
      const s: Tag.Sel = d.grip.kind === 'marker' ? { kind: 'marker', i: d.grip.i } : sel;
      const beat = d.grip.kind === 'marker' ? moved.markers[d.grip.i].beat : null;
      const t = Tag.tidy(moved);
      commit(d.n, t, beat == null ? s : { kind: 'marker', i: t.markers.findIndex((m) => m.beat === beat) });
    } else if (!d.moved) {
      // A click: select the marker or section under it, or nothing.
      if (d.grip?.kind === 'marker') setSel(d.n, { kind: 'marker', i: d.grip.i });
      else if (d.inStrip && d.beat != null) {
        const i = Tag.sectionAt(cur(d.n), d.beat);
        setSel(d.n, i >= 0 ? { kind: 'section', i } : null);
      } else setSel(d.n, null);
    }
  }
  function zoomWheel(e: WheelEvent, n: number) {
    e.preventDefault();
    const c = e.currentTarget as HTMLCanvasElement;
    // Shift+wheel or a sideways scroll (touchpad) pans; the wheel alone zooms.
    const side = e.shiftKey ? e.deltaY || e.deltaX : Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : 0;
    if (side) pan(n, centreOf(rt(n)) + side * sPerPx(c));
    else zoomBy(Math.exp(e.deltaY * 0.0015));
  }
  /** Overview: click or drag to look at that part of the track. */
  function overPan(e: PointerEvent, n: number) {
    if (e.type === 'pointerdown') {
      if (e.button !== 0) return;
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } else if (!(e.currentTarget as HTMLElement).hasPointerCapture(e.pointerId)) return;
    const c = e.currentTarget as HTMLCanvasElement, r = c.getBoundingClientRect();
    pan(n, ((e.clientX - r.left) / Math.max(1, r.width)) * lengthOf(rt(n)));
  }

  function onKey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest?.('input, select, textarea, [contenteditable]')) return;
    if (app.prefsOpen || app.dialog) return;
    const n = tagging, k = e.key.toLowerCase();
    if (n != null && (e.ctrlKey || e.metaKey) && !e.altKey && (k === 'z' || k === 'y')) {
      e.preventDefault();
      undo(n, k === 'y' || e.shiftKey);
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (n != null) {
      const digit = '123456'.indexOf(e.key);
      let done = true;
      if (k === 'i') tagKey(n, 'in');
      else if (k === 'o') tagKey(n, 'out');
      else if (k === 'm') tagKey(n, 'marker');
      else if (digit >= 0) pickLabel(n, Tag.LABELS[digit]);
      else if ((e.key === 'Delete' || e.key === 'Backspace') && sel) removeSel(n);
      else if (e.key === 'Escape') setSel(n, null);
      else done = false;
      if (done) { e.preventDefault(); return; }
    }
    if (e.key === '+' || e.key === '=') zoomBy(0.75);
    else if (e.key === '-') zoomBy(1 / 0.75);
    else if (e.key.toLowerCase() === 'l') backToLive();
  }

  let raf = 0;
  function frame() {
    const now = performance.now();
    for (const [n, D] of rts) {
      const e = els[n], s = D.state;
      if (!e?.zoom || !e.over) continue;
      const pos = position(D, now);
      if (e.time) e.time.textContent = s?.loaded ? `${fmtTime(pos)} / ${fmtTime(lengthOf(D))}` : '–';
      const b0 = beatAt(D.track?.grid, pos), b = b0 == null ? null : b0 - D.shift;
      if (e.bar) e.bar.textContent = s?.loaded && b != null ? `${Math.floor(b / 4) + 1}.${(((Math.floor(b) % 4) + 4) % 4) + 1}` : '–';
      if (e.bpm) e.bpm.textContent = s?.loaded ? (s.bpm || 0).toFixed(2) : '–';
      const pitch = s && D.track?.bpm ? (s.bpm / D.track.bpm - 1) * 100 : null;
      const p = pitch != null && Math.abs(pitch) < 0.05 ? 0 : pitch; // no "-0.0"
      if (e.pitch) e.pitch.textContent = s?.loaded && p != null ? `(${p >= 0 ? '+' : ''}${p.toFixed(1)} %)` : '';
      drawZoom(D, e.zoom, zoomS, T);
      drawOver(D, e.over, zoomS, T);
    }
    raf = requestAnimationFrame(frame);
  }
  const onResize = () => { for (const D of rts.values()) D.overImg = null; };

  onMount(() => {
    app.onDeckPositions = (ps) => {
      const now = performance.now();
      for (const p of ps) {
        const D = rts.get(p.deck);
        if (D) takePosition(D, p.seconds, p.bpm, now);
      }
    };
    raf = requestAnimationFrame(frame);
    addEventListener('keydown', onKey);
    addEventListener('resize', onResize);
  });
  onDestroy(() => {
    app.onDeckPositions = null;
    cancelAnimationFrame(raf);
    removeEventListener('keydown', onKey);
    removeEventListener('resize', onResize);
  });

  const statusText = $derived(
    (deckClock && app.clockOut?.state.lost ? 'LINK LOST: clock runs on at the last tempo · ' : '') +
      (!view ? 'starting…' : view.status.connected ? `connected: ${view.status.device ?? ''}` : view.status.message),
  );
  const BAND_NAMES = ['Bass', 'Mids', 'Highs'];
</script>

<div class="decks-tab" class:club={waveName === 'club'}>
  <div class="decks-head">
    <h2>Decks</h2>
    <select class="pill-select" aria-label="Deck source" disabled={view?.active}
      title={view?.active ? 'Disconnect first to choose another DJ system' : 'The DJ system Connect starts (saved). Only one at a time.'}
      value={view?.source ?? 'off'} onchange={(e) => setSource((e.currentTarget as HTMLSelectElement).value as DeckSource)}>
      {#if !view || view.source === 'off'}<option value="off" disabled>Choose DJ system…</option>{/if}
      {#each SOURCES as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
    </select>
    {#if view?.source === 'tcnet'}
      <label class="pl-player" title="To read waveforms and beat grids from the players' USB/SD, the app joins Pro DJ Link as this player number while it loads a track (saved). Pick one no player of yours uses.">
        <span>As player</span>
        <select class="pill-select" aria-label="Pro DJ Link player number" value={view.prolinkPlayer ?? 6}
          onchange={(e) => app.send({ cmd: 'set_prolink_player', player: Number((e.currentTarget as HTMLSelectElement).value) })}>
          {#each Array.from({ length: 15 }, (_, i) => i + 1) as p (p)}<option value={p}>{p}</option>{/each}
        </select>
      </label>
    {/if}
    {#if view?.source === 'prolink'}
      <label class="pl-player" title="How the app joins Pro DJ Link, all the time (saved). As the PRO DJ LINK Bridge the mixer sends its channel faders too; the real Bridge (or ShowKontrol) must not run then. As a player: the players' status only, no faders; pick a number no player of yours uses (7 and up never collide).">
        <span>As</span>
        <select class="pill-select" aria-label="Pro DJ Link identity" value={(view.prolinkBridge ?? true) ? 0 : (view.prolinkPlayer ?? 6)}
          onchange={(e) => {
            const v = Number((e.currentTarget as HTMLSelectElement).value);
            if (v === 0) {
              app.send({ cmd: 'set_prolink_bridge', bridge: true });
            } else {
              app.send({ cmd: 'set_prolink_player', player: v });
              app.send({ cmd: 'set_prolink_bridge', bridge: false });
            }
          }}>
          <option value={0}>Bridge (faders)</option>
          {#each Array.from({ length: 15 }, (_, i) => i + 1) as p (p)}<option value={p}>Player {p}</option>{/each}
        </select>
      </label>
      {#if !(view.prolinkBridge ?? true)}
        <label class="pl-player" title="Diagnostics: bytes 0x21 and 0x35 of the app's announcement as a player. Applies to the next announcement (about a second); not saved. Beat Link's (02 / 64) is the one the CDJ-3000X answer.">
          <span>Keep-alive</span>
          <select class="pill-select" aria-label="Pro DJ Link keep-alive layout" value={view.prolinkLayout ?? 'beatlink'}
            onchange={(e) => app.send({ cmd: 'set_prolink_layout', layout: (e.currentTarget as HTMLSelectElement).value })}>
            <option value="beatlink">Beat Link (02 / 64)</option>
            <option value="3000x">3000X (03 / e4)</option>
            <option value="03-64">03 / 64</option>
            <option value="02-e4">02 / e4</option>
          </select>
        </label>
      {/if}
    {/if}
    <button class={["btn connect", { active: view?.active }]} disabled={!view || view.source === 'off'}
      onclick={() => app.send({ cmd: view?.active ? 'decks_disconnect' : 'decks_connect' })}
      title={view?.active ? 'Stop listening to the DJ system (the app leaves its network)' : 'Connect to the chosen DJ system. Nothing is sent on its network before.'}>
      {view?.active ? 'Disconnect' : 'Connect'}</button>
    <span class="status" class:on={view?.status.connected} class:lost={deckClock && app.clockOut?.state.lost}>{statusText}</span>
    <select class="pill-select" aria-label="Waveform colours" title="Waveform colours (this browser). Club: dark, for the booth."
      value={waveName} onchange={(e) => setWave((e.currentTarget as HTMLSelectElement).value as WaveThemeName)}>
      <option value="bright">Bright colours</option>
      <option value="club">Club colours (dark)</option>
    </select>
    <button class="btn" class:active={legend} onclick={() => (legend = !legend)} title="What the colours and lines mean">Colours</button>
    {#if mixer?.crossfader != null}
      <span class="xfader" title={Object.keys(mixer.sides).length ? 'Crossfader position (counts for on air)' : 'Crossfader position (which decks sit on which side is not known: it does not count for on air)'}>
        <span class="lbl">X-fader</span>
        <span class="track"><span class="knob" style:left="{mixer.crossfader * 100}%"></span></span>
      </span>
    {/if}
    <span class="clock-bar">
      <span class="lbl">Clock</span>
      <select class="pill-select" aria-label="Deck for the clock" value={clockDeck ?? 0}
        title="Which deck gives the beat. Auto: the tempo master, else the loudest deck; it changes over on a bar start."
        onchange={(e) => app.send({ cmd: 'set_clock_deck', deck: Number((e.currentTarget as HTMLSelectElement).value) || null })}>
        <option value={0}>Auto</option>
        {#each deckNums as n (n)}<option value={n}>Deck {n}</option>{/each}
      </select>
      {#if deckClock}
        <span class="clock-on">{clockText}</span>
      {:else}
        <button class="btn" disabled={view?.source === 'off'} onclick={() => app.useDeckClock(clockDeck)}
          title="The sequencer and the MIDI outputs follow the decks from now on">Use decks as clock</button>
      {/if}
      <button class="btn" onclick={() => { app.prefsTab = 'outputs'; app.prefsOpen = true; }}
        title="MIDI outputs, Resync for Resolume, shift">Outputs…</button>
      <button class="btn" disabled={!app.clockOut?.state.running} onclick={() => app.send({ cmd: 'clock_resync' })}
        title="Presses Resync in Resolume on the next 16-beat start (Resolume on MIDI clock: Resync is off while it uses Ableton Link). Logged in the Console tab.">Resync</button>
    </span>
    <span class="help">wheel or +/− = zoom · drag, Shift+wheel or click the overview = look around · L = back to live ·
      bar lines on every 4th beat (downbeats as the device counts them)</span>
  </div>

  {#if legend}
    {@const sw = (bg: string) => `background:${bg}`}
    <div class="legend">
      <h3>Waveform: one band</h3>
      <div class="item"><span class="sw" style={sw(mix(T, 0))}></span>Bass (low): kick, bassline</div>
      <div class="item"><span class="sw" style={sw(mix(T, 1))}></span>Mids: synths, vocals, snare body</div>
      <div class="item"><span class="sw" style={sw(mix(T, 2))}></span>Highs: hi-hats, cymbals, noise</div>
      <h3>Waveform: bands overlapping (colours add up like light)</h3>
      <div class="item"><span class="sw" style={sw(mix(T, 0, 1))}></span>Bass + mids</div>
      <div class="item"><span class="sw" style={sw(mix(T, 0, 2))}></span>Bass + highs</div>
      <div class="item"><span class="sw" style={sw(mix(T, 1, 2))}></span>Mids + highs</div>
      <div class="item"><span class="sw" style={sw(mix(T, 0, 1, 2))}></span>All three bands</div>
      <h3>Lines and areas</h3>
      <div class="item"><span class="sw line"><span style="left:16px;width:1px;background:{T.beat}"></span></span>Beat</div>
      <div class="item"><span class="sw line"><span style="left:16px;width:1px;background:{T.bar}"></span></span>Bar start (every 4th beat), with the bar number</div>
      <div class="item"><span class="sw line"><span style="left:14px;width:7px;background:{T.phraseEdge}"></span><span style="left:16px;width:3px;background:{T.phrase}"></span></span>Every 16 bars (bar number in bold, same colour)</div>
      <div class="item"><span class="sw line"><span style="left:16px;width:2px;background:{T.play}"></span></span>Playhead</div>
      <div class="item"><span class="sw line"><span style="left:0;width:17px;background:rgba(0,0,0,.5)"></span></span>Overview: the part already played (darkened)</div>
      <div class="item"><span class="sw line" style="outline:1px solid {T.frame};outline-offset:-1px"></span>Overview: what the zoom view shows</div>
      <h3>Library tracks: sections (strip along the bottom) and markers</h3>
      {#each Object.entries(T.section) as [label, c] (label)}
        <div class="item"><span class="sw" style={sw(c)}></span>{label}</div>
      {/each}
      <div class="item"><span class="sw line"><span style="left:16px;width:2px;background:#d0a040"></span></span>Marker (its own colour and label)</div>
      <h3>Note</h3>
      <div class="item wide">Denon (StageLinQ): the device stores three values per point; which is bass, mids or highs is inferred
        from how the tracks look (kicks show up in the bass colour), not confirmed. Pioneer (TCNet): one level per point,
        coloured by the device's colour value.</div>
    </div>
  {/if}

  {#if view && !view.active}
    <p class="off-note">Choose the DJ system above and press <b>Connect</b> to see what its decks play. Denon players
      (Engine OS) connect over StageLinQ; Pioneer players over TCNet (with a PRO DJ LINK Bridge or ShowKontrol on this
      network) or directly over Pro DJ Link (without the Bridge).</p>
  {/if}

  <div class="decks" class:grid={deckNums.length > 2}>
    {#each deckNums as n (n)}
      {@const s = states.get(n)}
      {@const air = onAir(n)}
      {@const lv = level(n)}
      <section class="deck" class:empty={!s?.loaded} class:on-air={air === true} class:off-air={air === false}>
        <div class="info">
          <span class="badge">DECK {n}{#if air}<span class="air" title="Playing and audible (from the mixer)">ON AIR</span>{/if}</span>
          {#if lv != null}
            <span class="level" title={Object.keys(mixer?.onAir ?? {}).length ? 'On-air level (from the device)' : mixer?.sides[n] ? 'Channel fader × crossfader' : 'Channel fader'}>
              <span style:height="{Math.round(lv * 100)}%"></span>
            </span>
          {/if}
          <span class="state">{!s?.loaded ? '' : s.playing ? '▶' : '❚❚'}</span>
          <div class="names">
            <div class="title">{s?.loaded ? s.title || analysedOf(n, s)?.title || '(no title)' : 'no track loaded'}</div>
            <div class="artist">{s?.loaded ? s.artist || analysedOf(n, s)?.artist || '' : ''}</div>
          </div>
          <div class="bands" title="Show or hide a band (this deck)" style:visibility={threeBands[n] === false ? 'hidden' : 'visible'}>
            {#each BAND_NAMES as name, b (name)}
              <button class:off={bandsOn[n]?.[b] === false} style="--c:{mix(T, b)}" onclick={() => toggleBand(n, b)}>{name}</button>
            {/each}
          </div>
          <div class="shift" title="Move the bar lines (which beat is 1) by one beat; remembered per track. The clock (MIDI, Resync) follows on the next bar start.">
            <span class="lbl">bars</span>
            <button onclick={() => shiftBars(n, -1)} aria-label="Bar lines one beat earlier">◀</button>
            <b class:moved={(shifts[n] ?? 0) !== 0}>{(shifts[n] ?? 0) > 0 ? '+' : ''}{shifts[n] ?? 0}</b>
            <button onclick={() => shiftBars(n, 1)} aria-label="Bar lines one beat later">▶</button>
          </div>
          {#if deckClock && (clk?.deck === n || (clk?.deck == null && clk?.next === n))}
            <span class="use-clock on" title="The app's clock runs on this deck">CLOCK</span>
          {:else}
            <button class="mini use-clock" disabled={view?.source === 'off'} onclick={() => app.useDeckClock(n)}
              title="The sequencer and the MIDI outputs follow this deck, from its next bar start">Use as clock</button>
          {/if}
          <div class="nums">
            <div><span>time </span><b bind:this={els[n].time}>–</b></div>
            <div><span>bar </span><b bind:this={els[n].bar}>–</b></div>
            <div><span>BPM </span><b bind:this={els[n].bpm}>–</b> <span bind:this={els[n].pitch}></span></div>
          </div>
        </div>
        <div class="zoom-wrap">
          <canvas class="zoom" class:grip={tagging === n && gripHover} bind:this={els[n].zoom} onwheel={(e) => zoomWheel(e, n)}
            onpointerdown={(e) => zoomDown(e, n)} onpointermove={(e) => zoomMove(e, n)} onpointerup={zoomUp} onpointercancel={zoomUp}
            onpointerleave={() => (gripHover = false)}
            ondblclick={() => backToLive(n)}></canvas>
          {#if panned[n]}
            <button class="live" onclick={() => backToLive(n)} title="Follow the playhead again (L: all decks; double-click the view: this deck)">Back to live</button>
          {/if}
        </div>
        <canvas class="over" bind:this={els[n].over} onpointerdown={(e) => overPan(e, n)} onpointermove={(e) => overPan(e, n)}></canvas>
        <div class="note">
          <span class="txt">{notes[n] ?? ''}</span>
          {#if s?.loaded}
            {@const m = matchOf(n)}
            {@const e = entryOf(n)}
            {#if m && e}
              <span class="lib" title="Library entry ({BY[m.by]}); its sections and markers are shown">
                Library: {e.artist ? e.artist + ' – ' : ''}{e.title}
              </span>
              {@const al = aligns[n]}
              {#if al && !al.v && !al.err}
                <span class="lib off">comparing waveforms…</span>
              {:else if al?.v?.same}
                {@const diff = al.v.beat_offset == null ? 0 : al.v.beat_offset - m.beat_offset}
                <span class="lib ok" title="The player's waveform matches this entry's (score {al.v.score}; {Math.abs(al.v.offset_s) < 0.05 ? 'both start at the same time' : `the entry's audio is ${Math.abs(al.v.offset_s)} s ${al.v.offset_s > 0 ? 'later' : 'earlier'}`}){al.v.beat_phase != null && Math.abs(al.v.beat_phase) > 0.2 ? `. The two beat grids are ${al.v.beat_phase} beats apart: check the grid of one of them.` : ''}">✓ same waveform</span>
                {#if diff}
                  <button class="mini" onclick={() => applyAlign(n)}
                    title="By the waveforms, the entry's sections sit {Math.abs(diff)} beat{Math.abs(diff) === 1 ? '' : 's'} {diff > 0 ? 'later' : 'earlier'} on this track: move them there">Align {diff > 0 ? '+' : ''}{diff} beat{Math.abs(diff) === 1 ? '' : 's'}</button>
                {/if}
              {:else if al?.v}
                <span class="lib warn" title="The player's waveform doesn't look like this entry's (score {al.v.score}, same recording from {SAME}): probably another track or another mix">⚠ different waveform</span>
              {/if}
              {#if m.by === 'source' && linkable(n)}
                <button class="mini" onclick={() => unlink(n)} title="This track is not that library entry">Unlink</button>
              {/if}
            {:else}
              <span class="lib off">not in the library</span>
              {#if linkable(n)}
                <button class="mini" class:active={linking === n} onclick={() => openLink(n)}>Link to library entry…</button>
              {/if}
            {/if}
            <button class="mini" class:active={tagging === n} onclick={() => toggleTagging(n)}
              title="Mark sections and markers on this deck (keys I, O, M, 1–6). Saved to the track library{e ? '' : ' (a new entry for this track)'}.">Tag</button>
          {/if}
        </div>
        {#if tagging === n}
          {@const why = cantTag(n)}
          {@const a = (void annotRev, rt(n).annot)}
          {@const ss = sel?.kind === 'section' ? a?.sections[sel.i] : null}
          {@const sm = sel?.kind === 'marker' ? a?.markers[sel.i] : null}
          <div class="tagbar">
            <div class="labels" role="group" aria-label="Section label">
              {#each Tag.LABELS as l, i (l)}
                <button class:active={(ss?.label ?? label) === l} style="--c:{T.section[l]}" onclick={() => pickLabel(n, l)}
                  title={ss ? `Make the selected section ${l} (${i + 1})` : `Label for the next section (${i + 1})`}><kbd>{i + 1}</kbd> {l}</button>
              {/each}
            </div>
            <button class="mini" onclick={() => tagKey(n, 'in')} disabled={!!why} title="A section starts here (inside a section: split it)">I · section start</button>
            <button class="mini" onclick={() => tagKey(n, 'out')} disabled={!!why} title="The section ends here">O · section end</button>
            <button class="mini" onclick={() => tagKey(n, 'marker')} disabled={!!why} title="A marker here">M · marker</button>
            <button class="mini" onclick={() => autoStructure(n)} disabled={!!why || !rt(n).track?.overview}
              title="Find the sections in the player's waveform (replaces this track's sections; markers stay; Ctrl+Z undoes it)">Auto structure</button>
            <span class="sep"></span>
            {#if ss}
              <span class="what">{ss.label} · bars {barBeat(ss.start)} – {barBeat(ss.end)}</span>
              <button class="mini" onclick={() => removeSel(n)} title="Delete the section (Del)">Delete</button>
            {:else if sm && sel}
              {@const mi = sel.i}
              <input class="mlabel" placeholder="Marker label" value={sm.label} aria-label="Marker label"
                onchange={(ev) => setMarker(n, { label: (ev.currentTarget as HTMLInputElement).value })}
                onkeydown={(ev) => { if (ev.key === 'Enter' || ev.key === 'Escape') (ev.currentTarget as HTMLInputElement).blur(); }} />
              <span class="colours" role="group" aria-label="Marker colour">
                {#each Tag.MARKER_COLOURS as c (c)}
                  <button class:active={sm.colour === c} style:background={c} onclick={() => setMarker(n, { colour: c })} aria-label="Colour {c}"></button>
                {/each}
              </span>
              <span class="what">bar {barBeat(cur(n).markers[mi]?.beat ?? 0)}</span>
              <button class="mini" onclick={() => removeSel(n)} title="Delete the marker (Del)">Delete</button>
            {:else}
              <span class="what">{why ?? 'click a section or marker to change it; drag edges and markers'}</span>
            {/if}
            <span class="sep"></span>
            <button class="mini" onclick={() => undo(n)} disabled={!histLen[n]?.[0]} title="Undo (Ctrl+Z)">Undo</button>
            <button class="mini" onclick={() => undo(n, true)} disabled={!histLen[n]?.[1]} title="Redo (Ctrl+Shift+Z)">Redo</button>
          </div>
        {/if}
        {#if linking === n}
          <div class="linker">
            <input type="search" placeholder="Search the library" bind:value={linkFilter} aria-label="Search the library" />
            <div class="list">
              {#each filtered as e (e.id)}
                <button onclick={() => link(n, e.id)} title={e.sources.find((x) => x.kind === 'file')?.path ?? ''}>
                  <b>{e.title}</b> <span>{e.artist}</span> <span class="dur">{e.duration_s ? fmtTime(e.duration_s) : ''}</span>
                </button>
              {:else}
                <p>{app.library?.entries.length ? 'No entry matches.' : 'The library is empty.'}</p>
              {/each}
            </div>
            <div class="import" title="The stem tagger's folder: each WAV with its .detected.json (and .labels.json) becomes an entry">
              <input placeholder="Import a stem tagger folder, e.g. C:\Users\…\Music\samples" bind:value={importFolder} aria-label="Stem tagger folder" />
              <button class="mini" onclick={importTagger} disabled={!importFolder.trim()}>Import</button>
            </div>
          </div>
        {/if}
      </section>
    {/each}
  </div>
</div>

<style>
  .decks-tab { flex: 1 1 auto; min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 12px 14px; }
  .decks-head { display: flex; align-items: center; gap: 10px; }
  .pl-player { display: flex; align-items: center; gap: 6px; color: var(--muted); font-size: 12px; }
  .decks-head > :not(.help) { flex: none; }
  .decks-head h2 { margin: 0; font-size: 15px; color: var(--text); font-family: var(--font-head); text-transform: var(--head-case); letter-spacing: var(--label-ls); }
  .status { padding: 2px 8px; border-radius: var(--radius-pill); background: var(--control); color: var(--muted); font-size: 12px; }
  .status.on { background: var(--ok-bg); color: var(--ok-text); }
  .status.lost { background: var(--err-bg); color: var(--err-text); border: 1px solid var(--err-line); }
  .help { flex: 0 1 auto; min-width: 200px; max-width: 640px; margin-left: auto; padding: 3px 8px; border: 1px solid var(--line-soft);
    border-radius: var(--radius-sm); background: var(--surface); color: var(--faint); font-size: 11px; line-height: 1.35; }
  .btn { font: inherit; font-size: 12px; padding: 2px 10px; border-radius: var(--radius-pill); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); }
  .btn.active { background: var(--accent-bg); color: var(--accent-text); border-color: var(--accent-line); }
  .btn.connect { min-width: 96px; font-weight: 600; }
  .off-note { margin: 0; color: var(--muted); font-size: 13px; max-width: 760px; }

  .legend { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 6px 28px; padding: 10px 12px; background: var(--panel); border: 1px solid var(--line-soft); border-radius: var(--radius); font-size: 12px; color: var(--text-2); }
  .legend h3 { grid-column: 1 / -1; margin: 4px 0 0; font-size: 12px; color: var(--muted); font-weight: 600; }
  .legend .item { display: flex; align-items: center; gap: 8px; }
  .legend .wide { grid-column: 1 / -1; color: var(--muted); }
  .sw { width: 34px; height: 14px; border-radius: 2px; flex: none; position: relative; background: #0f1114; }
  .sw.line { background: #4a5059; }
  .sw.line > span { position: absolute; top: 0; bottom: 0; }

  /* The decks fill the tab: the zoom view takes the height that is left (two stacked, or a 2×2 grid). */
  .decks { display: flex; flex-direction: column; gap: 10px; flex: 1 1 auto; }
  .decks.grid { display: grid; grid-template-columns: 1fr 1fr; grid-auto-rows: 1fr; }
  .deck { background: var(--panel); border: 1px solid var(--line-soft); border-radius: var(--radius); overflow: hidden; min-width: 0; display: flex; flex-direction: column; flex: 1 1 auto; }
  .deck > * { flex: none; }
  .deck > .zoom-wrap { flex: 1 1 auto; display: flex; flex-direction: column; min-height: 170px; }
  .grid .deck > .zoom-wrap { min-height: 130px; }
  /* An empty deck keeps its size (nothing jumps when tracks change); only the header is dimmed. */
  .deck.empty .info { opacity: .55; }
  .info { display: flex; align-items: center; gap: 12px; padding: 8px 10px; }
  .badge { font-weight: 700; color: var(--muted); width: 56px; flex: none; font-family: var(--font-label); letter-spacing: var(--label-ls); }
  .state { width: 18px; text-align: center; color: var(--text-2); flex: none; }
  .names { min-width: 0; flex: 1 1 auto; }
  .title { font-size: 15px; font-weight: 600; height: 20px; line-height: 20px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--text); }
  .artist { color: var(--muted); height: 17px; line-height: 17px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bands { display: flex; gap: 4px; flex: none; }
  .bands button { font: inherit; font-size: 11px; padding: 2px 8px; border-radius: 10px; cursor: pointer; color: #111; border: 1px solid transparent; background: var(--c); }
  .club .bands button { color: var(--text); }
  .bands button.off { background: transparent; color: var(--faint); border-color: var(--line-strong); text-decoration: line-through; }
  .shift { display: flex; align-items: center; gap: 4px; color: var(--muted); font-size: 12px; flex: none; }
  .clock-bar { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; }
  .clock-bar .lbl { color: var(--muted); }
  .clock-on { color: var(--accent-text); white-space: nowrap; }
  .use-clock { flex: none; }
  .use-clock.on { font-size: 10px; font-weight: 700; padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent-bg); color: var(--accent-text); border: 1px solid var(--accent-line); }
  .shift button { font: inherit; font-size: 12px; padding: 1px 7px; border-radius: var(--radius-sm); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); }
  .shift b { min-width: 22px; text-align: center; color: var(--text); font-weight: 600; }
  .shift b.moved { color: var(--fade); }
  .nums { display: flex; gap: 16px; font-variant-numeric: tabular-nums; white-space: nowrap; font-family: var(--mono); font-size: 12px; flex: none; }
  .nums b { font-weight: 600; color: var(--text); }
  .nums span { color: var(--muted); }
  .nums > div > span:first-child { margin-right: 5px; }
  canvas { display: block; width: 100%; background: #000; }
  canvas.zoom { flex: 1 1 auto; height: 170px; min-height: 0; cursor: grab; touch-action: none; }
  canvas.zoom:active { cursor: grabbing; }
  canvas.over { height: 56px; border-top: 1px solid var(--line-soft); cursor: pointer; touch-action: none; }
  .zoom-wrap { position: relative; }
  .live { position: absolute; top: 8px; right: 8px; font: inherit; font-size: 12px; padding: 3px 12px; border-radius: var(--radius-pill); cursor: pointer;
    background: var(--accent-bg); color: var(--accent-text); border: 1px solid var(--accent-line); }
  /* On air: the deck's frame and badge in the accent colour (no bright fill: the booth is dark). */
  .deck.on-air { border-color: var(--accent-line); box-shadow: inset 3px 0 0 var(--accent-line); }
  .deck.off-air .info { opacity: .7; }
  .badge { display: flex; flex-direction: column; gap: 2px; }
  .air { font-size: 10px; font-weight: 700; padding: 0 5px; border-radius: var(--radius-sm); background: var(--accent-bg); color: var(--accent-text); border: 1px solid var(--accent-line); width: max-content; }
  .level { width: 6px; height: 34px; flex: none; position: relative; background: var(--control); border: 1px solid var(--line-strong); border-radius: 2px; overflow: hidden; }
  .level > span { position: absolute; left: 0; right: 0; bottom: 0; background: var(--muted); }
  .on-air .level > span { background: var(--accent-line); }
  .xfader { display: flex; align-items: center; gap: 6px; color: var(--muted); font-size: 12px; }
  .xfader .track { position: relative; width: 90px; height: 8px; background: var(--control); border: 1px solid var(--line-strong); border-radius: var(--radius-pill); }
  .xfader .knob { position: absolute; top: -4px; width: 6px; height: 14px; margin-left: -3px; background: var(--text-2); border-radius: 2px; }
  .note { padding: 4px 10px 8px; color: var(--faint); font-size: 12px; height: 28px; line-height: 16px; white-space: nowrap; overflow: hidden; display: flex; align-items: center; gap: 10px; }
  .note .txt { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .note .lib { color: var(--text-2); overflow: hidden; text-overflow: ellipsis; }
  .note .lib.off { color: var(--faint); }
  .note .lib.ok { color: var(--ok-text); flex: none; }
  .note .lib.warn { color: var(--err-text); flex: none; }
  .mini { font: inherit; font-size: 11px; padding: 1px 8px; border-radius: var(--radius-pill); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); flex: none; }
  .mini.active { background: var(--accent-bg); color: var(--accent-text); border-color: var(--accent-line); }
  .mini:disabled { opacity: .5; cursor: default; }
  .linker { margin: 0 10px 10px; padding: 8px; background: var(--control); border: 1px solid var(--line-strong); border-radius: var(--radius); display: flex; flex-direction: column; gap: 6px; }
  .linker input { font: inherit; font-size: 12px; padding: 3px 8px; background: var(--panel); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); min-width: 0; }
  .linker .list { max-height: 180px; overflow: auto; display: flex; flex-direction: column; }
  .linker .list button { font: inherit; font-size: 12px; text-align: left; padding: 3px 6px; background: none; border: 0; color: var(--text-2); cursor: pointer; border-radius: var(--radius-sm); display: flex; gap: 8px; }
  .linker .list button:hover { background: var(--accent-bg); color: var(--accent-text); }
  .linker .list b { font-weight: 600; color: var(--text); }
  .linker .list .dur { margin-left: auto; font-family: var(--mono); color: var(--muted); }
  .linker .list p { margin: 4px 6px; color: var(--muted); font-size: 12px; }
  .linker .import { display: flex; gap: 6px; }
  .linker .import input { flex: 1 1 auto; }
  canvas.zoom.grip { cursor: ew-resize; }
  .tagbar { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; margin: 0 10px 10px; padding: 6px 8px; background: var(--control); border: 1px solid var(--line-strong); border-radius: var(--radius); font-size: 12px; color: var(--text-2); }
  .tagbar .labels { display: flex; gap: 3px; }
  .tagbar .labels button { font: inherit; font-size: 11px; padding: 1px 7px; border-radius: var(--radius-pill); cursor: pointer; background: transparent; color: var(--text-2); border: 1px solid var(--line-strong); box-shadow: inset 3px 0 0 var(--c); }
  .tagbar .labels button.active { background: var(--c); color: #fff; border-color: transparent; }
  .club .tagbar .labels button.active { color: var(--text); }
  .tagbar kbd { font-family: var(--mono); font-size: 10px; opacity: .7; }
  .tagbar .sep { width: 1px; height: 16px; background: var(--line-strong); }
  .tagbar .what { color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .tagbar .mlabel { font: inherit; font-size: 12px; padding: 1px 6px; width: 140px; background: var(--panel); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); }
  .tagbar .colours { display: flex; gap: 3px; }
  .tagbar .colours button { width: 14px; height: 14px; padding: 0; border-radius: 3px; border: 1px solid transparent; cursor: pointer; }
  .tagbar .colours button.active { border-color: var(--text); }
  /* Four decks: 2x2 (1 2 / 3 4), compact so both rows fit on one screen. */
  .grid .info { gap: 8px; flex-wrap: wrap; }
  .grid canvas.zoom { height: 130px; }
  /* Sized by the flex layout only: its drawing size follows its CSS size, so it must not size itself. */
  .deck > .zoom-wrap canvas.zoom { flex: 1 1 0; height: 0; }
  .grid .bands button { padding: 1px 5px; font-size: 10px; }
  .grid .shift .lbl { display: none; }
  .grid .nums { gap: 10px; }
</style>
