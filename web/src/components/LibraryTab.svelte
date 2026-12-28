<script lang="ts">
  // Audio Library tab (Ctrl+5, SPEC §17): the track library. Left: entries (search, filter, import, add a WAV, delete).
  // Right: the selected entry in the stem tagger's editor (lib/tagger.ts): waveform, kick/snare lanes, structure,
  // markers, kick patterns, playback with clicks; names, status, grid, analysis, sources, notes.
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import {
    BASES, LANES, MAIN_HEIGHT, MARKER_COLOURS, SECTION_COLOURS, STRUCTURE_LABELS, Tagger, noKicks,
    type Detected, type LaneName, type TaggerHooks,
  } from '../lib/tagger';
  import type { LibraryEntry, LibrarySource, SectionLabel } from '../lib/types';

  // ---- List ----
  let search = $state('');
  let statusFilter = $state<'all' | 'draft' | 'done' | 'audio' | 'deck'>('all');
  const all = $derived(app.library?.entries ?? []);
  const hasAudio = (e: LibraryEntry) => e.sources.some((s) => s.kind === 'file');
  const fromDeck = (e: LibraryEntry) => e.sources.some((s) => s.kind !== 'file');
  const shown = $derived.by(() => {
    const f = search.trim().toLowerCase();
    return all.filter((e) =>
      (!f || `${e.artist} ${e.title}`.toLowerCase().includes(f)) &&
      (statusFilter === 'all' || (statusFilter === 'audio' ? hasAudio(e) : statusFilter === 'deck' ? fromDeck(e) : e.status === statusFilter)));
  });
  let selectedId = $state<string | null>(null);
  const selected = $derived(all.find((e) => e.id === selectedId) ?? null);

  let importFolder = $state('');
  let addPath = $state('');
  let addBpm = $state('');
  let confirmDelete = $state<string | null>(null);
  function importTagger() {
    const folder = importFolder.trim();
    if (folder) app.send({ cmd: 'library_import', folder });
  }
  function addFile() {
    const path = addPath.trim().replace(/^"|"$/g, '');
    const bpm = parseFloat(addBpm);
    if (path) app.send({ cmd: 'library_add_file', path, ...(bpm > 0 ? { bpm } : {}) });
  }
  function remove(id: string) {
    if (confirmDelete !== id) { confirmDelete = id; return; }
    confirmDelete = null;
    if (selectedId === id) close();
    app.send({ cmd: 'library_delete', id });
  }

  // ---- Editor ----
  let tagger = $state.raw<Tagger | null>(null);
  /** Bumped when the editor's state changes (the Tagger is a plain object). */
  let rev = $state(0);
  let loadMsg = $state('');
  let msg = $state('');
  let msgErr = $state(false);
  let mainEl = $state<HTMLCanvasElement | null>(null);
  let overEl = $state<HTMLCanvasElement | null>(null);
  /** What was last loaded or saved for the selected entry (to notice newer versions from the library). */
  let seenKey = '';
  let seenRev = -1;
  let loadSeq = 0;
  const keyOf = (e: LibraryEntry) => JSON.stringify([e.title, e.artist, e.grid, e.sections, e.markers, e.status, e.notes, e.sources, e.duration_s]);

  const hooks: TaggerHooks = {
    changed: () => rev++,
    save: (e) => {
      seenKey = keyOf(e);
      app.send({ cmd: 'library_save', entry: e });
    },
    msg: (t, err = false) => { msg = t; msgErr = err; },
    sectionMenu: (k, t, at) => { secMenu = { k, t, x: at.x, y: at.y }; },
    markerMenu: (i, at) => { markMenu = { i, x: at.x, y: at.y }; },
  };

  async function fetchJson<T>(url: string): Promise<T | null> {
    const r = await fetch(url);
    return r.ok ? ((await r.json()) as T) : null;
  }
  function close() {
    tagger?.dispose();
    tagger = null;
    selectedId = null;
    secMenu = markMenu = null;
    pat = null;
  }
  async function select(id: string) {
    if (id === selectedId) return;
    close();
    selectedId = id;
    const seq = ++loadSeq;
    const e = all.find((x) => x.id === id);
    if (!e) return;
    seenKey = keyOf(e);
    seenRev = e.detected_rev ?? 0;
    if (!hasAudio(e)) { loadMsg = ''; return; }
    loadMsg = 'loading the audio…';
    try {
      const q = '?id=' + encodeURIComponent(id);
      const [full, det, audio] = await Promise.all([
        fetchJson<LibraryEntry>('/api/library/entry' + q),
        fetchJson<Detected>('/api/library/detected' + q),
        fetch('/api/library/audio' + q).then(async (r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(await r.text())))),
      ]);
      if (seq !== loadSeq) return;
      if (!full) throw new Error('the entry is gone');
      loadMsg = 'analysing the bands…';
      const t = await Tagger.load(hooks, full, det, audio);
      if (seq !== loadSeq) { t.dispose(); return; }
      tagger = t;
      loadMsg = '';
      msg = det ? (full.sections ? 'loaded' : 'starting from the detected structure') : 'not analysed yet: set the BPM and press Analyse';
      msgErr = false;
    } catch (err) {
      if (seq === loadSeq) loadMsg = 'could not load the audio: ' + (err instanceof Error ? err.message : String(err));
    }
  }
  // Canvases appear with the editor: attach them.
  $effect(() => {
    if (tagger && mainEl && overEl) tagger.attach(mainEl, overEl);
  });
  // A newer version from the library (Decks tab, analysis, another window): reload it into the editor.
  $effect(() => {
    const e = selected;
    if (!e) return;
    const key = keyOf(e), r = e.detected_rev ?? 0;
    if (key === seenKey && r === seenRev) return;
    const reDetect = r !== seenRev;
    seenKey = key;
    seenRev = r;
    const t = tagger;
    if (!t) return;
    const q = '?id=' + encodeURIComponent(e.id);
    void Promise.all([fetchJson<LibraryEntry>('/api/library/entry' + q), reDetect ? fetchJson<Detected>('/api/library/detected' + q) : Promise.resolve(t.detected)])
      .then(([full, det]) => { if (full && tagger === t) t.update(full, det); });
  });
  onDestroy(() => tagger?.dispose());

  /** Changes of entries without audio (or the entry's sources): saved straight away. */
  function editEntry(fn: (e: LibraryEntry) => LibraryEntry) {
    if (tagger) {
      tagger.flush();
      tagger.entry = fn(tagger.entry);
      seenKey = keyOf(tagger.entry);
      app.send({ cmd: 'library_save', entry: tagger.entry });
      rev++;
    } else if (selected) {
      const { detected_sections: _, detected_rev: __, ...e } = selected;
      const next = fn(e as LibraryEntry);
      app.send({ cmd: 'library_save', entry: next });
    }
  }
  /** The editor for the template: a new forwarding view on every change, so everything reading it updates (the
   *  Tagger itself is a plain object and stays the same object). */
  function T(): Tagger | null {
    void rev;
    const tg = tagger;
    if (!tg) return null;
    return new Proxy(tg, {
      get: (o, k) => { const v = Reflect.get(o, k, o); return typeof v === 'function' ? v.bind(o) : v; },
      set: (o, k, v) => Reflect.set(o, k, v, o),
    });
  }
  function setNames(title: string, artist: string) {
    if (tagger) tagger.setNames(title, artist);
    else editEntry((e) => ({ ...e, title, artist }));
  }
  function removeSource(i: number) {
    editEntry((e) => ({ ...e, sources: e.sources.filter((_, k) => k !== i) }));
  }
  const srcText = (s: LibrarySource) =>
    s.kind === 'file' ? s.path : s.kind === 'engine' ? `Denon: ${decodeURIComponent(s.uri)}` : `Pioneer: track ${s.track_id}${s.media ? ' on ' + s.media : ''}`;

  let analyseBpm = $state('');
  function analyse() {
    const id = selectedId;
    if (!id) return;
    tagger?.flush();
    const bpm = parseFloat(analyseBpm) || tagger?.grid()?.bpm || selected?.grid?.bpm;
    app.send({ cmd: 'library_analyse', id, ...(bpm ? { bpm } : {}) });
  }

  // ---- Popovers: section menu, kick pattern, marker ----
  let secMenu = $state<{ k: number; t: number; x: number; y: number } | null>(null);
  let markMenu = $state<{ i: number; x: number; y: number } | null>(null);
  let pat = $state<{ k: number; pat: string; x: number; y: number } | null>(null);
  function sectionAction(v: string, shift = false) {
    const m = secMenu, t = tagger;
    secMenu = null;
    if (!m || !t) return;
    if (v === 'pattern') {
      if (!t.grid()) { hooks.msg('set a beat grid first', true); return; }
      const s = t.structure()[m.k];
      const bars = s.kick_pattern ? s.kick_pattern.length / 8 : 4;
      pat = { k: m.k, pat: s.kick_pattern ?? t.patternFromKicks(s, bars), x: m.x, y: m.y };
      return;
    }
    t.sectionAction(m.k, v, m.t, shift);
  }
  function patLen(bars: number) {
    if (!pat) return;
    const p = pat.pat, n = bars * 8;
    pat.pat = Array.from({ length: n }, (_, i) => p[i % p.length]).join(''); // repeat or cut
  }
  function patToggle(k: number) {
    if (pat) pat.pat = pat.pat.slice(0, k) + (pat.pat[k] === 'x' ? '.' : 'x') + pat.pat.slice(k + 1);
  }
  function patApply(allSame: boolean) {
    if (pat && tagger) tagger.applyPatternTo(pat.k, pat.pat, allSame);
    pat = null;
  }
  const popStyle = (x: number, y: number, w = 220) => `left:${Math.max(4, Math.min(x, innerWidth - w - 8))}px;top:${Math.max(4, Math.min(y + 8, innerHeight - 320))}px`;

  // ---- Keys (the tagger's) ----
  function onKey(e: KeyboardEvent) {
    const t = tagger;
    if (!t || app.tab !== 'library' || app.prefsOpen || app.dialog) return;
    const el = e.target as HTMLElement;
    if (el.closest?.('input, select, textarea, [contenteditable]')) return;
    const k = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (k === 'z' || k === 'y')) {
      e.preventDefault();
      t.undo(k === 'y' || e.shiftKey);
      return;
    }
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    let done = true;
    if (k === ' ') t.toggle();
    else if (k === 'k') t.addAtPlayhead('kick');
    else if (k === 's') t.addAtPlayhead('snare');
    else if (k === 'b') t.breakAtPlayhead();
    else if (k === 'm') t.addMarker(t.now());
    else if (k === 'arrowleft' || k === 'arrowright') t.step((e.shiftKey ? 1 : 4) * (k === 'arrowleft' ? -1 : 1));
    else if (k === '+' || k === '=') t.zoom(0.7);
    else if (k === '-') t.zoom(1 / 0.7);
    else if (k === 'home') t.seek(0);
    else if (k === 'escape') { secMenu = markMenu = pat = null; }
    else done = false;
    if (done) e.preventDefault();
  }
  const fmt = (s: number) => `${Math.floor(s / 60)}:${(s % 60).toFixed(3).padStart(6, '0')}`;
  const SRC_BADGE = { file: 'WAV', engine: 'Denon', tcnet: 'Pioneer' } as const;
