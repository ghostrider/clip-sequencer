<script lang="ts">
  // Video Library tab (Ctrl+2, SPEC §19). Left: library folders, scan, folder tree, tags. Centre: search, filters and
  // the clip grid (virtualised; moving across a card shows its screenshots). Right: the selected clip(s): large
  // screenshots, details, tags, status, rating, notes. Cards drag into Resolume like files from Explorer (desktop app).
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import type { VlibClip } from '../lib/types';
  import { copyText } from '../lib/secure';
  import NameTagsDialog from './NameTagsDialog.svelte';
  import MakeLoopDialog from './MakeLoopDialog.svelte';
  import Dialog from './Dialog.svelte';
  import {
    LENGTHS, NO_FILTERS, RESOLUTIONS, SORTS, STATUSES, buildTree, codecs, fmtDuration, fmtSize, matches, middleShot,
    parseTags, resLabel, scanProgress, sorted, tagCounts, thumbUrl, words, type Filters, type Place, type SortBy, type TreeNode,
  } from '../lib/vlib';

  const v = $derived(app.vlib);

  // ---- Clips: fetched when the list's revision changes (at most every 2 s while a scan runs) ----
  let clips = $state.raw<VlibClip[]>([]);
  let loadedRev = -1;
  let loading = false;
  let lastLoad = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  async function load() {
    timer = null;
    if (loading) return;
    loading = true;
    lastLoad = performance.now();
    try {
      const r = await fetch('/api/vlib/clips');
      if (r.ok) {
        const body: { rev: number; clips: VlibClip[] } = await r.json();
        loadedRev = body.rev;
        clips = body.clips;
      }
    } catch { /* the next revision tries again */ }
    loading = false;
    if (app.vlib && app.vlib.rev !== loadedRev) schedule();
  }
  function schedule() {
    if (timer || loading) return;
    const gap = app.vlib?.scan.running ? 2000 : 250;
    timer = setTimeout(load, Math.max(0, gap - (performance.now() - lastLoad)));
  }
  $effect(() => {
    const rev = v?.rev;
    if (rev != null && rev !== loadedRev) schedule();
  });
  onDestroy(() => { if (timer) clearTimeout(timer); });
  const byId = $derived(new Map(clips.map((c) => [c.id, c])));

  // ---- Filters ----
  let f = $state<Filters>(structuredClone(NO_FILTERS));
  let sortBy = $state<SortBy>('folder');
  const ws = $derived(words(f.text));
  const shown = $derived(sorted(clips.filter((c) => matches(c, f, ws)), sortBy));
  const tree = $derived(buildTree(v?.folders ?? [], clips));
  const allTags = $derived(tagCounts(clips));
  const codecList = $derived(codecs(clips));
  const filtered = $derived(
    f.must.length + f.not.length > 0 || f.text.trim() !== '' || f.length !== 'any' || f.res !== 'any' || f.codec !== '' ||
      f.alpha !== 'any' || f.status !== 'any' || f.rating > 0,
  );
  function clearFilters() {
    f = { ...structuredClone(NO_FILTERS), place: f.place };
  }
  /** The tag list: selected tags first, then those the filtered clips have, then the others (greyed). `n`: clips
   *  among those shown, `total`: in the whole library. */
  const tagList = $derived.by(() => {
    const inShown = new Map(tagCounts(shown));
    const rank = (t: string, n: number) => (f.must.includes(t) || f.not.includes(t) ? 0 : n > 0 ? 1 : 2);
    return allTags
      .map(([t, total]) => ({ t, total, n: inShown.get(t) ?? 0 }))
      .sort((a, b) => rank(a.t, a.n) - rank(b.t, b.n) || a.t.localeCompare(b.t));
  });
  const shownCount = $derived(shown.filter((c) => !c.missing).length);
  /** A click on a selected tag clears it; Alt+click switches must ↔ must not. */
  function toggleTag(t: string, exclude: boolean) {
    if (!exclude && (f.must.includes(t) || f.not.includes(t))) {
      f.must = f.must.filter((x) => x !== t);
      f.not = f.not.filter((x) => x !== t);
      return;
    }
    const [into, other] = exclude ? ['not', 'must'] as const : ['must', 'not'] as const;
    f[other] = f[other].filter((x) => x !== t);
    f[into] = f[into].includes(t) ? f[into].filter((x) => x !== t) : [...f[into], t];
  }
  const samePlace = (a: Place, b: Place) =>
    a.kind === b.kind && (a.kind !== 'folder' || (b.kind === 'folder' && a.root === b.root && a.dir === b.dir));
  let open = $state<Record<string, boolean>>({});
  const nodeKey = (n: TreeNode) => `${n.root}/${n.dir}`;

  // ---- Selection ----
  let selected = $state<Set<number>>(new Set());
  let anchor = $state<number | null>(null);
  const selClips = $derived(clips.filter((c) => selected.has(c.id)));
  function selectOnly(id: number) { selected = new Set([id]); anchor = id; }

  // ---- Make loop (SPEC §19.2) ----
  let loopFor = $state<VlibClip[] | null>(null);
  const job = $derived(v?.looping);
  /** When a job ends, its new clips are selected once they are in the list. */
  let selectNew = $state<number[] | null>(null);
  let wasRunning = false;
  $effect(() => {
    const running = !!job?.running;
    if (wasRunning && !running) {
      const made = (job?.results ?? []).flatMap((r) => (r.new_id != null ? [r.new_id] : []));
      if (made.length) selectNew = made;
    }
    wasRunning = running;
  });
  $effect(() => {
    if (selectNew && selectNew.every((id) => byId.has(id))) {
      selected = new Set(selectNew);
      anchor = selectNew[0];
      selectNew = null;
    }
  });
  const loopable = (cs: VlibClip[]) => cs.filter((c) => !c.missing && c.thumbs !== 2);
  function clickCard(e: MouseEvent, c: VlibClip) {
    if (e.shiftKey && anchor != null) {
      const a = shown.findIndex((x) => x.id === anchor), b = shown.findIndex((x) => x.id === c.id);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        const next = e.ctrlKey || e.metaKey ? new Set(selected) : new Set<number>();
        for (let i = lo; i <= hi; i++) next.add(shown[i].id);
        selected = next;
        return;
      }
    }
    if (e.ctrlKey || e.metaKey) {
      const next = new Set(selected);
      if (next.has(c.id)) next.delete(c.id); else next.add(c.id);
      selected = next;
      anchor = c.id;
      return;
    }
    selectOnly(c.id);
  }

  // ---- Grid: fixed card size, only the rows in view are drawn ----
  const GAP = 8;
  let cardW = $state(Number(localStorage.getItem('seq.vlibCard')) || 200);
  $effect(() => { localStorage.setItem('seq.vlibCard', String(cardW)); });
  const cardH = $derived(Math.round((cardW * 9) / 16) + 40);
  let gridEl = $state<HTMLDivElement | null>(null);
  let gridW = $state(800);
  let gridH = $state(600);
  let scrollTop = $state(0);
  const cols = $derived(Math.max(1, Math.floor((gridW - GAP + GAP) / (cardW + GAP))));
  const rows = $derived(Math.ceil(shown.length / cols));
  const first = $derived(Math.max(0, Math.floor(scrollTop / (cardH + GAP)) - 2));
  const last = $derived(Math.min(rows, Math.ceil((scrollTop + gridH) / (cardH + GAP)) + 2));
  const visible = $derived(shown.slice(first * cols, last * cols).map((c, i) => ({ c, i: first * cols + i })));
  $effect(() => {
    if (!gridEl) return;
    const ro = new ResizeObserver(() => {
      if (!gridEl) return;
      gridW = gridEl.clientWidth - 2 * GAP;
      gridH = gridEl.clientHeight;
    });
    ro.observe(gridEl);
    return () => ro.disconnect();
  });
  // A new search or folder starts at the top.
  $effect(() => {
    void ws; void f.place; void f.must.length; void f.not.length; void sortBy;
    if (gridEl) { gridEl.scrollTop = 0; scrollTop = 0; }
  });
  const pos = (i: number) => ({ x: GAP + (i % cols) * (cardW + GAP), y: GAP + Math.floor(i / cols) * (cardH + GAP) });

  // Hover: which screenshot a card shows (by where the pointer is across it).
  let hover = $state<{ id: number; n: number } | null>(null);
  function scrub(e: PointerEvent, c: VlibClip) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const n = Math.min(c.shots, Math.max(1, 1 + Math.floor((c.shots * (e.clientX - r.left)) / r.width)));
    if (hover?.id !== c.id || hover.n !== n) hover = { id: c.id, n };
  }

  // Pointer on the grid: a card (click, or drag out into Resolume) or the empty grid (a selection frame).
  let press: { x: number; y: number; id: number | null; dragged: boolean } | null = null;
  let frame = $state<{ x0: number; y0: number; x1: number; y1: number; base: Set<number> } | null>(null);
  function gridPoint(e: PointerEvent) {
    const r = gridEl!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top + gridEl!.scrollTop };
  }
  function down(e: PointerEvent) {
    if (e.button !== 0 || !gridEl) return;
    const card = (e.target as HTMLElement).closest<HTMLElement>('[data-id]');
    if (card) {
      press = { x: e.clientX, y: e.clientY, id: Number(card.dataset.id), dragged: false };
      return;
    }
    const p = gridPoint(e);
    const base = e.ctrlKey || e.metaKey || e.shiftKey ? new Set(selected) : new Set<number>();
    if (!(e.ctrlKey || e.metaKey || e.shiftKey)) selected = new Set();
    frame = { x0: p.x, y0: p.y, x1: p.x, y1: p.y, base };
    gridEl.setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (press && !press.dragged && (e.buttons & 1) && Math.hypot(e.clientX - press.x, e.clientY - press.y) > 6) {
      press.dragged = true;
      const id = press.id!;
      const ids = selected.has(id) ? shown.filter((c) => selected.has(c.id)).map((c) => c.id) : [id];
      if (!selected.has(id)) selectOnly(id);
      if (app.desktop) app.send({ cmd: 'vlib_drag', ids });
      return;
    }
    if (!frame) return;
    const p = gridPoint(e);
    frame = { ...frame, x1: p.x, y1: p.y };
    const [xa, xb] = [Math.min(frame.x0, frame.x1), Math.max(frame.x0, frame.x1)];
    const [ya, yb] = [Math.min(frame.y0, frame.y1), Math.max(frame.y0, frame.y1)];
    const next = new Set(frame.base);
    const r0 = Math.max(0, Math.floor((ya - GAP) / (cardH + GAP))), r1 = Math.min(rows - 1, Math.floor((yb - GAP) / (cardH + GAP)));
    for (let r = r0; r <= r1; r++) {
      for (let col = 0; col < cols; col++) {
        const i = r * cols + col;
        if (i >= shown.length) break;
        const { x, y } = pos(i);
        if (x < xb && x + cardW > xa && y < yb && y + cardH > ya) next.add(shown[i].id);
      }
    }
    selected = next;
  }
  function up(e: PointerEvent) {
    if (press && !press.dragged && press.id != null) {
      const c = byId.get(press.id);
      if (c) clickCard(e, c);
    }
    press = null;
    frame = null;
  }

  function keys(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (app.prefsOpen || app.dialog || t.closest('input, select, textarea, [contenteditable]')) return;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      selected = new Set(shown.map((c) => c.id));
    } else if (e.key === 'Escape') {
      selected = new Set();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchEl?.focus();
    }
  }
  let searchEl = $state<HTMLInputElement | null>(null);

  // ---- Folders, scan, ffmpeg ----
  let addPath = $state('');
  let confirmRemove = $state<number | null>(null);
  let ffmpegEdit = $state(false);
  let ffmpegPath = $state('');
  function addFolder() {
    const path = addPath.trim();
    if (!path) return;
    app.send({ cmd: 'vlib_add_folder', path });
    addPath = '';
  }
  function removeFolder(id: number) {
    if (confirmRemove !== id) { confirmRemove = id; return; }
    confirmRemove = null;
    app.send({ cmd: 'vlib_remove_folder', id });
    if (f.place.kind === 'folder' && f.place.root === id) f.place = { kind: 'all' };
  }
  const progress = $derived(scanProgress(v?.scan));

  // ---- Tags ----
  let nameTagsOpen = $state(false);
  let tagText = $state('');
  let tagEdit = $state<{ from: string; to: string } | null>(null);
  /** Tag waiting for the delete dialog, with the clips that have it. */
  let tagDelete = $state<{ tag: string; clips: number } | null>(null);
  function addTags(ids: number[]) {
    const add = parseTags(tagText);
    if (!add.length || !ids.length) return;
    app.send({ cmd: 'vlib_tag', ids, add });
    tagText = '';
  }
  function removeTag(ids: number[], t: string) {
    app.send({ cmd: 'vlib_tag', ids, remove: [t] });
  }
  function renameTag() {
    if (!tagEdit) return;
    const to = tagEdit.to.trim();
    if (to && to !== tagEdit.from) app.send({ cmd: 'vlib_tag_rename', from: tagEdit.from, to });
    tagEdit = null;
  }
  function deleteTag(t: string) {
    tagDelete = null;
    app.send({ cmd: 'vlib_tag_delete', tag: t });
    f.must = f.must.filter((x) => x !== t);
    f.not = f.not.filter((x) => x !== t);
  }
  /** Tags of the selection with how many selected clips have each. */
  const selTags = $derived.by(() => {
    const m = new Map<string, number>();
    for (const c of selClips) for (const t of c.tags) m.set(t, (m.get(t) ?? 0) + 1);
    return [...m].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  });

  // ---- Inspector ----
  const one = $derived(selClips.length === 1 ? selClips[0] : null);
  let shot = $state(1);
  let notes = $state('');
  let notesFor = -1;
  $effect(() => {
    if (one && one.id !== notesFor) { notesFor = one.id; notes = one.notes ?? ''; shot = middleShot(one); }
    else if (one && shot > one.shots) shot = middleShot(one);
  });
  function saveNotes() {
    if (one && notes !== (one.notes ?? '')) app.send({ cmd: 'vlib_set', ids: [one.id], notes });
  }
  const ids = () => selClips.map((c) => c.id);
  function setRating(r: number) {
    const all = selClips.every((c) => c.rating === r);
    app.send({ cmd: 'vlib_set', ids: ids(), rating: all ? 0 : r });
  }
  let copied = $state(false);
  async function copyPath(c: VlibClip) {
    if (!(await copyText(c.path))) return;
    copied = true;
    setTimeout(() => (copied = false), 1200);
  }
  const dirOf = (c: VlibClip) => {
    const root = v?.folders.find((r) => r.id === c.root)?.path ?? '';
    return c.dir ? `${root}\\${c.dir.replaceAll('/', '\\')}` : root;
  };
