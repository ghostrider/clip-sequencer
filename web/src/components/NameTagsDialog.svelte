<script lang="ts">
  // "Tags from names" (SPEC §19.1, M37): what the file and folder names suggest, grouped, each with a checkbox.
  // Apply keeps the choices and puts the chosen tags on the clips; tags added or removed by hand stay as they are.
  import { app } from '../lib/app.svelte';
  import type { NameTag, NameTagKind } from '../lib/types';
  import Dialog from './Dialog.svelte';

  let { onclose }: { onclose: () => void } = $props();

  let tags = $state<NameTag[] | null>(null);
  let error = $state<string | null>(null);
  let filter = $state('');
  let onlyNew = $state(false);

  $effect(() => {
    fetch('/api/vlib/name-tags')
      .then(async (r) => {
        if (!r.ok) throw new Error(await r.text());
        tags = ((await r.json()) as { tags: NameTag[] }).tags;
      })
      .catch((e) => (error = String(e)));
  });

  const GROUPS: { kind: NameTagKind; title: string; hint: string }[] = [
    { kind: 'artist', title: 'Artists', hint: 'From the Artlist file names (…_By_<name>_Artlist…) and folders named like them' },
    { kind: 'source', title: 'Sources', hint: 'Where the clips come from' },
    { kind: 'pack', title: 'Packs', hint: 'The Resolume packs (folders under 3_Resolume Buy)' },
    { kind: 'word', title: 'Words', hint: 'From the titles and the other folder names; those in at least 10 clips are chosen at first' },
  ];
  const label = (t: NameTag) => t.tag.replace(/^(artist|source|pack):/, '');
  const visible = (t: NameTag) =>
    (!onlyNew || t.new) && (!filter.trim() || t.tag.includes(filter.trim().toLowerCase()));
  let counts = $derived(tags ? { chosen: tags.filter((t) => t.chosen).length, all: tags.length, fresh: tags.filter((t) => t.new).length } : null);
  /** "new" only means something once choices were made before. */
  let reviewed = $derived(!!counts && counts.fresh < counts.all);

  function setAll(kind: NameTagKind, on: boolean) {
    for (const t of tags ?? []) if (t.kind === kind && visible(t)) t.chosen = on;
  }
  function apply() {
    if (!tags) return;
    app.send({ cmd: 'vlib_apply_name_tags', choices: tags.map((t) => ({ tag: t.tag, chosen: t.chosen })) });
    onclose();
  }
</script>

<Dialog title="Tags from names" wide {onclose}>
  {#if error}
    <p class="tag bad">{error}</p>
  {:else if !tags}
    <p class="hint">Reading the names…</p>
  {:else if tags.length === 0}
    <p class="hint">No clips yet: add a library folder first.</p>
  {:else}
    <p class="lead">Tags the file and folder names suggest. Choose the ones you want: they go on the clips, and new clips
      get them after each scan. Tags you added or removed by hand stay as they are.</p>
    <div class="bar">
      <input class="search" placeholder="Filter" bind:value={filter} aria-label="Filter tags" />
      {#if counts?.fresh && reviewed}
        <label class="meta"><input type="checkbox" bind:checked={onlyNew} /> only new ({counts.fresh})</label>
      {/if}
      <span class="meta">{counts?.chosen} of {counts?.all} chosen</span>
    </div>
    <div class="groups">
      {#each GROUPS as g (g.kind)}
        {@const list = tags.filter((t) => t.kind === g.kind && visible(t))}
        {#if list.length}
          <section>
            <header>
              <h3 title={g.hint}>{g.title} <span class="meta">{list.length}</span></h3>
              <button class="mini" onclick={() => setAll(g.kind, true)}>all</button>
              <button class="mini" onclick={() => setAll(g.kind, false)}>none</button>
            </header>
            <div class="list">
              {#each list as t (t.tag)}
                <label class="item" class:off={!t.chosen} title={`${t.tag} · ${t.clips} clips${t.new ? ' · new' : ''}`}>
                  <input type="checkbox" bind:checked={t.chosen} />
                  <span class="name">{label(t)}</span>
                  <span class="n mono">{t.clips}</span>
                  {#if t.new && reviewed}<span class="new">new</span>{/if}
                </label>
              {/each}
            </div>
          </section>
        {/if}
      {/each}
    </div>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={onclose}>Cancel</button>
    <button class="btn primary" disabled={!tags?.length} onclick={apply}>Apply</button>
  {/snippet}
</Dialog>

<style>
  .lead { margin: 0; color: var(--text-2); }
  .bar { display: flex; gap: 10px; align-items: center; }
  .search { flex: 1; max-width: 320px; width: auto; }
  .groups { display: flex; flex-direction: column; gap: 14px; max-height: 60vh; overflow: auto; padding-right: 4px; }
  header { display: flex; gap: 6px; align-items: center; margin-bottom: 6px; }
  h3 { margin: 0 auto 0 0; font-size: 13px; }
  .list { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 2px 12px; }
  .item { display: flex; gap: 6px; align-items: center; font-size: 12px; cursor: pointer; min-width: 0; }
  .item.off .name { color: var(--muted); }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .n { margin-left: auto; color: var(--muted); font-size: 11px; }
  .new { font-size: 10px; color: var(--accent-text); }
  .mini { font-size: 11px; padding: 1px 6px; border-radius: var(--radius-sm); border: 1px solid var(--line-strong); background: none; color: var(--text-2); cursor: pointer; }
</style>
