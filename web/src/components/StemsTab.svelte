<script lang="ts">
  // Stems tab (M30, scaffold): live per-stem control signals from the DJ output, sent to Resolume over OSC.
  // The UI is open; this placeholder only reserves the tab. Design: "Real-time HPSS stem analyser for VJ control".
  const stems = ['Kick', 'Snare / clap', 'Hats', 'Bass', 'Melodic', 'Vocal presence', 'Texture'];
</script>

<div class="stems">
  <div class="stems-head">
    <h2>Stems (Experimental)</h2>
    <span class="stems-info">Per-stem control signals from the DJ output · work in progress</span>
  </div>
  <ul class="stem-list" aria-label="Pseudo-stems">
    {#each stems as name (name)}
      <li class="stem-row">
        <span class="stem-name">{name}</span>
        <span class="stem-meter" aria-hidden="true"></span>
      </li>
    {/each}
  </ul>
</div>

<style>
  .stems { flex: 1 1 auto; min-height: 0; display: flex; flex-direction: column; gap: 14px; padding: 14px 16px; }
  .stems-head { display: flex; align-items: baseline; gap: 12px; }
  .stems-head h2 { margin: 0; font-size: 15px; color: var(--text); }
  .stems-info { font-size: 12px; color: var(--muted); }
  .stem-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; max-width: 560px; }
  .stem-row { display: flex; align-items: center; gap: 12px; padding: 8px 10px; border: 1px solid var(--line-soft); border-radius: var(--radius); background: var(--surface); }
  .stem-name { flex: 0 0 140px; color: var(--text-2); font-size: 13px; }
  .stem-meter { flex: 1 1 auto; height: 8px; border-radius: var(--radius); background: var(--track); border: 1px solid var(--line); }
</style>
