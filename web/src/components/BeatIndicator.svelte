<script lang="ts">
  // Beat indicator (SPEC §9.5), like Resolume's: a ring of 4 beats, 4 marks for the bar, a flash every 16 beats.
  let { beat, synced }: { beat: number | null; synced: boolean } = $props();

  let inBar = $derived(beat === null ? 0 : ((beat - 1) % 4) + 1);
  let bar = $derived(beat === null ? 0 : Math.floor((beat - 1) / 4) + 1);
  let title = $derived(
    beat === null
      ? 'Beat: no clock'
      : `Bar ${bar} of 4, beat ${inBar}` + (synced ? '' : ' · not lined up: bars count from the first tick'),
  );
  // A quarter of the ring (radius 6), with small gaps, clockwise from the top.
  const Q = (2 * Math.PI * 6) / 4;
</script>

<span class="beat" class:unsynced={!synced} role="img" aria-label="Beat indicator" {title}>
  <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
    {#each [0, 1, 2, 3] as i (i)}
      <circle class="seg" class:on={i < inBar} cx="8" cy="8" r="6" stroke-dasharray="{Q - 1.4} {4 * Q}"
        transform="rotate({i * 90 - 90 + 6.7} 8 8)" />
    {/each}
    {#if beat === 1}<circle class="flash" cx="8" cy="8" r="7.5" />{/if}
  </svg>
  <span class="bars" aria-hidden="true">
    {#each [1, 2, 3, 4] as b (b)}<i class:on={b <= bar}></i>{/each}
  </span>
</span>

<style>
  .beat { flex: none; display: inline-flex; align-items: center; gap: 5px; --on: var(--accent); }
  .beat.unsynced { --on: var(--muted); }
  .seg { fill: none; stroke: var(--line-strong); stroke-width: 3; }
  .seg.on { stroke: var(--on); }
  .flash { fill: var(--on); animation: flash .35s ease-out forwards; }
  .bars { display: inline-flex; gap: 2px; }
  .bars i { width: 4px; height: 10px; background: var(--line-strong); }
  .bars i.on { background: var(--on); }
  @keyframes flash { to { opacity: 0; } }
</style>
