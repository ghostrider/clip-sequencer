<script lang="ts">
  // Preferences: where the clock comes from (a MIDI input, or Resolume's tempo, SPEC §3.1) and the colour
  // theme (SPEC §9.7). Saved by the app in <data-dir>/settings.json; `--clock` and `--midi-port` on the
  // command line still win for the run they are given in.
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { DEFAULT_THEME_ID } from '../lib/themes';
  import type { ClockOutputs, ClockSource } from '../lib/types';
  import { MAX_SHOTS, scanProgress } from '../lib/vlib';
  import ThemeSettings from './ThemeSettings.svelte';

  let ports = $state<string[]>([]);
  let outputs = $state<string[]>([]);
  let choice = $state<string | null>(null);
  let source = $state<ClockSource>('midi');
  /** The source when the dialog opened: only a change is sent. */
  let loadedSource: ClockSource = 'midi';
  /** The port as loaded: the clock input is only switched (and restarted) when this changes. */
  let loadedChoice: string | null | undefined = undefined;
  let theme = $state(DEFAULT_THEME_ID);
  let themeDirty = $state(false);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let dialog: HTMLDivElement | undefined = $state();
  /** Whether the UI answers other computers right now, and its addresses for them (`/api/remote`). */
  let remote = $state<{ exposed: boolean; urls: string[] } | null>(null);
  async function loadRemote() {
    try {
      const r = await fetch('/api/remote');
      remote = r.ok ? await r.json() : null;
    } catch {
      remote = null;
    }
  }

  async function load() {
    loading = true;
    error = null;
    try {
      const r = await fetch('/api/midi/ports');
      if (!r.ok) throw new Error(await r.text());
      const v: { ports: string[]; selected: string | null; outputs: string[] } = await r.json();
      ports = v.ports;
      outputs = v.outputs;
      // The saved value may be a part of the full port name (like --midi-port).
      const sel = v.selected;
      choice = sel === null ? null : (v.ports.find((p) => p === sel) ?? v.ports.find((p) => p.toLowerCase().includes(sel.toLowerCase())) ?? sel);
      loadedChoice = choice;
    } catch (e) {
      error = `Could not list the MIDI inputs: ${e}`;
    } finally {
      loading = false;
    }
  }

  // Runs when the dialog opens or closes, and only then: the body reads app state that changes all the time
  // (`app.runtime` with every clock update), which must not reload the ports or reset unsaved choices.
  $effect(() => {
    const open = app.prefsOpen;
    untrack(() => {
      if (open) {
        loadedChoice = undefined;
        loadedSource = app.runtime?.clock.source ?? 'midi';
        source = loadedSource;
        theme = app.appearance.theme ?? DEFAULT_THEME_ID;
        app.themePreview = true;
        load();
        loadRemote();
        queueMicrotask(() => dialog?.focus());
      } else if (app.themePreview) {
        // Closed without Save (Cancel, Esc, another dialog): back to the saved theme.
        app.themePreview = false;
        app.applySavedTheme();
      }
    });
  });

  function close() {
    app.prefsOpen = false;
  }

  function save() {
    if (loadedChoice !== undefined && choice !== loadedChoice) app.send({ cmd: 'set_midi_port', port: choice });
    if (source !== loadedSource) app.send({ cmd: 'set_clock_source', source });
    if (theme !== (app.appearance.theme ?? DEFAULT_THEME_ID)) {
      app.send({ cmd: 'set_theme', id: theme === DEFAULT_THEME_ID ? null : theme });
      app.appearance = { ...app.appearance, theme: theme === DEFAULT_THEME_ID ? null : theme };
    }
    app.themePreview = false;
    app.applySavedTheme();
    close();
  }

  // Video Library (SPEC §19): applies at once, without Save.
  let videos = $derived(app.vlib);
  let videoProgress = $derived(scanProgress(videos?.scan));

  let current = $derived(app.runtime?.clock);

  // Clock outputs and shift (SPEC §18): apply at once, without Save.
  let out = $derived(app.clockOut?.settings.outputs ?? { midi: [], resync: false });
  let outState = $derived(new Map((app.clockOut?.state.outputs ?? []).map((o) => [o.port, o])));
  let allOutputs = $derived([...new Set([...outputs, ...out.midi])]);
  let toResolume = $derived(current?.source !== 'resolume');
  const setOut = (change: Partial<ClockOutputs>) =>
    app.send({ cmd: 'set_clock_outputs', outputs: { ...$state.snapshot(out), ...change } });
  const setShift = (s: ClockSource, v: string) =>
    app.send({ cmd: 'set_clock_shift', source: s, ms: Math.max(-4000, Math.min(4000, Math.round(Number(v) || 0))) });
  const SHIFTS: { id: ClockSource; label: string; note: string }[] = [
    { id: 'midi', label: 'MIDI clock', note: '' },
    { id: 'decks', label: 'DJ decks', note: '' },
    { id: 'link', label: 'Ableton Link', note: '' },
    { id: 'resolume', label: 'Resolume tempo', note: "only the MIDI outputs; the sequencer stays on Resolume's beat" },
  ];
