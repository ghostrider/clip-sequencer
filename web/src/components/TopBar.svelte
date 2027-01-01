<script lang="ts">
  import { app, deckKey } from '../lib/app.svelte';

</script>

<header class="topbar">
  <div class="logo" role="img" aria-label="Clip Sequencer" title="Clip Sequencer"></div>
  <div class="tabs view-tabs" role="tablist" aria-label="View">
    <button class="tab" role="tab" aria-selected={app.tab === 'sequencer'} title="Ctrl+1"
      onclick={() => app.setTab('sequencer')}>Sequencer</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'patterns'} title="Rhythms over several layers, played from banks of four slots · Ctrl+8"
      onclick={() => app.setTab('patterns')}>Patterns</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'video'} title="Video clips in your library folders: screenshots, tags, search, drag into Resolume · Ctrl+2"
      onclick={() => app.setTab('video')}>Video Library</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'luts'} title="Colour LUTs for Resolume's LUT effect · Ctrl+3"
      onclick={() => app.setTab('luts')}>LUTs</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'decks'} title="What the DJ decks play: waveform, playhead, beat grid · Ctrl+4"
      onclick={() => app.setTab('decks')}>Decks</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'library'} title="Track library: sections, markers, kicks and snares per track · Ctrl+5"
      onclick={() => app.setTab('library')}>Audio Library</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'stems'} title="Per-stem control signals from the DJ output (experimental, work in progress) · Ctrl+6"
      onclick={() => app.setTab('stems')}>Stems (Experimental)</button>
    <button class="tab" role="tab" aria-selected={app.tab === 'console'} title="Ctrl+7"
      onclick={() => app.setTab('console')}>
      Console{#if app.newErrors > 0}<span class="error-badge" aria-label="{app.newErrors} new errors">{app.newErrors}</span>{/if}
    </button>
  </div>
  <div>
    <span style="color:var(--muted)">Composition</span>
    <span class="mono">{app.structure?.composition ?? '—'}</span>
  </div>
  <div class="tabs" role="tablist" aria-label="Decks" hidden={app.tab !== 'sequencer'}>
    {#each app.decks as d (deckKey(d))}
      <button
        class="tab"
        class:orphaned={d.orphaned}
        class:ambiguous={d.ambiguous}
        role="tab"
        aria-selected={app.viewDeck === d}
        title={d.orphaned ? 'Not in Resolume: sequences are orphaned' : d.ambiguous ? `Several decks are named "${d.name}" and share their sequences. Rename them in Resolume.` : d.clips_source === 'cached' ? 'Clips cached from the last time this deck was live' : ''}
        onclick={() => {
          app.viewDeckKey = deckKey(d);
          app.selectedStep = null;
          if (!d.sequences.some((s) => s.sequence.id === app.selectedSeq)) app.selectedSeq = d.sequences[0]?.sequence.id ?? null;
        }}
      >
        {d.name}{#if d.ambiguous}<span class="ambiguous-badge">same name</span>{/if}{#if d.live}<span class="live-badge">LIVE</span>{/if}
      </button>
    {/each}
  </div>
  <div class="spacer"></div>
  <button class="btn danger" onclick={() => app.send({ cmd: 'stop_all' })}>Stop all</button>
</header>