</script>

<svelte:window onkeydown={keys} />

{#snippet treeNode(n: TreeNode, depth: number)}
  {@const k = nodeKey(n)}
  {@const here: Place = { kind: 'folder', root: n.root, dir: n.dir }}
  <div class="node" class:sel={samePlace(f.place, here)} style:padding-left="{6 + depth * 12}px">
    {#if n.children.length}
      <button class="twisty" aria-label={open[k] ? 'Collapse' : 'Expand'} onclick={() => (open[k] = !open[k])}>{open[k] ? '▾' : '▸'}</button>
    {:else}<span class="twisty"></span>{/if}
    <button class="node-name" title={n.dir ? n.dir : (v?.folders.find((x) => x.id === n.root)?.path ?? n.name)} onclick={() => (f.place = here)}>{n.name}</button>
    <span class="n">{n.count}</span>
  </div>
  {#if open[k]}
    {#each n.children as ch (nodeKey(ch))}{@render treeNode(ch, depth + 1)}{/each}
  {/if}
{/snippet}

<section class="vlib">
  <!-- ---- Left ---- -->
  <aside class="side">
    <div class="list-head"><h2>Video Library</h2><span class="count">{v?.clips ?? 0} clips</span></div>
    {#if v?.error}<div class="err">{v.error}</div>{/if}

    <div class="block">
      <h3>Library folders</h3>
      {#each v?.folders ?? [] as fo (fo.id)}
        <div class="folder" class:gone={!fo.found} title={fo.found ? fo.path : `${fo.path}: not found (unplugged drive?); its clips are left as they were`}>
          <span class="path">{fo.path}</span>
          <span class="n">{fo.found ? fo.clips : 'not found'}</span>
          <button class="mini danger" onclick={() => removeFolder(fo.id)}
            title="Remove the folder from the library. Its clips are kept as missing; add it again to get them back with their tags.">
            {confirmRemove === fo.id ? 'Remove?' : '×'}</button>
        </div>
      {:else}
        <p class="hint">Add a folder with your clips. It is searched with all its subfolders for .mov and .mp4 files.</p>
      {/each}
      <span class="row">
        <input placeholder="D:\Videos" bind:value={addPath} onkeydown={(e) => e.key === 'Enter' && addFolder()}
          title="Full path of a folder (paste from Explorer: Copy as path)" />
        <button class="mini" onclick={addFolder} disabled={!addPath.trim()}>Add</button>
        {#if app.desktop}<button class="mini" onclick={() => app.send({ cmd: 'vlib_pick_folder' })}
          title="Choose a folder and add it to the library">Browse…</button>{/if}
      </span>
    </div>

    <div class="block">
      <span class="row">
        {#if v?.scan.running}
          <button class="mini" onclick={() => app.send({ cmd: 'vlib_stop' })} disabled={v.scan.phase === 'stopping'}>Stop</button>
          <span class="prog">{progress}</span>
        {:else}
          <button class="mini" onclick={() => app.send({ cmd: 'vlib_scan' })} disabled={!v?.folders.length}
            title="Look for new, changed, moved and missing clips; screenshot the new ones">Scan</button>
          {#if v?.pending}<span class="prog">{v.pending} waiting</span>{/if}
        {/if}
      </span>
      {#if v?.scan.running && v.scan.phase === 'thumbs' && v.scan.total}
        <div class="bar"><i style:width="{(100 * v.scan.done) / v.scan.total}%"></i></div>
        {#if v.scan.current}<div class="cur" title={v.scan.current}>{v.scan.current}</div>{/if}
      {:else if v?.scan.last}
        <div class="cur" title={v.scan.last}>Last scan: {v.scan.last}</div>
      {/if}
      {#if v?.failed || v?.missing}
        <span class="row">
          {#if v.failed}<button class="mini" onclick={() => app.send({ cmd: 'vlib_retry_failed' })}
            title="Clips whose screenshots failed: try them again">Retry failed ({v.failed})</button>{/if}
          {#if v.missing}<button class="mini danger" onclick={() => app.send({ cmd: 'vlib_purge_missing' })}
            title="Forget the clips whose files are gone, with their tags">Remove missing ({v.missing})</button>{/if}
        </span>
      {/if}
      <div class="ffmpeg">
        {#if v?.ffmpeg.error}
          <div class="err">{v.ffmpeg.error}</div>
        {:else if v?.ffmpeg.path}
          <span class="cur" title={v.ffmpeg.path}>ffmpeg: {v.ffmpeg.path}</span>
        {/if}
        {#if ffmpegEdit || v?.ffmpeg.error}
          <span class="row">
            <input placeholder="C:\ffmpeg\bin\ffmpeg.exe" bind:value={ffmpegPath} />
            <button class="mini" onclick={() => { app.send({ cmd: 'vlib_set_ffmpeg', path: ffmpegPath.trim() || null }); ffmpegEdit = false; }}>Set</button>
            {#if v?.ffmpeg.configured}<button class="mini" onclick={() => { app.send({ cmd: 'vlib_set_ffmpeg', path: null }); ffmpegEdit = false; }} title="Look for ffmpeg on PATH">Default</button>{/if}
          </span>
        {:else}
          <button class="link" onclick={() => { ffmpegEdit = true; ffmpegPath = v?.ffmpeg.configured ?? ''; }}>Change ffmpeg…</button>
        {/if}
      </div>
    </div>

    <div class="block grow">
      <h3>Folders</h3>
      <div class="tree">
        <div class="node" class:sel={f.place.kind === 'all'}>
          <span class="twisty"></span>
          <button class="node-name" onclick={() => (f.place = { kind: 'all' })}>All clips</button>
          <span class="n">{v?.clips ?? 0}</span>
        </div>
        {#each tree as t (t.root)}{@render treeNode(t, 0)}{/each}
        {#if v?.missing}
          <div class="node" class:sel={f.place.kind === 'missing'}>
            <span class="twisty"></span>
            <button class="node-name warn" onclick={() => (f.place = { kind: 'missing' })}>Missing</button>
            <span class="n">{v.missing}</span>
          </div>
        {/if}
      </div>
    </div>

    <div class="block grow">
      <h3>Tags <span class="hint-inline">click: must have · Alt+click: must not</span>
        <button class="mini" style="margin-left:auto" disabled={!clips.length} onclick={() => (nameTagsOpen = true)}
          title="Tags from the file and folder names: artists, sources, packs, words. You choose which">From names…</button></h3>
      <div class="tags">
        {#each tagList as { t, n, total } (t)}
          {#if tagEdit?.from === t}
            <span class="row">
              <!-- svelte-ignore a11y_autofocus -->
              <input bind:value={tagEdit.to} autofocus onkeydown={(e) => { if (e.key === 'Enter') renameTag(); if (e.key === 'Escape') tagEdit = null; }} />
              <button class="mini" onclick={renameTag} title="Rename on every clip (into an existing tag: merged)">Rename</button>
            </span>
          {:else}
            {@const on = f.must.includes(t) || f.not.includes(t)}
            <div class="tagrow" class:must={f.must.includes(t)} class:not={f.not.includes(t)} class:none={!on && filtered && n === 0}>
              <button class="tagname" onclick={(e) => toggleTag(t, e.altKey)}
                title={on ? `${t}: click to stop filtering by it` : filtered ? `${t}: ${n} of the ${shownCount} clips shown · ${total} in all` : `${t}: ${total} clips`}>{t}</button>
              {#if on}<button class="icon clear" title="Stop filtering by {t}" aria-label="Stop filtering by {t}" onclick={() => toggleTag(t, false)}>×</button>{/if}
              <span class="n">{filtered ? n : total}</span>
              <button class="icon" title="Rename" onclick={() => (tagEdit = { from: t, to: t })}>✎</button>
              <button class="icon danger" title="Delete the tag" aria-label="Delete the tag {t}" onclick={() => (tagDelete = { tag: t, clips: total })}>🗑</button>
            </div>
          {/if}
        {:else}
          <p class="hint">No tags yet. Select clips and type tags in the panel on the right.</p>
        {/each}
      </div>
    </div>
  </aside>

  <!-- ---- Centre ---- -->
  <div class="centre">
    <div class="toolbar">
      <input class="search" type="search" placeholder="Search file names…" bind:this={searchEl} bind:value={f.text}
        title="Clips whose file name contains every word typed (Ctrl+F)" />
      <select bind:value={f.length}>{#each LENGTHS as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
      <select bind:value={f.res}>{#each RESOLUTIONS as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
      <select bind:value={f.codec}><option value="">Any codec</option>{#each codecList as c (c)}<option value={c}>{c}</option>{/each}</select>
      <select bind:value={f.alpha}><option value="any">Alpha: any</option><option value="yes">With alpha</option><option value="no">No alpha</option></select>
      <select bind:value={f.status}>{#each STATUSES as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
      <select bind:value={f.rating} title="At least this rating">
        <option value={0}>Any rating</option>{#each [1, 2, 3, 4, 5] as r (r)}<option value={r}>{'★'.repeat(r)}+</option>{/each}
      </select>
      <label class="sort">Sort <select bind:value={sortBy}>{#each SORTS as [k, l] (k)}<option value={k}>{l}</option>{/each}</select></label>
      <input class="size" type="range" min="120" max="360" step="10" bind:value={cardW} title="Card size" />
    </div>
    {#if f.must.length || f.not.length || filtered}
      <div class="chips">
        {#if f.must.length > 1}
          <button class="mini" onclick={() => (f.any = !f.any)} title="Clips with all of these tags, or with any of them">{f.any ? 'any of' : 'all of'}</button>
        {/if}
        {#each f.must as t (t)}<span class="chip must">{t}<button aria-label="Remove filter" onclick={() => toggleTag(t, false)}>×</button></span>{/each}
        {#each f.not as t (t)}<span class="chip not">not {t}<button aria-label="Remove filter" onclick={() => toggleTag(t, true)}>×</button></span>{/each}
        <button class="link" onclick={clearFilters}>Clear filters</button>
      </div>
    {/if}
    <div class="count-line">
      {shown.length} {shown.length === 1 ? 'clip' : 'clips'}{selected.size ? ` · ${selected.size} selected` : ''}
      {#if app.desktop}<span class="faint">· drag cards onto a Resolume slot to load them</span>{/if}
    </div>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="grid" bind:this={gridEl} onscroll={() => (scrollTop = gridEl?.scrollTop ?? 0)}
      onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={() => { press = null; frame = null; }}>
      <div class="sizer" style:height="{rows * (cardH + GAP) + GAP}px">
        {#each visible as { c, i } (c.id)}
          {@const p = pos(i)}
          {@const n = hover?.id === c.id ? Math.min(hover.n, c.shots) : middleShot(c)}
          <div class="card" class:sel={selected.has(c.id)} class:missing={c.missing} data-id={c.id}
            style:left="{p.x}px" style:top="{p.y}px" style:width="{cardW}px" style:height="{cardH}px"
            title={c.path} role="option" aria-selected={selected.has(c.id)} tabindex="-1"
            ondragstart={(e) => e.preventDefault()}>
            <div class="pic" onpointermove={(e) => scrub(e, c)} onpointerleave={() => (hover = null)} role="presentation">
              {#if c.thumbs === 1}
                <img src={thumbUrl(c, n)} alt="" draggable="false" loading="lazy" />
                <div class="dots">{#each { length: c.shots } as _, k (k)}<i class:on={k + 1 === n}></i>{/each}</div>
              {:else}
                <div class="nopic" class:bad={c.thumbs === 2}>{c.thumbs === 2 ? 'failed' : 'waiting'}</div>
              {/if}
              {#if c.duration != null}<span class="dur">{fmtDuration(c.duration)}</span>{/if}
              {#if c.status === 'done'}<span class="done" title="Done">✓</span>{/if}
            </div>
            <div class="cap">
              <div class="name">{c.name}</div>
              <div class="meta">
                {resLabel(c)}{c.codec ? ` · ${c.codec}` : ''}{c.alpha ? ' · α' : ''}
                {#if c.rating}<span class="stars">{'★'.repeat(c.rating)}</span>{/if}
                {#if c.tags.length}<span class="tagn" title={c.tags.join(', ')}>{c.tags.length} tags</span>{/if}
              </div>
            </div>
          </div>
        {/each}
        {#if frame}
          <div class="frame" style:left="{Math.min(frame.x0, frame.x1)}px" style:top="{Math.min(frame.y0, frame.y1)}px"
            style:width="{Math.abs(frame.x1 - frame.x0)}px" style:height="{Math.abs(frame.y1 - frame.y0)}px"></div>
        {/if}
      </div>
      {#if !shown.length}
        <div class="empty">
          {#if !v?.folders.length}Add a library folder on the left to see your clips here.
          {:else if !clips.length}{v?.scan.running ? 'Looking for clips…' : 'No clips found yet.'}
          {:else}No clip matches.{/if}
        </div>
      {/if}
    </div>
  </div>

  <!-- ---- Right ---- -->
  <aside class="inspector">
    {#if one}
      <div class="big">
        {#if one.thumbs === 1}
          <img src={thumbUrl(one, shot, true)} alt="" draggable="false" />
        {:else}
          <div class="nopic" class:bad={one.thumbs === 2}>{one.thumbs === 2 ? 'No screenshots' : 'Screenshots follow'}</div>
        {/if}
      </div>
      {#if one.thumbs === 1 && one.shots > 1}
        <div class="shots">
          {#each Array.from({ length: one.shots }, (_, i) => i + 1) as k (k)}
            <button class:on={shot === k} onclick={() => (shot = k)} title="{k}/{one.shots + 1} of the clip"><img src={thumbUrl(one, k)} alt="" draggable="false" /></button>
          {/each}
        </div>
      {/if}
      <h3 class="clipname" title={one.path}>{one.name}</h3>
      {#if one.error}<div class="err">{one.error}</div>{/if}
      {#if one.missing}<div class="err">The file is gone (moved outside the library folders, or deleted).</div>{/if}
      <dl>
        <dt>Folder</dt><dd title={dirOf(one)}>{dirOf(one)}</dd>
        <dt>Length</dt><dd>{fmtDuration(one.duration)}</dd>
        <dt>Size</dt><dd>{resLabel(one)}{one.fps ? ` · ${one.fps} fps` : ''}</dd>
        <dt>Codec</dt><dd>{one.codec ?? '–'}{one.alpha ? ' · alpha' : ''}</dd>
        <dt>File</dt><dd>{fmtSize(one.size)}</dd>
      </dl>
      <span class="row">
        <button class="mini" onclick={() => app.send({ cmd: 'vlib_reveal', id: one.id })}>Show in Explorer</button>
        <button class="mini" onclick={() => copyPath(one)}>{copied ? 'Copied' : 'Copy path'}</button>
        <button class="mini" disabled={!loopable([one]).length || !!job?.running || !!v?.ffmpeg.error}
          title={v?.ffmpeg.error ?? (one.alpha ? 'This clip has transparency: DXV from ffmpeg (DXT1) would lose it' : 'A new file that loops without a jump: its end crossfaded into its beginning')}
          onclick={() => (loopFor = [one])}>Make loop…</button>
      </span>
    {:else if selClips.length > 1}
      <h3 class="clipname">{selClips.length} clips selected</h3>
      <p class="hint">Tags, status and rating below apply to all of them.</p>
      <span class="row">
        <button class="mini" disabled={!loopable(selClips).length || !!job?.running || !!v?.ffmpeg.error}
          title={v?.ffmpeg.error ?? 'A new looping file of each, its end crossfaded into its beginning'}
          onclick={() => (loopFor = loopable(selClips))}>Make loops…</button>
      </span>
    {:else}
      <p class="hint">Select a clip to see it large and tag it. Ctrl+click and Shift+click select several, so do
        Ctrl+A and a frame dragged on the empty grid.{#if app.desktop} Drag cards onto a slot in Resolume to load
        them.{/if}</p>
    {/if}

    {#if job && (job.running || job.results.length)}
      <div class="sect loopjob">
        <h4>Make loop {job.running ? `· ${job.done + 1} of ${job.total}` : `· ${job.results.filter((r) => r.new_id != null).length} of ${job.total} made`}</h4>
        {#if job.running && job.current}
          <div class="meta" title={job.current}>{job.current}</div>
          <div class="progress"><i style:width={`${job.frames_total ? Math.min(100, (100 * job.frames) / job.frames_total) : 0}%`}></i></div>
          <span class="row"><button class="mini" onclick={() => app.send({ cmd: 'vlib_loop_cancel' })}>Cancel</button></span>
        {/if}
        {#each job.results.filter((r) => r.error) as r (r.id)}
          <div class="err" title={r.error}>{r.name}: {r.error}</div>
        {/each}
      </div>
    {/if}

    {#if selClips.length}
      <div class="sect">
        <h4>Tags</h4>
        <div class="seltags">
          {#each selTags as [t, n] (t)}
            {@const auto = one?.auto?.includes(t)}
            <span class="chip" class:partial={n < selClips.length} class:auto
              title={auto ? 'Automatic tag' : n < selClips.length ? `${n} of ${selClips.length} clips: click to give it to all` : t}>
              {#if n < selClips.length}
                <button class="plain" onclick={() => app.send({ cmd: 'vlib_tag', ids: ids(), add: [t] })}>{t} {n}/{selClips.length}</button>
              {:else}{t}{/if}
              <button aria-label="Remove tag {t}" onclick={() => removeTag(ids(), t)}>×</button>
            </span>
          {:else}<span class="faint">none</span>{/each}
        </div>
        <span class="row">
          <input list="vlib-tags" placeholder="Add tags, comma between" bind:value={tagText}
            onkeydown={(e) => e.key === 'Enter' && addTags(ids())}
            title="A group before a colon is allowed: content:eyes, mood:dark" />
          <button class="mini" onclick={() => addTags(ids())} disabled={!tagText.trim()}>Add</button>
        </span>
        <datalist id="vlib-tags">{#each allTags as [t] (t)}<option value={t}></option>{/each}</datalist>
      </div>
      <div class="sect">
        <h4>Status and rating</h4>
        <span class="row">
          {#each ['draft', 'done'] as const as s (s)}
            <button class="mini" class:on={selClips.every((c) => c.status === s)}
              onclick={() => app.send({ cmd: 'vlib_set', ids: ids(), status: s })}>{s === 'done' ? 'Done' : 'Draft'}</button>
          {/each}
          <span class="rating">
            {#each [1, 2, 3, 4, 5] as r (r)}
              <button class:on={selClips.every((c) => c.rating >= r)} onclick={() => setRating(r)} title="{r} stars (click again: none)">★</button>
            {/each}
          </span>
        </span>
      </div>
      {#if one}
        <div class="sect">
          <h4>Notes</h4>
          <textarea bind:value={notes} onblur={saveNotes}></textarea>
        </div>
      {/if}
    {/if}
  </aside>
</section>

{#if tagDelete}
  {@const d = tagDelete}
  <Dialog title="Delete tag" onclose={() => (tagDelete = null)}>
    <p>Are you sure you want to delete the tag <b>{d.tag}</b>? It will be removed from
      {d.clips === 1 ? '1 clip' : `${d.clips} clips`}.</p>
    {#snippet actions()}
      <button class="btn" onclick={() => (tagDelete = null)}>Cancel</button>
      <button class="btn danger" onclick={() => deleteTag(d.tag)}>Delete tag</button>
    {/snippet}
  </Dialog>
{/if}
{#if loopFor}<MakeLoopDialog clips={loopFor} onclose={() => (loopFor = null)} />{/if}
{#if nameTagsOpen}<NameTagsDialog onclose={() => (nameTagsOpen = false)} />{/if}

<style>
  .loopjob .progress { height: 4px; border-radius: 2px; background: var(--line); overflow: hidden; margin: 4px 0; }
  .loopjob .progress i { display: block; height: 100%; background: var(--accent); }
  .vlib { flex: 1 1 auto; min-height: 0; display: grid; grid-template-columns: 290px 1fr 330px; }
  .side, .inspector { display: flex; flex-direction: column; gap: 10px; padding: 12px; min-height: 0; overflow: auto; background: var(--panel); }
  .side { border-right: 1px solid var(--line-soft); }
  .inspector { border-left: 1px solid var(--line-soft); }
  .list-head { display: flex; align-items: baseline; gap: 8px; }
  h2 { margin: 0; font-size: 15px; color: var(--text); font-family: var(--font-head); text-transform: var(--head-case); letter-spacing: var(--label-ls); }
  h3 { margin: 0 0 4px; font-size: 12px; color: var(--muted); font-weight: 600; display: flex; align-items: center; gap: 6px; }
  h4 { margin: 0 0 4px; font-size: 11px; color: var(--muted); font-weight: 600; text-transform: uppercase; letter-spacing: var(--label-ls); }
  .count, .n, .faint, .hint-inline { color: var(--faint); font-size: 12px; }
  .hint-inline { font-weight: 400; font-size: 11px; }
  .hint { color: var(--muted); font-size: 12px; margin: 0; line-height: 1.5; }
  .err { color: var(--err-text); font-size: 12px; background: var(--err-bg); border: 1px solid var(--err-line); border-radius: var(--radius-sm); padding: 4px 7px; overflow-wrap: anywhere; }
  .block { display: flex; flex-direction: column; gap: 6px; border-top: 1px solid var(--line-soft); padding-top: 8px; }
  .block.grow { min-height: 120px; }
  input, select, textarea { font: inherit; font-size: 12px; padding: 3px 7px; background: var(--control); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); min-width: 0; }
  .row { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1 1 auto; }
  .mini { font: inherit; font-size: 11px; padding: 2px 9px; border-radius: var(--radius-pill); cursor: pointer; background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); flex: none; }
  .mini:disabled { opacity: .5; cursor: default; }
  .mini.danger { color: var(--err-text); border-color: var(--err-line); }
  .mini.on { background: var(--accent-bg); color: var(--accent-text); border-color: var(--accent-line); }
  .link { font: inherit; font-size: 11px; background: none; border: 0; padding: 0; color: var(--accent-text); cursor: pointer; align-self: flex-start; }
  .folder { display: flex; gap: 6px; align-items: center; font-size: 12px; }
  .folder .path { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-2); direction: rtl; text-align: left; }
  .folder.gone .path, .folder.gone .n { color: var(--err-text); }
  .prog { font-size: 12px; color: var(--text-2); }
  .bar { height: 4px; background: var(--track); border-radius: var(--radius-pill); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--accent); }
  .cur { font-size: 11px; color: var(--faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .ffmpeg { display: flex; flex-direction: column; gap: 4px; }

  .tree, .tags { overflow: auto; min-height: 0; flex: 1 1 auto; max-height: 40vh; }
  .node { display: flex; align-items: center; gap: 2px; border-radius: var(--radius-sm); font-size: 12px; }
  .node:hover { background: var(--control); }
  .node.sel { background: var(--accent-bg); }
  .twisty { width: 16px; flex: none; background: none; border: 0; color: var(--muted); cursor: pointer; padding: 0; font-size: 11px; }
  .node-name { flex: 1 1 auto; min-width: 0; text-align: left; background: none; border: 0; color: var(--text-2); padding: 3px 2px; cursor: pointer; font: inherit; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .node.sel .node-name { color: var(--accent-text); font-weight: 600; }
  .node-name.warn { color: var(--err-text); }
  .node .n { padding-right: 6px; }
  .tagrow { display: flex; align-items: center; gap: 4px; font-size: 12px; border-radius: var(--radius-sm); padding: 0 4px; border: 1px solid transparent; }
  .tagrow.none { opacity: 0.4; }
  .tagrow .icon.clear { visibility: visible; }
  .tagrow:hover { background: var(--control); }
  .tagrow .icon { visibility: hidden; }
  .tagrow:hover .icon { visibility: visible; }
  .tagrow.must { background: var(--accent-bg); border-color: var(--accent); }
  .tagrow.not { background: var(--err-bg); border-color: var(--err-line); }
  .tagrow.must .tagname { color: var(--accent-text); font-weight: 600; }
  .tagrow.not .tagname { color: var(--err-text); text-decoration: line-through; }
  .tagname { flex: 1 1 auto; min-width: 0; text-align: left; background: none; border: 0; padding: 3px 0; color: var(--text-2); cursor: pointer; font: inherit; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .icon { background: none; border: 0; color: var(--muted); cursor: pointer; font: inherit; font-size: 11px; padding: 0 3px; }
  .icon.danger { color: var(--err-text); }

  .centre { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .toolbar { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; padding: 8px 10px; border-bottom: 1px solid var(--line-soft); }
  .search { width: 240px; }
  .sort { display: inline-flex; gap: 4px; align-items: center; font-size: 12px; color: var(--muted); }
  .size { width: 90px; margin-left: auto; }
  .chips { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; padding: 6px 10px 0; }
  .chip { display: inline-flex; align-items: center; gap: 2px; font-size: 11px; padding: 1px 3px 1px 8px; border-radius: var(--radius-pill); background: var(--control); color: var(--text-2); border: 1px solid var(--line-strong); }
  .chip button { background: none; border: 0; color: var(--muted); cursor: pointer; font: inherit; padding: 0 4px; }
  .chip.must { background: var(--accent-bg); color: var(--accent-text); border-color: var(--accent-line); }
  .chip.not { color: var(--err-text); border-color: var(--err-line); }
  .chip.partial { border-style: dashed; color: var(--muted); }
  .chip.auto { border-style: dotted; }
  .chip .plain { color: inherit; padding: 0; }
  .count-line { padding: 6px 10px 0; font-size: 12px; color: var(--muted); }
  .grid { flex: 1 1 auto; min-height: 0; overflow-y: auto; position: relative; user-select: none; }
  .sizer { position: relative; }
  .empty { position: absolute; inset: 40px 0 auto; text-align: center; color: var(--muted); font-size: 13px; }
  .card { position: absolute; display: flex; flex-direction: column; border-radius: var(--radius); background: var(--surface); border: 1px solid var(--line-soft); overflow: hidden; cursor: pointer; }
  .card:hover { border-color: var(--line-strong); }
  .card.sel { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  .card.missing { opacity: .55; }
  .pic { position: relative; flex: 1 1 auto; min-height: 0; background: #000; }
  .pic img { width: 100%; height: 100%; object-fit: contain; display: block; }
  .nopic { position: absolute; inset: 0; display: grid; place-items: center; color: var(--faint); font-size: 11px; }
  .nopic.bad { color: var(--err-text); }
  .dots { position: absolute; left: 6px; bottom: 5px; display: flex; gap: 3px; opacity: 0; transition: opacity .1s; }
  .pic:hover .dots { opacity: 1; }
  .dots i { width: 5px; height: 5px; border-radius: 50%; background: rgba(255,255,255,.45); }
  .dots i.on { background: #fff; }
  .dur { position: absolute; right: 5px; bottom: 4px; font-family: var(--mono); font-size: 10px; color: #fff; background: rgba(0,0,0,.6); padding: 0 4px; border-radius: var(--radius-sm); }
  .done { position: absolute; right: 5px; top: 4px; font-size: 11px; color: var(--ok-text); background: var(--ok-bg); padding: 0 4px; border-radius: var(--radius-sm); }
  .cap { padding: 4px 7px 5px; flex: none; height: 38px; }
  .name { font-size: 12px; color: var(--text); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .meta { font-size: 10px; color: var(--faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; display: flex; gap: 6px; }
  .stars { color: var(--accent-text); }
  .tagn { color: var(--muted); }
  .frame { position: absolute; border: 1px solid var(--accent); background: var(--accent-bg); opacity: .6; pointer-events: none; }

  .big { background: #000; border-radius: var(--radius); overflow: hidden; aspect-ratio: 16 / 9; position: relative; flex: none; }
  .big img { width: 100%; height: 100%; object-fit: contain; display: block; }
  .shots { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; flex: none; }
  .shots button { padding: 0; border: 1px solid var(--line-soft); background: #000; border-radius: var(--radius-sm); overflow: hidden; cursor: pointer; aspect-ratio: 16 / 9; }
  .shots button.on { border-color: var(--accent); }
  .shots img { width: 100%; height: 100%; object-fit: contain; display: block; }
  .clipname { font-size: 13px; color: var(--text); margin: 0; overflow-wrap: anywhere; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 2px 10px; margin: 0; font-size: 12px; }
  dt { color: var(--muted); }
  dd { margin: 0; color: var(--text-2); min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sect { display: flex; flex-direction: column; gap: 6px; border-top: 1px solid var(--line-soft); padding-top: 8px; }
  .seltags { display: flex; flex-wrap: wrap; gap: 4px; }
  .rating button { background: none; border: 0; cursor: pointer; font-size: 15px; color: var(--line-strong); padding: 0 1px; }
  .rating button.on { color: var(--accent-text); }
  textarea { width: 100%; height: 70px; resize: vertical; box-sizing: border-box; }
</style>
