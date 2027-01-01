<script lang="ts">
  import { app } from './lib/app.svelte';
  import type { ShellAction } from './lib/types';
  import TopBar from './components/TopBar.svelte';
  import SequenceList from './components/SequenceList.svelte';
  import Editor from './components/Editor.svelte';
  import SidePanel from './components/SidePanel.svelte';
  import StatusBar from './components/StatusBar.svelte';
  import SwitchModal from './components/SwitchModal.svelte';
  import Console from './components/Console.svelte';
  import PreferencesDialog from './components/PreferencesDialog.svelte';
  import MenuBar from './components/MenuBar.svelte';
  import AboutDialog from './components/AboutDialog.svelte';
  import LicensesDialog from './components/LicensesDialog.svelte';
  import ShortcutsDialog from './components/ShortcutsDialog.svelte';
  import PluginDialog from './components/PluginDialog.svelte';
  import UpdateDialog from './components/UpdateDialog.svelte';
  import LutTab from './components/LutTab.svelte';
  import StemsTab from './components/StemsTab.svelte';
  import DecksTab from './components/DecksTab.svelte';
  import LibraryTab from './components/LibraryTab.svelte';
  import VideoLibraryTab from './components/VideoLibraryTab.svelte';
  import PatternsTab from './components/PatternsTab.svelte';
  import Splitter from './components/Splitter.svelte';

  // Panel widths of the Sequencer tab (drag the handles; remembered in this browser / window).
  const PANELS = { left: { min: 180, max: 480, initial: 260 }, right: { min: 240, max: 560, initial: 320 } };
  const PANEL_KEY = 'seq.panelWidths';
  function loadWidths(): { left: number; right: number } {
    try {
      const v = JSON.parse(localStorage.getItem(PANEL_KEY) ?? '{}');
      const pick = (x: unknown, p: { min: number; max: number; initial: number }) =>
        typeof x === 'number' && x >= p.min && x <= p.max ? x : p.initial;
      return { left: pick(v.left, PANELS.left), right: pick(v.right, PANELS.right) };
    } catch {
      return { left: PANELS.left.initial, right: PANELS.right.initial };
    }
  }
  let widths = $state(loadWidths());
  $effect(() => {
    const v = JSON.stringify(widths);
    try {
      localStorage.setItem(PANEL_KEY, v);
    } catch {
      /* private mode: not remembered */
    }
  });

  // Global shortcuts (SPEC §9.3). Inputs keep their own keys.
  function onKey(e: KeyboardEvent) {
    if (app.desktop && (e.ctrlKey || e.metaKey) && !e.altKey) {
      // Window shortcuts of the desktop shell (it has no native menu; keys typed in here stay in the page).
      const keys: Record<string, ShellAction> = { '=': 'zoom_in', '+': 'zoom_in', '-': 'zoom_out', '0': 'zoom_reset', q: 'quit' };
      const action = keys[e.key.toLowerCase()];
      if (action) {
        e.preventDefault();
        app.send({ cmd: 'shell', action });
        return;
      }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && ['1', '2', '3', '4', '5', '6', '7', '8'].includes(e.key)) {
      e.preventDefault();
      app.setTab(({ '1': 'sequencer', '2': 'video', '3': 'luts', '4': 'decks', '5': 'library', '6': 'stems', '7': 'console', '8': 'patterns' } as const)[e.key as '1']);
      return;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key === ',') {
      e.preventDefault();
      app.prefsOpen = true;
      return;
    }
    if (app.prefsOpen || app.dialog) return; // dialogs handle their own keys
    const patterns = app.tab === 'patterns';
    if (app.tab !== 'sequencer' && !patterns) return; // editor shortcuts only in the editors
    const t = e.target as HTMLElement;
    if (t.closest('input, select, textarea, [contenteditable]')) return;
    if (t.closest('[role="menubar"]')) return; // Space/Enter/arrows belong to the menu bar
    const view = app.selected;
    const deck = app.viewDeck;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
      e.preventDefault();
      if (patterns) app.pattern({ do: e.shiftKey ? 'redo' : 'undo' });
      else app.send({ cmd: e.shiftKey ? 'redo' : 'undo' });
      return;
    }
    if (e.key === 'Escape') {
      app.clearSelection();
      return;
    }
    if (view && !patterns && !e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === 'm') {
      e.preventDefault();
      app.addSectionHere(view); // SPEC §9.3
      return;
    }
    if (view && app.selectedSection != null && (e.key === 'Delete' || e.key === 'Backspace')) {
      e.preventDefault();
      app.edit({ op: 'delete_section', seq: view.sequence.id, section: app.selectedSection });
      app.selectedSection = null;
      return;
    }
    if (e.key === ' ' && view && deck) {
      e.preventDefault();
      if (patterns) {
        // Plays the shown pattern from the next bar, or stops it (SPEC §20).
        if (app.run(view.sequence.id)) app.pattern({ do: 'stop' });
        else app.tapPattern(view.sequence.id);
        return;
      }
      if (e.shiftKey) app.cue(view, deck); // SPEC §3.3
      else app.toggle(view, deck);
      return;
    }
    // Copy the selected steps, paste them at the end of the lane (SPEC §9.3).
    if (view && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'c') {
      if (app.copySteps(view)) e.preventDefault();
      return;
    }
    if (view && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'v') {
      if (app.pasteSteps(view)) e.preventDefault();
      return;
    }
    const sel = app.selectedStep;
    if (!view || !sel) return;
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      const run = app.stepSelection;
      if (run && run.to > run.from) {
        app.edit({ op: 'remove_steps', seq: view.sequence.id, lane: run.lane, index: run.from, count: run.to - run.from + 1 });
      } else {
        app.edit({ op: 'remove_step', seq: view.sequence.id, lane: sel.lane, index: sel.index });
      }
      app.selectedStep = null;
      app.selectedRange = null;
    } else if (e.key.toLowerCase() === 't') {
      // Tie the selected step to the one before, or untie it (SPEC §6 tie).
      const step = view.sequence.lanes[sel.lane]?.steps[sel.index];
      if (step) app.edit({ op: 'set_step_tie', seq: view.sequence.id, lane: sel.lane, index: sel.index, tie: !step.tie });
    } else if (e.key.toLowerCase() === 'r') {
      app.edit({ op: 'insert_step', seq: view.sequence.id, lane: sel.lane, index: sel.index + 1, step: { clip: null, length: patterns ? 4 : 16 } });
      app.selectedStep = { lane: sel.lane, index: sel.index + 1 };
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="app">
  <MenuBar />
  <TopBar />
  {#if !app.connected}
    <div class="banner">Not connected to the sequencer app · retrying…</div>
  {:else if app.structure?.model_error}
    <div class="banner">Sequence file problem (read-only until fixed): {app.structure.model_error}</div>
  {/if}
  {#if app.tab === 'console'}
    <Console />
  {:else if app.tab === 'patterns'}
    <div class="body pat-body" style:--right-w="{widths.right}px">
      <PatternsTab />
      <Splitter bind:width={widths.right} side="right" label="Resize the inspector" {...PANELS.right} />
      <SidePanel />
    </div>
  {:else if app.tab === 'luts'}
    <LutTab />
  {:else if app.tab === 'stems'}
    <StemsTab />
  {:else if app.tab === 'decks'}
    <DecksTab />
  {:else if app.tab === 'library'}
    <LibraryTab />
  {:else if app.tab === 'video'}
    <VideoLibraryTab />
  {:else}
    <div class="body seq-body" style:--left-w="{widths.left}px" style:--right-w="{widths.right}px">
      <SequenceList />
      <Splitter bind:width={widths.left} side="left" label="Resize the sequence list" {...PANELS.left} />
      <Editor />
      <Splitter bind:width={widths.right} side="right" label="Resize the clip browser" {...PANELS.right} />
      <SidePanel />
    </div>
  {/if}
  <StatusBar />
</div>
<SwitchModal />
<PreferencesDialog />
{#if app.dialog === 'about'}<AboutDialog />{/if}
{#if app.dialog === 'licenses'}<LicensesDialog />{/if}
{#if app.dialog === 'shortcuts'}<ShortcutsDialog />{/if}
{#if app.dialog === 'ffgl'}<PluginDialog />{/if}
{#if app.updateOpen}<UpdateDialog />{/if}