</script>

{#if app.prefsOpen}
  <div class="modal-backdrop open" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
    <div class="modal prefs" role="dialog" aria-modal="true" aria-labelledby="prefs-title" tabindex="-1" bind:this={dialog}
      onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } }}>
      <h2 id="prefs-title">Preferences</h2>
      <div class="tabs" role="tablist" aria-label="Preferences">
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'clock'} aria-controls="prefs-clock"
          onclick={() => (app.prefsTab = 'clock')}>Clock</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'outputs'} aria-controls="prefs-outputs"
          onclick={() => (app.prefsTab = 'outputs')}>Clock outputs</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'appearance'} aria-controls="prefs-appearance"
          onclick={() => (app.prefsTab = 'appearance')}>Appearance</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'updates'} aria-controls="prefs-updates"
          onclick={() => (app.prefsTab = 'updates')}>Updates</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'recording'} aria-controls="prefs-recording"
          onclick={() => (app.prefsTab = 'recording')}>Recording</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'videos'} aria-controls="prefs-videos"
          onclick={() => (app.prefsTab = 'videos')}>Video Library</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'remote'} aria-controls="prefs-remote"
          onclick={() => (app.prefsTab = 'remote')}>Remote</button>
        <button class="tab" role="tab" aria-selected={app.prefsTab === 'log'} aria-controls="prefs-log"
          onclick={() => (app.prefsTab = 'log')}>Log</button>
      </div>
      <div class="prefs-body">
      <div class="prefs-group" id="prefs-clock" role="tabpanel" aria-label="Clock" hidden={app.prefsTab !== 'clock'}>
        <div class="caps">Clock source</div>
        <div class="prefs-ports" role="radiogroup" aria-label="Clock source">
          <label class="prefs-port">
            <input type="radio" name="clock-source" value="midi" bind:group={source} />
            <span>MIDI clock <span class="meta">· from a MIDI input, e.g. the Clock Shifter's virtual port</span></span>
          </label>
          <label class="prefs-port">
            <input type="radio" name="clock-source" value="resolume" bind:group={source} />
            <span>Resolume tempo <span class="meta">· no MIDI needed; follows Resolume's BPM, Play, Pause and Stop</span></span>
          </label>
          <label class="prefs-port">
            <input type="radio" name="clock-source" value="decks" bind:group={source} />
            <span>DJ decks <span class="meta">· the beat and the bars of the deck that leads (Denon StageLinQ, Pioneer TCNet)</span></span>
          </label>
          <label class="prefs-port">
            <input type="radio" name="clock-source" value="link" bind:group={source} />
            <span>Ableton Link <span class="meta">· joins the Link session on the network: its tempo, and its 16 beats as 4 bars</span></span>
          </label>
        </div>
        {#if source === 'link'}
          <p class="meta">
            Beat 1 of bar 1 is where the Link session's 16-beat cycle starts (quantum 16), so the app counts bars the
            way a peer leading with quantum 16 does. With fewer beats per cycle in the leading app the bar count may be
            off by a multiple of that. The clock runs while another peer is there; if a peer uses start/stop sync, only
            while the session plays. The app never changes the session.
            {#if current?.source === 'link'}Now: {app.clockOut?.state.link_peers ?? 0} other peer(s){#if app.clockOut?.state.bpm}, <span class="mono">{app.clockOut.state.bpm.toFixed(1)} BPM</span>{/if}{/if}
          </p>
        {/if}
        {#if source === 'decks'}
          <p class="meta">
            Connect the DJ system and choose the deck in the <strong>Decks</strong> tab. Auto takes the tempo master, else
            the loudest deck, and changes over on the first beat of a bar.
            {#if app.deckLink}Now: {app.deckLink.source === 'off' ? 'no DJ system chosen'
              : app.deckLink.status.connected ? `connected: ${app.deckLink.status.device ?? ''}` : app.deckLink.status.message}{/if}
          </p>
          <div><button class="btn" onclick={() => { save(); app.setTab('decks'); }}>Save and open the Decks tab</button></div>
        {:else if source === 'resolume'}
          <p class="meta">
            Resolume doesn't report where its beat is, only its tempo. Press <strong>Resync</strong> in Resolume once to
            line the sequencer up with Resolume's beat; a Resync also jumps every playing sequence back to bar 1.
            {#if current?.source === 'resolume'}
              Now: {#if !current.connected}Resolume not connected{:else}<span class="mono">{current.bpm?.toFixed(1) ?? '—'} BPM</span>
                · {current.transport ?? '—'} · {current.synced ? 'lined up' : 'not lined up yet'}{/if}
            {/if}
          </p>
        {:else}
        <div class="caps">MIDI clock input</div>
        <p class="meta">
          The sequencer follows the MIDI clock on this input (e.g. the Clock Shifter's virtual port).
          {#if current?.port && current.source === 'midi'}
            Now: <span class="mono">{current.port}</span> · {current.connected ? (current.running ? 'clock running' : 'connected, no clock') : 'not found'}
          {/if}
        </p>
        {/if}
        {#if source !== 'midi'}
          <!-- The MIDI input list is kept (and saved) for switching back. -->
        {:else if error}
          <p class="prefs-error">{error}</p>
        {:else if loading && !ports.length}
          <p class="meta">Looking for MIDI inputs…</p>
        {:else}
          <div class="prefs-ports" role="radiogroup" aria-label="MIDI input">
            {#each ports as p (p)}
              <label class="prefs-port">
                <input type="radio" name="midi-port" value={p} bind:group={choice} />
                <span class="mono">{p}</span>
              </label>
            {/each}
            {#if choice !== null && !ports.includes(choice)}
              <label class="prefs-port">
                <input type="radio" name="midi-port" value={choice} bind:group={choice} />
                <span class="mono">{choice}</span> <span class="meta">(not connected now)</span>
              </label>
            {/if}
            <label class="prefs-port">
              <input type="radio" name="midi-port" value={null} bind:group={choice} />
              <span>No MIDI clock</span>
            </label>
            {#if !ports.length}
              <p class="meta">No MIDI inputs found. Start the Clock Shifter (or loopMIDI), then refresh.</p>
            {/if}
          </div>
        {/if}
      </div>
      <div class="prefs-group" id="prefs-outputs" role="tabpanel" aria-label="Clock outputs" hidden={app.prefsTab !== 'outputs'}>
        <p class="meta">The clock drives the sequencer and everything switched on here, all at the same time, from whichever
          source is chosen. These settings apply at once, without Save.</p>
        <div class="caps">Send the clock to</div>
        <label class="radio">
          <input type="checkbox" checked={out.resync} onchange={(e) => setOut({ resync: (e.currentTarget as HTMLInputElement).checked })} />
          <span>Resync in Resolume <span class="meta">· pressed on beat 1 of 16 when Resolume's count is off (over OSC)
            {#if out.resync && !toResolume}· off while Resolume is the clock{/if}</span></span>
        </label>
        <div class="caps">MIDI clock to these ports</div>
        <div class="prefs-ports" role="group" aria-label="MIDI outputs">
          {#each allOutputs as p (p)}
            {@const o = outState.get(p)}
            <label class="prefs-port">
              <input type="checkbox" checked={out.midi.includes(p)}
                onchange={(e) => setOut({ midi: (e.currentTarget as HTMLInputElement).checked ? [...out.midi, p] : out.midi.filter((x) => x !== p) })} />
              <span class="mono">{p}</span>
              {#if o?.is_input}<span class="prefs-error">the clock comes in here: not used</span>
              {:else if o && !o.open}<span class="meta">(not connected now)</span>{/if}
            </label>
          {:else}
            <p class="meta">No MIDI outputs found. Connect a device or create a loopMIDI port, then refresh.</p>
          {/each}
        </div>
        <div class="caps">Shift per source (ms)</div>
        {#each SHIFTS as s (s.id)}
          <label class="prefs-shift">
            <span>{s.label}</span>
            <input class="num-input mono" type="number" min="-4000" max="4000" step="5" value={app.clockOut?.settings.shift_ms[s.id] ?? 0}
              onchange={(e) => setShift(s.id, (e.currentTarget as HTMLInputElement).value)} />
            <span class="meta">{current?.source === s.id ? 'in use' : ''}{s.note ? `${current?.source === s.id ? ' · ' : ''}${s.note}` : ''}</span>
          </label>
        {/each}
        <p class="meta">Positive: everything goes out earlier than the source, for example 200 for a projector that is 200 ms
          late. Negative: later. A change glides in over some seconds.</p>
      </div>
      <div class="prefs-group" id="prefs-appearance" role="tabpanel" aria-label="Appearance" hidden={app.prefsTab !== 'appearance'}>
        <p class="meta">The theme shows at once; Save keeps it, Cancel goes back. Saved in the app's settings, so the
          desktop window and every browser show the same theme.</p>
        <ThemeSettings bind:selected={theme} bind:dirty={themeDirty} />
      </div>
      <div class="prefs-group" id="prefs-updates" role="tabpanel" aria-label="Updates" hidden={app.prefsTab !== 'updates'}>
        <label class="radio">
          <input type="checkbox" checked={app.update?.startup_check ?? true}
            onchange={(e) => app.send({ cmd: 'set_update_check', on: (e.currentTarget as HTMLInputElement).checked })} />
          <span>Check for updates at start-up</span>
        </label>
        <p class="meta">Once per start the app asks GitHub for the latest release (nothing else is sent). It asks before
          downloading anything. This setting applies at once, without Save.</p>
        <div><button class="btn" onclick={() => app.checkForUpdates()}>Check now</button>
          <span class="meta">This is version {app.update?.current ?? app.version?.version ?? '?'}.</span></div>
      </div>
      <div class="prefs-group" id="prefs-recording" role="tabpanel" aria-label="Recording" hidden={app.prefsTab !== 'recording'}>
        <label class="meta" style="display:flex;flex-direction:column;gap:4px">Quantize: clicks snap to
          <select class="pill-select" style="max-width:none;align-self:flex-start" value={app.appearance.record_quantize}
            onchange={(e) => app.send({ cmd: 'set_record_options', quantize: Number((e.currentTarget as HTMLSelectElement).value), latency_ms: app.appearance.record_latency_ms })}>
            <option value={1}>1/16 (a sixteenth)</option>
            <option value={2}>1/8 (an eighth)</option>
            <option value={4}>1/4 (a beat)</option>
          </select>
        </label>
        <label class="meta" style="display:flex;flex-direction:column;gap:4px">Latency (ms)
          <input class="num-input mono" type="number" min="-500" max="500" step="5" value={app.appearance.record_latency_ms}
            onchange={(e) => app.send({ cmd: 'set_record_options', quantize: app.appearance.record_quantize, latency_ms: Math.max(-500, Math.min(500, Math.round(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} />
        </label>
        <p class="meta">If your clicks land late on the grid every time, raise the latency: a click then counts that
          many milliseconds earlier (negative values: later). Clicks with the mouse in Resolume's interface are rarely
          tight; 1/8 or 1/4 helps. Both apply at once, without Save, also to a recording that runs.</p>
      </div>
      <div class="prefs-group" id="prefs-videos" role="tabpanel" aria-label="Video Library" hidden={app.prefsTab !== 'videos'}>
        <label class="meta" style="display:flex;flex-direction:column;gap:4px">Preview pictures per clip
          <select class="pill-select" style="max-width:none;align-self:flex-start" value={videos?.shots ?? 3} disabled={!videos}
            onchange={(e) => app.send({ cmd: 'vlib_set_shots', count: Number((e.currentTarget as HTMLSelectElement).value) })}>
            {#each { length: MAX_SHOTS } as _, i (i)}<option value={i + 1}>{i + 1}</option>{/each}
          </select>
        </label>
        <p class="meta">Taken at even distances over the clip's length and shown when you move the mouse across it. A new
          number applies at once, without Save: the pictures of all clips are made again in the background, and each clip
          keeps its old ones until then. More pictures take longer and need more disk space.</p>
        <div class="caps">Index</div>
        <div><button class="btn" onclick={() => app.send({ cmd: 'vlib_reindex' })}
          disabled={!videos?.folders.length || videos.scan.running}>Re-index all clips</button>
          {#if videoProgress}
            <button class="btn" onclick={() => app.send({ cmd: 'vlib_stop' })} disabled={videos?.scan.phase === 'stopping'}>Stop</button>
          {/if}
          <span class="meta">{videoProgress ?? (videos?.folders.length ? `${videos.clips} clips` : 'No library folders yet: add one in the Video Library tab.')}</span></div>
        <p class="meta">Reads every clip again and makes new pictures, also for clips that failed. Tags, status, ratings and
          notes stay. For new, changed and moved clips, <strong>Scan</strong> in the Video Library tab is enough.</p>
      </div>
      <div class="prefs-group" id="prefs-remote" role="tabpanel" aria-label="Remote" hidden={app.prefsTab !== 'remote'}>
        <label class="radio">
          <input type="checkbox" checked={app.appearance.remote_ui}
            onchange={(e) => app.send({ cmd: 'set_remote_ui', on: (e.currentTarget as HTMLInputElement).checked })} />
          <span>Allow access from other computers</span>
        </label>
        <p class="meta">Other computers and tablets on the same network can open the sequencer's UI in a browser and
          control everything, without a password. Only turn it on in a network you trust. Off: only this computer.
          Applies when the app starts next time.</p>
        {#if remote}
          {#if remote.exposed && remote.urls.length}
            <div class="caps">Open on the other computer</div>
            {#each remote.urls as u (u)}<div><code>{u}</code></div>{/each}
            <p class="meta">Windows' firewall must let the sequencer in (open-firewall.cmd in the release folder does
              that, or answer Windows' question when the app starts).</p>
          {:else if remote.exposed}
            <p class="meta">Open to other computers, but this computer has no network address right now.</p>
          {:else if app.appearance.remote_ui}
            <p class="meta"><strong>Restart the app</strong> to open it to other computers.</p>
          {:else}
            <p class="meta">Right now only this computer can open the UI.</p>
          {/if}
          {#if remote.exposed && !app.appearance.remote_ui}
            <p class="meta"><strong>Restart the app</strong> to close it to other computers.</p>
          {/if}
        {/if}
      </div>
      <div class="prefs-group" id="prefs-log" role="tabpanel" aria-label="Log" hidden={app.prefsTab !== 'log'}>
        <label class="radio">
          <input type="checkbox" checked={app.appearance.debug_log}
            onchange={(e) => app.send({ cmd: 'set_debug_log', on: (e.currentTarget as HTMLInputElement).checked })} />
          <span>Log debug messages</span>
        </label>
        <p class="meta">Adds details to the Console tab and the log file: every OSC message sent to Resolume and when
          Resolume confirmed each trigger. For finding problems; off for a show (it writes many lines). This setting
          applies at once, without Save.</p>
      </div>
      </div>
      <div class="actions">
        {#if app.prefsTab === 'outputs' || (app.prefsTab === 'clock' && source === 'midi')}
          <button class="btn" onclick={load} disabled={loading}>Refresh MIDI ports</button>
        {/if}
        {#if themeDirty}<span class="meta">Theme changes not saved yet: save them as a theme, or discard them.</span>{/if}
        <div class="spacer"></div>
        <button class="btn" onclick={close}>Cancel</button>
        <button class="btn primary" onclick={save} disabled={loading || themeDirty}>Save</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .prefs { width: min(780px, 94vw); max-height: 90vh; outline: none; }
  .prefs-body { overflow-y: auto; min-height: 0; flex: 1 1 auto; padding-right: 4px; }
  .prefs-group[hidden] { display: none; }
  .prefs-group { border: 0; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .prefs-group p { margin: 0; }
  .prefs-ports { display: flex; flex-direction: column; gap: 2px; max-height: 260px; overflow-y: auto; padding: 4px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--track); }
  .prefs-port { display: flex; align-items: center; gap: 8px; padding: 6px 8px; border-radius: var(--radius-sm); cursor: pointer; }
  .prefs-port:hover { background: var(--control); }
  .prefs-port input { accent-color: var(--accent); }
  .prefs-shift { display: grid; grid-template-columns: 120px 90px 1fr; align-items: center; gap: 8px; }
  .prefs-shift input { width: 100%; box-sizing: border-box; }
  .prefs-error { color: var(--err-text); }
  .actions { align-items: center; flex-wrap: wrap; }
  .actions .spacer { flex: 1; }
</style>