</script>

<svelte:window onkeydown={onKey} />

<div class="library-tab">
  <aside class="list">
    <div class="list-head">
      <h2>Audio Library</h2>
      <span class="count">{shown.length}{shown.length !== all.length ? ` of ${all.length}` : ''}</span>
    </div>
    <input type="search" placeholder="Search title or artist" bind:value={search} aria-label="Search the library" />
    <select class="pill-select" bind:value={statusFilter} aria-label="Filter">
      <option value="all">All tracks</option>
      <option value="draft">Draft</option>
      <option value="done">Done</option>
      <option value="audio">With audio</option>
      <option value="deck">Seen on a DJ deck</option>
    </select>
    <div class="entries" role="listbox" aria-label="Library entries">
      {#each shown as e (e.id)}
        <div class="entry" class:sel={e.id === selectedId} role="option" aria-selected={e.id === selectedId} tabindex="0"
          onclick={() => select(e.id)} onkeydown={(ev) => ev.key === 'Enter' && select(e.id)}>
          <div class="t">{e.title || '(no title)'}</div>
          <div class="a">{e.artist}</div>
          <div class="badges">
            <span class="st" class:done={e.status === 'done'}>{e.status === 'done' ? '✓ done' : 'draft'}</span>
            {#each [...new Set(e.sources.map((s) => s.kind))] as k (k)}<span class="src">{SRC_BADGE[k]}</span>{/each}
            {#if (e.sections ?? e.detected_sections)?.length}
              <span class="strip">{#each e.sections ?? e.detected_sections ?? [] as s, i (i)}<i style:background={SECTION_COLOURS[s.label]} style:flex={Math.max(0.5, s.end - s.start)}></i>{/each}</span>
            {/if}
          </div>
        </div>
      {:else}
        <p class="empty">{all.length ? 'Nothing matches.' : 'The library is empty: import a stem tagger folder or add a WAV below, or tag a track in the Decks tab.'}</p>
      {/each}
    </div>
    <div class="adders">
      <label title="The stem tagger's folder: each WAV with its .detected.json (and .labels.json) becomes an entry">
        <span>Import tagger folder</span>
        <span class="row"><input placeholder="C:\Users\…\Music\samples" bind:value={importFolder} />
          <button class="mini" onclick={importTagger} disabled={!importFolder.trim()}>Import</button></span>
      </label>
      <label title="A WAV file becomes an entry; with the BPM it is analysed straight away (stems-core)">
        <span>Add a WAV file</span>
        <span class="row"><input placeholder="C:\…\Artist - Title.wav" bind:value={addPath} />
          <input class="bpm" placeholder="BPM" bind:value={addBpm} inputmode="decimal" />
          <button class="mini" onclick={addFile} disabled={!addPath.trim()}>Add</button></span>
      </label>
    </div>
  </aside>

  <section class="editor">
    {#if !selected}
      <p class="hint">Pick a track on the left. Tracks with audio open in the tagger: waveform, kicks and snares, structure,
        markers, playback with clicks. Tracks seen only on a DJ deck show their sections and sources here; tag those in
        the Decks tab.</p>
    {:else}
      {@const t = T()}
      {@const e = t?.entry ?? selected}
      <div class="head">
        <input class="title-in" value={e.title} aria-label="Title" onchange={(ev) => setNames((ev.currentTarget as HTMLInputElement).value, e.artist)} />
        <input class="artist-in" value={e.artist} aria-label="Artist" placeholder="Artist" onchange={(ev) => setNames(e.title, (ev.currentTarget as HTMLInputElement).value)} />
        <select class="pill-select" aria-label="Status" value={t ? t.L.status : e.status}
          onchange={(ev) => { const v = (ev.currentTarget as HTMLSelectElement).value as 'draft' | 'done'; if (t) t.change((L) => { L.status = v; }); else editEntry((x) => ({ ...x, status: v })); }}>
          <option value="draft">draft</option><option value="done">done</option>
        </select>
        <span class="msg" class:err={msgErr}>{loadMsg || msg}</span>
        {#if confirmDelete === e.id}
          <button class="mini danger" onclick={() => remove(e.id)} title="The entry's folder goes to library/.trash (not deleted)">Really remove?</button>
          <button class="mini" onclick={() => (confirmDelete = null)}>Keep</button>
        {:else}
          <button class="mini" onclick={() => remove(e.id)} title="Remove from the library (its folder goes to library/.trash)">Remove…</button>
        {/if}
      </div>

      {#if t}
        <div class="tagbar">
          <button class="btn" onclick={() => t.toggle()} title="Space">{t.playing ? '❚❚ Pause' : '▶ Play'}</button>
          <span class="time">{fmt(t.now())}</span>
          <span class="sep"></span>
          <label>BPM <input type="number" step="0.01" min="40" max="250" value={t.grid()?.bpm ?? ''}
            onchange={(ev) => t.setGrid(+(ev.currentTarget as HTMLInputElement).value, t.grid()?.beat_s ?? 0)} /></label>
          <label>Beat at <input type="number" step="0.001" value={t.grid()?.beat_s.toFixed(3) ?? ''}
            onchange={(ev) => t.setGrid(t.grid()?.bpm ?? 120, +(ev.currentTarget as HTMLInputElement).value)} /> s</label>
          <button class="mini" onclick={() => t.grid() && t.setGrid(t.grid()!.bpm, t.grid()!.beat_s - 0.005)} title="Move the grid 5 ms earlier">◀ 5 ms</button>
          <button class="mini" onclick={() => t.grid() && t.setGrid(t.grid()!.bpm, t.grid()!.beat_s + 0.005)} title="Move the grid 5 ms later">5 ms ▶</button>
          <button class="mini" onclick={() => t.autoGrid()} disabled={!t.detected} title="Back to the detected grid">auto grid</button>
          <button class="mini" onclick={() => t.resetStructure()} disabled={!t.L.structure || !t.detected?.structure} title="Drop your structure edits, back to the detected structure">auto structure</button>
          <span class="sep"></span>
          <label>Snap <select bind:value={t.snap} onchange={() => rev++}><option value="onset">to attack</option><option value="grid">to grid</option><option value="off">off</option></select></label>
          {#each LANES as lane (lane)}
            {@const L = t.L.lanes[lane as LaneName]}
            <label>{lane === 'kick' ? 'Kick' : 'Snare'} from
              <select value={L.base} onchange={(ev) => { const v = (ev.currentTarget as HTMLSelectElement).value; t.change((x) => { x.lanes[lane as LaneName].base = v; }); }}>
                {#each t.detected ? BASES[lane as LaneName] : ['none'] as o (o)}<option>{o}</option>{/each}
              </select></label>
            <label><input type="checkbox" checked={L.complete} onchange={(ev) => { const v = (ev.currentTarget as HTMLInputElement).checked; t.change((x) => { x.lanes[lane as LaneName].complete = v; }); }} /> {lane}s complete</label>
          {/each}
          <span class="sep"></span>
          <label><input type="checkbox" checked={t.clickKick} onchange={(ev) => { t.clickKick = (ev.currentTarget as HTMLInputElement).checked; }} /> kick clicks</label>
          <label><input type="checkbox" checked={t.clickSnare} onchange={(ev) => { t.clickSnare = (ev.currentTarget as HTMLInputElement).checked; }} /> snare clicks</label>
          <label>Music <input type="range" min="0" max="1" step="0.05" value={t.volume} oninput={(ev) => t.setVolume(+(ev.currentTarget as HTMLInputElement).value)} /></label>
          <label>Compare <select value={t.compare} onchange={(ev) => { t.compare = (ev.currentTarget as HTMLSelectElement).value; t.draw(); }}>
            {#each ['none', ...t.autoLanes()] as o (o)}<option>{o}</option>{/each}</select></label>
        </div>
        <canvas class="over" bind:this={overEl}></canvas>
        <canvas class="main" bind:this={mainEl} style:height="{MAIN_HEIGHT}px"></canvas>
        <div class="help">
          <b>Kick / snare lane:</b> click = add (snapped) or remove the marker under the mouse; click a crossed-out one to bring it back; Shift+click = add without snap;
          Ctrl+drag = remove all in the range; Ctrl+Shift+drag = bring the auto ones back.
          <b>Structure lane:</b> drag an edge = move it (eighth notes; Shift: bars); drag inside = mark a break; click a section = label, no kicks, kick pattern, split, merge.
          <b>Waveform:</b> click = seek, drag = scroll, wheel = zoom; click a marker to edit it, drag it to move it.
          <b>Keys:</b> Space play/pause · K / S kick / snare at the playhead · B break start/end · M marker · ←/→ one bar (Shift: one beat) · +/− zoom · Home · Ctrl+Z / Ctrl+Y undo / redo. Saved automatically.
        </div>
      {:else if loadMsg}
        <p class="hint">{loadMsg}</p>
      {:else}
        <p class="hint">No audio file: this entry was made on a DJ deck. Its sections and markers are on the device's beats;
          change them in the Decks tab (Tag).</p>
        {#if (e.sections ?? e.detected_sections)?.length}
          <div class="secs">
            {#each e.sections ?? e.detected_sections ?? [] as s, i (i)}
              <span style:background={SECTION_COLOURS[s.label]}>{s.label} · bars {Math.floor(s.start / 4) + 1}–{Math.floor(s.end / 4) + 1}</span>
            {/each}
          </div>
        {/if}
      {/if}

      <div class="lower">
        <div class="analyse">
          <h3>Analysis</h3>
          {#if hasAudio(e)}
            <p>Finds the beat phase, kicks, snares, hats and the structure in the audio (stems-core). It needs the tempo.</p>
            <span class="row">
              <input class="bpm" placeholder={String(t?.grid()?.bpm ?? e.grid?.bpm ?? 'BPM')} bind:value={analyseBpm} inputmode="decimal" aria-label="BPM for the analysis" />
              <button class="mini" onclick={analyse}>Analyse</button>
            </span>
          {:else}
            <p>Needs an audio file.</p>
          {/if}
        </div>
        <div class="sources">
          <h3>Sources</h3>
          {#each e.sources as s, i (i)}
            <div class="source">
              <span class="src">{SRC_BADGE[s.kind]}</span>
              <span class="path" title={srcText(s)}>{srcText(s)}</span>
              {#if s.kind !== 'file'}<span class="off" title="Entry beat = this source's beat + offset">offset {s.beat_offset > 0 ? '+' : ''}{s.beat_offset}</span>{/if}
              <button class="mini" onclick={() => removeSource(i)} title="This entry is not that track (unlink)">Remove</button>
            </div>
          {:else}
            <p>None: found by title, artist and length only.</p>
          {/each}
        </div>
        <div class="notes">
          <h3>Notes</h3>
          <textarea placeholder="Notes on this track (kick pattern, unusual parts, tempo changes …)" value={t ? t.L.notes : e.notes}
            oninput={(ev) => { const v = (ev.currentTarget as HTMLTextAreaElement).value; if (t) t.change((L) => { L.notes = v; }); }}
            onchange={(ev) => { if (!t) { const v = (ev.currentTarget as HTMLTextAreaElement).value; editEntry((x) => ({ ...x, notes: v })); } }}></textarea>
        </div>
      </div>
    {/if}
  </section>
</div>

{#if secMenu && tagger}
  {@const s = tagger.structure()[secMenu.k]}
  {#if s}
    <div class="pop" style={popStyle(secMenu.x, secMenu.y)} role="menu">
      {#each STRUCTURE_LABELS as l (l)}
        <button role="menuitem" class:on={s.label === l} onclick={() => sectionAction(l)}><i style:background={SECTION_COLOURS[l]}></i>{l}</button>
      {/each}
      <hr />
      <button role="menuitem" onclick={() => sectionAction('nokicks')}>{noKicks(s) ? '☑' : '☐'} no kicks</button>
      <button role="menuitem" onclick={() => sectionAction('pattern')}>♪ kick pattern…</button>
      <button role="menuitem" onclick={(ev) => sectionAction('split', ev.shiftKey)}>✂ split here</button>
      {#if secMenu.k > 0}<button role="menuitem" onclick={() => sectionAction('merge')}>⇤ merge into previous</button>{/if}
      <hr />
      <button role="menuitem" onclick={() => (secMenu = null)}>close</button>
    </div>
  {/if}
{/if}

{#if markMenu && tagger}
  {@const i = markMenu.i}
  {@const m = (void rev, tagger.L.markers[i])}
  {#if m}
    <div class="pop" style={popStyle(markMenu.x, markMenu.y)} role="dialog" aria-label="Marker">
      <input placeholder="Marker label" value={m.label} aria-label="Marker label"
        onchange={(ev) => tagger?.setMarker(i, { label: (ev.currentTarget as HTMLInputElement).value })}
        onkeydown={(ev) => { if (ev.key === 'Enter') (ev.currentTarget as HTMLInputElement).blur(); if (ev.key === 'Escape') markMenu = null; }} />
      <span class="colours">
        {#each MARKER_COLOURS as c (c)}<button class:on={m.colour === c} style:background={c} aria-label="Colour {c}" onclick={() => tagger?.setMarker(i, { colour: c })}></button>{/each}
      </span>
      <span class="row">
        <button class="mini" onclick={() => { tagger?.removeMarker(i); markMenu = null; }}>Delete</button>
        <button class="mini" onclick={() => (markMenu = null)}>Close</button>
      </span>
    </div>
  {/if}
{/if}

{#if pat && tagger}
  {@const s = tagger.structure()[pat.k]}
  <div class="pop pattern" style={popStyle(pat.x, pat.y, 330)} role="dialog" aria-label="Kick pattern">
    <span class="row"><b>Kick pattern: {s?.label} {s?.bars} bars</b>
      <label>Length <select value={String(pat.pat.length / 8)} onchange={(ev) => patLen(+(ev.currentTarget as HTMLSelectElement).value)}>
        <option value="1">1 bar</option><option value="2">2 bars</option><option value="4">4 bars</option><option value="8">8 bars</option></select></label></span>
    {#each Array.from({ length: pat.pat.length / 8 }, (_, b) => b) as b (b)}
      <div class="prow"><span>bar {b + 1}</span>
        {#each Array.from({ length: 8 }, (_, i) => i) as i (i)}
          {@const k = b * 8 + i}
          <button class="step" class:beat={i % 2 === 0} class:on={pat.pat[k] === 'x'} class:gap={i === 4} onclick={() => patToggle(k)}>{i % 2 ? '&' : i / 2 + 1}</button>
        {/each}
      </div>
    {/each}
    <span class="row">
      <button class="mini" onclick={() => { if (pat && tagger && s) pat.pat = tagger.patternFromKicks(s, pat.pat.length / 8); }} title="Read the pattern from the kicks at the start of the section">from kicks</button>
      <button class="mini" onclick={() => { if (pat) pat.pat = '.'.repeat(pat.pat.length); }}>clear</button>
      <button class="mini" onclick={() => patApply(false)}>apply to section</button>
      <button class="mini" onclick={() => patApply(true)}>apply to all "{s?.label}" sections</button>
      <button class="mini" onclick={() => (pat = null)}>close</button>
    </span>
  </div>
{/if}

<style>
  .library-tab { flex: 1 1 auto; min-height: 0; display: grid; grid-template-columns: 300px 1fr; }
  .list { display: flex; flex-direction: column; gap: 8px; padding: 12px; border-right: 1px solid var(--line-soft); min-height: 0; background: var(--panel); }
  .list-head { display: flex; align-items: baseline; gap: 8px; }
  .list-head h2 { margin: 0; font-size: 15px; color: var(--text); font-family: var(--font-head); text-transform: var(--head-case); letter-spacing: var(--label-ls); }
  .count { color: var(--faint); font-size: 12px; }
  input, select, textarea { font: inherit; font-size: 12px; padding: 3px 7px; background: var(--control); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); min-width: 0; }
  .entries { flex: 1 1 auto; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .entry { padding: 5px 8px; border-radius: var(--radius-sm); cursor: pointer; border: 1px solid transparent; }
  .entry:hover { background: var(--control); }
  .entry.sel { background: var(--accent-bg); border-color: var(--accent-line); }
  .entry .t { color: var(--text); font-weight: 600; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .entry .a { color: var(--muted); font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .badges { display: flex; gap: 4px; align-items: center; margin-top: 3px; }
  .st, .src { font-size: 10px; padding: 0 5px; border-radius: var(--radius-sm); border: 1px solid var(--line-strong); color: var(--muted); }
  .st.done { color: var(--ok-text); background: var(--ok-bg); border-color: transparent; }
  .strip { display: flex; flex: 1 1 auto; height: 5px; gap: 1px; min-width: 30px; }
  .strip i { display: block; height: 100%; }
  .empty, .hint { color: var(--muted); font-size: 13px; max-width: 640px; }
  .adders { display: flex; flex-direction: column; gap: 8px; border-top: 1px solid var(--line-soft); padding-top: 8px; }
  .adders label { display: flex; flex-direction: column; gap: 3px; color: var(--muted); font-size: 12px; }
  .row { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1 1 auto; }
  input.bpm { width: 62px; flex: none; }
  .mini { font: inherit; font-size: 11px; padding: 2px 9px; border-radius: var(--radius-pill); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); flex: none; }
  .mini:disabled { opacity: .5; cursor: default; }
  .mini.danger { color: var(--err-text); border-color: var(--err-line); }
  .btn { font: inherit; font-size: 12px; padding: 2px 10px; border-radius: var(--radius-pill); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); }

  .editor { min-width: 0; min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 0; padding: 10px 12px; }
  .head { display: flex; gap: 8px; align-items: center; padding-bottom: 8px; flex-wrap: wrap; }
  .title-in { font-size: 15px; font-weight: 600; width: 320px; }
  .artist-in { width: 220px; }
  .msg { color: var(--muted); font-size: 12px; margin-left: auto; }
  .msg.err { color: var(--err-text); }
  .tagbar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 6px 8px; background: var(--panel); border: 1px solid var(--line-soft); border-bottom: 0; border-radius: var(--radius) var(--radius) 0 0; font-size: 12px; color: var(--muted); }
  .tagbar label { display: inline-flex; gap: 4px; align-items: center; }
  .tagbar input[type='number'] { width: 76px; }
  .time { font-family: var(--mono); color: var(--text); min-width: 76px; }
  .sep { width: 1px; height: 18px; background: var(--line-strong); }
  canvas { display: block; width: 100%; background: #15171a; }
  canvas.over { height: 56px; border-left: 1px solid var(--line-soft); border-right: 1px solid var(--line-soft); cursor: pointer; }
  canvas.main { border: 1px solid var(--line-soft); cursor: crosshair; }
  .help { padding: 6px 2px; color: var(--faint); font-size: 12px; line-height: 1.5; }
  .help b { color: var(--text-2); font-weight: 600; }
  .secs { display: flex; flex-wrap: wrap; gap: 4px; }
  .secs span { font-size: 11px; padding: 2px 6px; border-radius: var(--radius-sm); color: #fff; }
  .lower { display: grid; grid-template-columns: minmax(200px, 1fr) minmax(260px, 1.5fr) minmax(220px, 1.5fr); gap: 12px; margin-top: 8px; }
  .lower h3 { margin: 0 0 4px; font-size: 12px; color: var(--muted); font-weight: 600; }
  .lower p { margin: 0 0 6px; color: var(--faint); font-size: 12px; }
  .source { display: flex; gap: 6px; align-items: center; font-size: 12px; margin-bottom: 3px; }
  .source .path { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-2); }
  .source .off { color: var(--muted); font-family: var(--mono); font-size: 11px; }
  .notes textarea { width: 100%; height: 70px; resize: vertical; }

  .pop { position: fixed; z-index: 30; display: flex; flex-direction: column; gap: 4px; padding: 8px; min-width: 200px; background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius); box-shadow: 0 6px 24px rgba(0,0,0,.5); font-size: 12px; }
  .pop > button { font: inherit; text-align: left; padding: 3px 8px; background: none; border: 0; color: var(--text-2); cursor: pointer; border-radius: var(--radius-sm); display: flex; gap: 8px; align-items: center; }
  .pop > button:hover { background: var(--accent-bg); color: var(--accent-text); }
  .pop > button.on { color: var(--text); font-weight: 600; }
  .pop > button i { width: 10px; height: 10px; border-radius: 2px; display: inline-block; }
  .pop hr { border: 0; border-top: 1px solid var(--line-soft); margin: 2px 0; width: 100%; }
  .colours { display: flex; gap: 4px; }
  .colours button { width: 16px; height: 16px; padding: 0; border-radius: 3px; border: 1px solid transparent; cursor: pointer; }
  .colours button.on { border-color: var(--text); }
  .pattern .prow { display: flex; align-items: center; gap: 2px; }
  .pattern .prow span { width: 44px; color: var(--muted); font-size: 11px; }
  .step { width: 22px; height: 22px; padding: 0; border: 1px solid var(--line-strong); background: var(--control); border-radius: 3px; color: var(--muted); font-size: 9px; cursor: pointer; }
  .step.beat { border-color: var(--muted); }
  .step.on { background: #ff8a3d; border-color: #ff8a3d; color: #111; }
  .step.gap { margin-left: 6px; }
</style>
