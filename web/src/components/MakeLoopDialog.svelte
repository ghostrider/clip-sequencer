<script lang="ts">
  // Make loop (SPEC §19.2, M45): the overlap in seconds, per clip the overlap really used and the loop's length,
  // warnings. The app makes the loops one after another in the background; progress shows in the inspector.
  import { app } from '../lib/app.svelte';
  import type { LoopCheck, VlibClip } from '../lib/types';
  import Dialog from './Dialog.svelte';

  let { clips, onclose }: { clips: VlibClip[]; onclose: () => void } = $props();

  const KEY = 'seq.loopOverlap';
  function loadOverlap(): number {
    try {
      const v = Number(localStorage.getItem(KEY));
      return v > 0 && v <= 600 ? v : 2.5;
    } catch {
      return 2.5;
    }
  }
  let overlap = $state(loadOverlap());
  let checks = $state<LoopCheck[] | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    const ids = clips.map((c) => c.id).join(',');
    fetch(`/api/vlib/loop-check?ids=${ids}`)
      .then(async (r) => {
        if (!r.ok) throw new Error(await r.text());
        checks = ((await r.json()) as { clips: LoopCheck[] }).clips;
      })
      .catch((e) => (error = String(e instanceof Error ? e.message : e)));
  });

  /** As `vlib::looper::plan`: D = round(overlap × fps), 1 … N/2. */
  function plan(c: LoopCheck, o: number) {
    const fps = c.num / c.den;
    const asked = Math.round(Math.max(0, o) * fps);
    const d = Math.min(Math.max(asked, 1), Math.floor(c.frames / 2));
    return { d, limited: d !== asked, overlapS: d / fps, lengthS: (c.frames - d) / fps, fromS: c.frames / fps };
  }
  const blocked = (c: LoopCheck) => c.error ?? (c.alpha ? 'has transparency: DXV from ffmpeg (DXT1) would lose it' : c.variable ? 'variable frame rate: not supported' : c.frames < 2 ? 'too short' : null);
  let usable = $derived((checks ?? []).filter((c) => !blocked(c)));
  const s2 = (s: number) => `${s.toFixed(2)} s`;

  function start() {
    try {
      localStorage.setItem(KEY, String(overlap));
    } catch {
      // not remembered
    }
    app.send({ cmd: 'vlib_make_loop', ids: usable.map((c) => c.id), overlap });
    onclose();
  }
</script>

<Dialog title={clips.length === 1 ? 'Make loop' : `Make loops · ${clips.length} clips`} {onclose}>
  <p class="lead">Crossfades the end of each clip into its beginning, so it loops without a jump. The loop is a new DXV
    file next to the original (<code>…_loop_&lt;seconds&gt;_seconds.mov</code>); the original stays as it is.</p>
  <label class="ov">Overlap
    <input type="number" min="0.04" step="0.1" bind:value={overlap} aria-label="Overlap in seconds" /> seconds
    <span class="meta">at most half of the clip; the loop gets shorter by it</span>
  </label>
  {#if error}
    <p class="tag bad">{error}</p>
  {:else if !checks}
    <p class="hint">Counting frames and looking at the seams…</p>
  {:else}
    <ul class="clips">
      {#each checks as c (c.id)}
        {@const why = blocked(c)}
        <li class:off={!!why}>
          <span class="name" title={c.name}>{c.name}</span>
          {#if why}
            <span class="warn">{why}</span>
          {:else}
            {@const p = plan(c, overlap)}
            <span class="mono">{s2(p.fromS)} → {s2(p.lengthS)}</span>
            {#if p.limited}<span class="warn">overlap {s2(p.overlapS)} ({p.d} frames)</span>{/if}
            {#if c.loops_already}<span class="hint-tag" title="Its last frame is about as close to its first as two neighbouring frames">probably loops already</span>{/if}
            {#if c.audio}<span class="hint-tag">audio is dropped</span>{/if}
          {/if}
        </li>
      {/each}
    </ul>
    <p class="hint">DXV Normal Quality (no alpha); the video is compressed once more, so a little quality is lost.
      Forward looping is assumed, not ping-pong.</p>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={onclose}>Cancel</button>
    <button class="btn primary" disabled={!usable.length || !(overlap > 0) || !!app.vlib?.looping.running} onclick={start}>
      {usable.length > 1 ? `Make ${usable.length} loops` : 'Make loop'}</button>
  {/snippet}
</Dialog>

<style>
  .lead { margin: 0; color: var(--text-2); }
  code { font-family: var(--mono); font-size: 12px; }
  .ov { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .ov input { width: 80px; }
  .clips { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-height: 40vh; overflow: auto; }
  .clips li { display: flex; gap: 10px; align-items: baseline; font-size: 12px; flex-wrap: wrap; }
  .clips li.off .name { color: var(--muted); }
  .name { flex: 1 1 200px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .warn { color: var(--err-text); }
  .hint-tag { color: var(--accent-text); }
</style>
