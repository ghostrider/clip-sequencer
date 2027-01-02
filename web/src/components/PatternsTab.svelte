<script lang="ts">
  // Patterns tab (SPEC §20): above, the shown pattern in the timeline (one lane per layer, A–D from the layer's
  // bank); below, a pad per pattern: a click shows it, its ▶ plays it from the next bar; dragged, it moves.
  import { app, PATTERN_BARS, startsIn } from '../lib/app.svelte';
  import { uuid } from '../lib/secure';
  import type { PatternView, Uuid } from '../lib/types';
  import LaneGrid from './LaneGrid.svelte';
  import SeqSyncDialog from './SeqSyncDialog.svelte';

  let shown = $derived(app.shownPattern);
  let deck = $derived(app.viewDeck);
  let id = $derived(shown?.view.sequence.id ?? null);
  let run = $derived(app.run(id));
  let waiting = $derived(app.pendingStart(id));
  let active = $derived(app.patterns.some((p) => app.run(p.view.sequence.id) || app.pendingStart(p.view.sequence.id)));
  let error = $derived(app.structure?.patterns?.error ?? null);
  let free = $derived(shown ? app.freeLayer(shown.view.sequence.lanes.map((l) => l.layer)) : null);
  // Starting from Resolume (SPEC §20.1): the PAT layer's ¶ clips.
  let pv = $derived(app.structure?.patterns ?? null);
  let syncOpen = $state(false);
  let needsSync = $derived(!!pv?.sync && pv.sync.layer.state !== 'ambiguous' && !(pv.sync.layer.state === 'exists' && pv.sync.add.length === 0));

  // Moving pads: drag one onto another, it goes before or after it (left or right half).
  let dragId = $state<Uuid | null>(null);
  let dropAt = $state<{ id: Uuid; after: boolean } | null>(null);
  function padDragStart(e: DragEvent, pid: Uuid) {
    dragId = pid;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move';
      e.dataTransfer.setData('text/x-seq-pad', pid);
    }
  }
  function padDragOver(e: DragEvent, pid: Uuid) {
    if (!dragId) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    dropAt = { id: pid, after: e.clientX > r.left + r.width / 2 };
  }
  function padDrop(e: DragEvent) {
    e.preventDefault();
    const list = app.patterns.map((p) => p.view.sequence.id);
    if (dragId && dropAt && dragId !== dropAt.id) {
      const from = list.indexOf(dragId);
      let to = list.indexOf(dropAt.id) + (dropAt.after ? 1 : 0);
      if (from < to) to -= 1;
      if (from >= 0 && to !== from) app.pattern({ do: 'move', id: dragId, to });
    }
    padDragEnd();
  }
  function padDragEnd() {
    dragId = null;
    dropAt = null;
  }

  let editingName = $state(false);
  let nameText = $state('');
  function commitName() {
    const name = nameText.trim();
    if (shown && name && name !== shown.view.sequence.name) app.edit({ op: 'rename_sequence', seq: shown.view.sequence.id, name });
    editingName = false;
  }
  function autofocus(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  function add() {
    const layer = app.freeLayer([]);
    if (!layer) return;
    const id = uuid();
    app.pattern({ do: 'new', id, name: 'New pattern', layer });
    app.showPattern(id);
  }
  function duplicate(of: Uuid) {
    const id = uuid();
    app.pattern({ do: 'duplicate', id: of, new: id });
    app.showPattern(id);
  }
  /** The sequence opens in the Sequencer tab; the pattern plays on. */
  function toSequence() {
    if (!id || !deck) return;
    const seq = uuid();
    app.pattern({ do: 'to_sequence', id, new: seq });
    app.setTab('sequencer');
    app.viewDeckKey = null;
    app.selectedSeq = seq;
  }

  // Starter patterns: which layer plays what; until chosen, the lowest three of the live deck.
  const STARTER = ['Pictures', 'Overlay', 'Effects'];
  let usable = $derived(app.laneLayers.filter((l) => !l.ambiguous && !l.name.includes('#')).map((l) => l.name));
  let starterPick = $state<(string | null)[]>([null, null, null]);
  let starter = $derived(starterPick.map((p, i) => p ?? usable[usable.length - 1 - i] ?? ''));

  const bars = (n: number) => `${n} ${n === 1 ? 'bar' : 'bars'}`;

  /** A pad's picture: per lane its blocks up to the pattern's length, as shares of it. */
  function picture(p: PatternView) {
    const end = p.bars * 16;
    return p.view.sequence.lanes.map((l) => {
      let left = end;
      const blocks = l.steps.flatMap((s) => {
        const length = Math.min(s.length, left);
        left -= length;
        return length > 0 ? [{ column: s.column ?? 0, length }] : [];
      });
      if (left > 0) blocks.push({ column: 0, length: left });
      return { layer: l.layer, blocks };
    });
  }
</script>

<main class="patterns">
  {#if error}<div class="banner">Pattern file problem (changes are not saved until it is fixed): {error}</div>{/if}
  {#if !deck}
    <div class="hint big">Not connected to Resolume: patterns play on the layers of the live deck.</div>
  {:else if shown}
    {@const s = shown.view.sequence}
    <div class="seqhead">
      {#if editingName}
        <input class="rename title" bind:value={nameText} use:autofocus onblur={commitName}
          onkeydown={(e) => { if (e.key === 'Enter') commitName(); if (e.key === 'Escape') editingName = false; }} />
      {:else}
        <h1 title="Double-click to rename" ondblclick={() => { nameText = s.name; editingName = true; }}>{s.name}</h1>
      {/if}
      {#if run}<span class="tag ok">playing</span>{:else if waiting}<span class="tag pending mono">{startsIn(waiting.wait_ticks)}</span>{/if}
      <div class="spacer"></div>
      <label class="length">Length
        <select value={String(shown.bars)} onchange={(e) => app.pattern({ do: 'set_bars', id: s.id, bars: Number((e.currentTarget as HTMLSelectElement).value) })}
          title="Longer: the rhythm repeats. Shorter: what lies beyond is kept, but not played">
          {#each PATTERN_BARS as n (n)}<option value={String(n)}>{bars(n)}</option>{/each}
        </select>
      </label>
      <button class="btn" onclick={toSequence} title="Copies it, with the clips now in its banks, to a new sequence for refining. The pattern stays as it is">To sequence →</button>
      {#if run || waiting}
        <button class="btn primary" onclick={() => app.pattern({ do: 'stop' })} title="Space">■ Stop</button>
      {:else}
        <button class="btn primary" onclick={() => app.tapPattern(s.id)} title="Space · plays from the next bar, in place of the pattern that plays">▶ Play</button>
      {/if}
    </div>

    <div class="timeline"><LaneGrid view={shown.view} {deck} pattern={shown} /></div>
    <div class="below">
      <button class="btn" disabled={!free} onclick={() => free && app.pattern({ do: 'add_lane', id: s.id, layer: free })}
        title={free ? `Adds ${free}; the lanes keep the order of Resolume's layers` : 'Every named layer has a lane already'}>+ Layer</button>
      <span class="hint">Drag A–D into the timeline · drag block edges · Ctrl+C / Ctrl+V after the selected block · R rest · Del removes · Ctrl+Z undo</span>
    </div>
  {:else}
    <div class="empty">
      <strong>No patterns yet</strong>
      <span>A pattern is a rhythm over several layers. Its blocks A–D play the four clips of a bank: columns 1–4 of a layer, 5–8, and so on.</span>
      <div class="starter">
        {#each STARTER as what, i (what)}
          <label>{what}
            <select value={starter[i]} onchange={(e) => (starterPick[i] = (e.currentTarget as HTMLSelectElement).value)}>
              <option value="">none</option>
              {#each usable as l (l)}<option value={l} disabled={l !== starter[i] && starter.includes(l)}>{l}</option>{/each}
            </select>
          </label>
        {/each}
      </div>
      <button class="btn primary" disabled={starter.every((l) => !l)} onclick={() => app.pattern({ do: 'starter_set', layers: [...starter] })}>Add the starter patterns</button>
      <span class="hint">Patterns find their layers by name: use the same layer names in every composition. You can change a row's layer at any time.</span>
    </div>
  {/if}

  {#if deck}
    <div class="pads-head">
      <h2>Pads</h2>
      {#if active && !run && !waiting}<button class="btn" onclick={() => app.pattern({ do: 'stop' })}>■ Stop pattern</button>{/if}
      <div class="spacer"></div>
      {#if app.patterns.length}
        <button class="btn ghost" class:attention={needsSync} disabled={!pv?.sync || !!app.runtime?.seq_sync_busy}
          title={`Create the ${pv?.layer ?? 'PAT'} layer and a ${pv?.prefix ?? '¶ '}clip per pattern in Resolume: such a clip plays its pattern from the next bar`}
          onclick={() => (syncOpen = true)}>{app.runtime?.seq_sync_busy ? 'Syncing…' : `Sync ${pv?.layer ?? 'PAT'}`}</button>
      {/if}
      <button class="btn" onclick={add}>+ Pattern</button>
    </div>
    <div class="pads" role="list">
      {#each app.patterns as p (p.view.sequence.id)}
        {@const s = p.view.sequence}
        {@const playing = app.run(s.id)}
        {@const waits = app.pendingStart(s.id)}
        {@const lost = s.lanes.filter((_, li) => (p.view.resolution?.lanes[li]?.layer ?? 'ok') !== 'ok').map((l) => l.layer)}
        <div class="pad" class:playing={!!playing} class:waits={!!waits} class:shown={s.id === id} class:lost={lost.length > 0}
          class:dragging={dragId === s.id} class:drop-before={dropAt?.id === s.id && !dropAt.after && dragId !== s.id}
          class:drop-after={dropAt?.id === s.id && dropAt.after && dragId !== s.id}
          draggable="true" role="listitem" title="Drag to move the pad"
          ondragstart={(e) => padDragStart(e, s.id)} ondragover={(e) => padDragOver(e, s.id)} ondrop={padDrop} ondragend={padDragEnd}>
          <button class="hit" onclick={() => app.showPattern(s.id)}
            aria-label={`Show ${s.name}`} title="Shows it in the timeline; it plays only with ▶">
            <span class="top"><b>{s.name}</b><span class="bars">{bars(p.bars)}</span></span>
            <span class="picture" aria-hidden="true">
              {#each picture(p) as l (l.layer)}
                <span class="layer" class:missing={lost.includes(l.layer)}
                  title={lost.includes(l.layer) ? `No layer "${l.layer}" in this composition (or more than one): this row doesn't play` : undefined}>{lost.includes(l.layer) ? '⚠ ' : ''}{l.layer}</span>
                <span class="line">{#each l.blocks as b, i (i)}<i class={`c${b.column}`} style:flex={`${b.length} 1 0`}></i>{/each}</span>
              {/each}
            </span>
          </button>
          <div class="tools">
            <button class="play" class:on={!!playing || !!waits} disabled={!!playing} onclick={() => app.tapPattern(s.id)}
              aria-label={waits ? `Cancel ${s.name}` : `Play ${s.name}`}
              title={waits ? 'Click: cancel' : playing ? 'Playing' : 'Plays from the next bar, in place of the pattern that plays'}>▶</button>
            <span class="state">{playing ? 'playing' : waits ? startsIn(waits.wait_ticks) : ''}{#if lost.length && !playing && !waits}<span class="lost-tag" title={`Missing layers: ${lost.join(', ')}. Rename a layer in Resolume to that name, or change the row's layer in the timeline`}>⚠ {lost.length} {lost.length === 1 ? 'layer' : 'layers'} missing</span>{/if}</span>
            {#if pv?.clips.includes(s.name)}<span class="pat-clip mono" title={`Has its ${pv.prefix}clip on the ${pv.layer} layer in Resolume`}>{pv.prefix.trim()}</span>{/if}
            <button class="icon-btn" aria-label={`Duplicate ${s.name}`} title="Duplicate" onclick={() => duplicate(s.id)}>⧉</button>
            <button class="icon-btn" aria-label={`Delete ${s.name}`} title="Delete (Ctrl+Z brings it back)" onclick={() => app.pattern({ do: 'delete', id: s.id })}>×</button>
          </div>
        </div>
      {/each}
    </div>
  {/if}
</main>

{#if syncOpen && deck}
  <SeqSyncDialog {deck} patterns onclose={() => (syncOpen = false)} />
{/if}

<style>
  .patterns { flex: 999 1 560px; min-width: 0; overflow: auto; display: flex; flex-direction: column; gap: 12px; padding: 16px; font-size: 14px; }
  .big { font-size: 14px; margin: auto; }
  .length { display: flex; align-items: center; gap: 8px; color: var(--text-2); }
  .starter { display: flex; flex-wrap: wrap; gap: 12px; }
  .starter label { display: flex; flex-direction: column; gap: 4px; }
  .starter select { min-width: 130px; }
  .length select, .starter select { font: inherit; padding: 4px 8px; background: var(--control); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); }
  .below { display: flex; align-items: center; gap: 14px; }
  .empty { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; max-width: 560px; padding: 20px; background: var(--panel); border: 1px solid var(--line-soft); border-radius: var(--radius-lg); color: var(--text-2); }
  .empty strong { font-size: 16px; color: var(--text); }
  .pads-head { display: flex; align-items: center; gap: 12px; padding-top: 10px; border-top: 1px solid var(--line-strong); }
  .pads-head h2 { margin: 0; font: 600 17px/1.2 var(--font-head); text-transform: var(--head-case); }
  .pads { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 10px; }
  .pad { display: flex; flex-direction: column; background: var(--surface); border: 2px solid var(--line-strong); border-radius: var(--radius-lg); min-width: 0; }
  .pad.shown { background: var(--control); }
  .pad.playing { border-color: var(--accent); background: var(--accent-bg); }
  .pad.waits { border-color: var(--accent); border-style: dashed; }
  .hit { flex: 1 1 auto; display: flex; flex-direction: column; justify-content: space-between; gap: 6px; min-height: 84px; padding: 8px 12px 2px; font: inherit; text-align: left; background: none; border: 0; color: var(--text); cursor: pointer; }
  .hit:focus-visible { outline: 2px solid var(--accent); }
  .top { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
  .top b { font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bars { flex: none; font-size: 13px; color: var(--text-2); }
  .picture { display: grid; grid-template-columns: minmax(0, 56px) 1fr; gap: 3px 8px; align-items: center; }
  .layer { font-size: 12px; color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line { display: flex; gap: 1px; height: 10px; }
  .line i { background: var(--track); min-width: 0; }
  .line .c1 { background: var(--accent); }
  .line .c2 { background: var(--fade); }
  .line .c3 { background: var(--ok); }
  .line .c4 { background: var(--text-2); }
  .tools { display: flex; align-items: center; gap: 4px; padding: 0 8px 5px 12px; }
  .play { width: 44px; height: 30px; padding: 0; font-size: 15px; background: var(--control); color: var(--text); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); cursor: pointer; }
  .play:hover:not(:disabled) { border-color: var(--accent); color: var(--accent-text); }
  .play.on { background: var(--accent); border-color: var(--accent); color: var(--bg); }
  .play:disabled { cursor: default; }
  .play:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .tools .icon-btn { width: 28px; height: 24px; min-width: 0; min-height: 0; padding: 0; background: none; border-color: transparent; color: var(--text-2); }
  .tools .icon-btn:hover { background: var(--control); border-color: var(--line-strong); }
  .pat-clip { font-size: 13px; color: var(--text-2); }
  .layer.missing { color: var(--err-text); }
  .lost-tag { color: var(--err-text); font-size: 11px; }
  .pad.lost { border-color: var(--err-line); }
  .pad { position: relative; cursor: grab; }
  .pad.dragging { opacity: 0.4; }
  .pad.drop-before::before, .pad.drop-after::after { content: ''; position: absolute; top: 0; bottom: 0; width: 3px; background: var(--accent); border-radius: 2px; }
  .pad.drop-before::before { left: -8px; }
  .pad.drop-after::after { right: -8px; }
  .btn.ghost.attention { background: var(--accent-bg); }
  .state { flex: 1; font-size: 13px; color: var(--accent-text); }
</style>
