# Implementation plan

One milestone per Claude Code session. Each milestone ends with: tests green, clippy clean,
checkboxes ticked here, a short summary, and a commit. Don't start the next milestone unasked.

## M0 — Resolume API probe  ✓ done 2026-10-25 (Arena 7.28.1)
Goal: replace every **[verify]** in `docs/SPEC.md` with facts.
- [x] `tools/resolume-probe`: small CLI that talks to a running Resolume (Uli runs it).
- [x] Dump `GET /api/v1/composition` to `docs/samples/composition.json`; document: deck info,
      layer/column/clip structure, clip id, name, media file field, thumbnail change marker,
      composition name field.
- [x] Confirm thumbnail endpoint (by id and by layer/column).
- [x] Confirm deck select (REST and/or OSC) and how the deck change appears on the WebSocket.
- [x] WebSocket: subscribe to a clip's `connected`; record exact message shapes for subscribe,
      update, and composition-changed notifications. Save samples to `docs/samples/`.
- [x] OSC: confirm clip connect and layer clear addresses; confirm 1-based vs 0-based indices.
- [x] Check whether clips on a layer with opacity 0 still report `connected`.
- [x] Check whether a clip's source can be replaced with an image file via the API.
- [x] Write findings to `docs/resolume-api-notes.md` (endpoint, method, payload, sample response).
Done when: every [verify] item is answered in `resolume-api-notes.md`, and SPEC.md is updated.

## M1 — Workspace + data model  ✓ done 2026-10-25
- [x] Cargo workspace with the crates from `CLAUDE.md`, CI-style script for test/clippy/fmt.
- [x] `seq-core` model types + serde for the file format (SPEC §6), with round-trip tests
      against a fixture file.
- [x] Validation (lengths ≥ 1, count ≥ 2, unique names per deck) with clear errors.
- [x] Storage in `seq-app`: load/save `<Composition>.seq.json`, atomic write, debounce.

## M2 — Clip resolution + composition index  ✓ done 2026-10-25
- [x] `CompositionIndex` built from the composition JSON (use M0 samples as fixtures).
- [x] Resolution chain id → name (layer first) → file, per SPEC §4.3; layer lookup by name.
- [x] Tests: renamed clip, moved column, inserted layer, deleted clip, duplicate names.

## M3 — Scheduler (pure)  ✓ done 2026-10-25
- [x] `Scheduler` in `seq-core`: start/stop, ticks → actions, 12 ticks per eighth.
- [x] Lane end behaviours, repeat modes, after-last-pass, snapshot on start.
- [x] Layer ownership and partial takeover; yield/resume; clock-loss freeze/resume.
- [x] Unresolved steps behave as rests.
- [x] Tests with simulated tick streams covering every rule in SPEC §5 and §7.

## M4 — Clock input  ✓ done 2026-10-25
- [x] `clock-in` with midir: list ports, open by name, parse 0xF8/0xFA/0xFB/0xFC.
- [x] Tempo estimate; clock-loss detection; reconnect on port loss.
- [x] `seq-app --list-midi-ports`; a debug mode that prints bar.beat.tick live.

## M5 — Resolume client + mock  ✓ done 2026-10-25
- [x] `tools/mock-resolume` implementing the M0-confirmed REST/WS/OSC surface.
- [x] REST client (composition, thumbnails, deck select), WS client (reconnect, resubscribe),
      OSC sender.
- [x] Integration test: app + mock — composition loads, a trigger produces a confirmed `connected`.

## M6 — Engine wiring (headless)  ✓ done 2026-10-25 (checked by Uli 2026-12-23)
- [x] Engine task: clock + WS + commands → scheduler → OSC; state broadcast.
- [x] SEQ layer binding (§ clips start/stop sequences), deck-switch-on-start flow with timeout,
      deck change stops sequences, manual-override detection, trigger confirmation.
- [x] Temporary CLI commands to start/stop a sequence from a file, for testing against real Resolume.
- [x] Manual test with Uli in Resolume: a 2-lane sequence plays in time with the clock (Uli, 2026-12-23).
      (Automated live run done 2026-10-25: real Arena 7.28.1 + 128 BPM loopback clock, bar
      boundaries 1.875 s ± 0.2 ms, all triggers confirmed. Visual check by Uli done 2026-12-23.)

## M7 — UI server + UI skeleton  ✓ done 2026-10-26
- [x] axum: static files (rust-embed), `/ws` protocol (SPEC §9.6), `/thumbs/...`.
- [x] Svelte app with tokens from `docs/ui/editor-mockup.html`; layout of all four regions.
- [x] Live state: deck tabs + LIVE badge, connection chips, sequence list, read-only lane grid
      with playhead, status bar.

## M8 — Editing  ✓ done 2026-10-26
- [x] Create/rename/duplicate/delete sequences; add/remove lanes; layer and end-behaviour pickers.
- [x] Clip browser with thumbnails and search; drag to lane; resize, reorder, Alt-duplicate, rests.
- [x] Step inspector with resolution status and relink; repeat control; keyboard shortcuts; undo/redo.
- [x] "edited · applies at next start" badge; orphaned-deck handling.

## M9 — Thumbnails  ✓ done 2026-10-26
- [x] Disk cache with change detection; cached thumbnails for inactive decks.
- [x] Sequence mosaic rendering (`image` crate) and "Push thumbnail to Resolume".

## M10 — Hardening  ✓ done (soak test passed, Uli 2026-12-23)
- [x] Long-run test (2 h with mock, simulated 128 BPM): no drift between tick count and triggers (Uli, 2026-12-23).
- [x] Resolume restart, WS drop, MIDI port loss, composition reload — all recover without restart.
      (tests/recovery.rs with the mock; port loss via the injectable clock supervisor.)
- [x] Release build, Windows run instructions in `README.md` (`scripts/release.ps1`).

## M11 — "Sequence" FFGL source plugin (SPEC §12)  (shipped in 0.2.0; boxes below to tidy, see Release 0.5.0)
Follow `ffgl-plugins/AGENTS.md` (verify SDK headers, build and run every test, check the host log).
- [x] M11a probe: minimal source plugin with a `Sequence` text parameter that logs render calls;
      installed in Resolume (Uli restarts Resolume). Record in `resolume-api-notes.md`: render when
      previewed / connected at layer opacity 0, `video.sourceparams` shape, setting the text
      parameter over WS, effect on the custom thumbnail. (Done: notes §11 - all yes.)
- [x] M11b sequencer: `/plugin/v1/sequence?name=` (layout + thumbnail URLs + revision) and
      `/plugin/v1/runtime?name=` (running, pos, pass, bar.beat); auto-set the plugin's `Sequence`
      parameter on `§` clips; tests against the mock. (Done as one line-based endpoint,
      `/plugin/v1/view.txt`, format in crates/seq-app/src/plugin_view.rs.)
- [ ] M11c plugin `ffgl/` (moved from `ffgl-plugins/seq_view/` on 2026-10-27): FFGL 2.1 source, unique 4-char ID, worker thread
      (WinHTTP) polling the sequencer, thumbnails decoded off the render thread (stb_image),
      timeline rendering with playhead; test harness per repo convention (hidden WGL context, real
      FBO, PNG preview); confirmed loading and rendering in Resolume.
- [ ] Docs: plugin README, sequencer README (setup with the plugin instead of Blank).

## 1/16 grid  ✓ done 2026-11-01
- [x] File format v2: step lengths in sixteenths (6 ticks); v1 files migrated on load (×2),
      original kept as `<file>.v1.bak` on the first save (SPEC §3, §6).
- [x] Editor: resize snaps to 1/8, Shift snaps to 1/16; sixteenth ruler ticks when zoomed in.
- [x] Plugin protocol `SEQVIEW 2` (lengths in sixteenths); the plugin still reads `SEQVIEW 1`.

## M12 — Desktop shell (Tauri v2)  ✓ done 2026-11-01
Plan and checkboxes: `docs/M12-desktop-shell.md` (phases A–G). Precedes the open-source release in
`docs/M11-open-source-release.md` (not the "M11" Sequence plugin above).
- [x] Phase A decisions (recorded in the M12 doc)
- [x] Phase B UI port selection and single instance
- [x] Phase C in-process runtime (desktop thread split done with Phase D)
- [x] Phase D Tauri shell (minimised-window timing check moves to Phase G)
- [x] Phase D2 splash screen
- [x] Phase E log capture and Console tab
- [x] Phase F build and packaging (portable exe; zip + sha256 via scripts\release.ps1, WebView2 check)
- [x] Phase G verification (live with Arena + Clock Shifter; three bugs found and fixed; Windows Sandbox
      not possible on Home, the portable zip was tested from a new folder instead; fresh-machine check
      passed 2026-11-01)

## M13 — Slot lanes (positional sequencing, SPEC §4.5)  ✓ done 2026-11-03 (live check passed 2026-12-23)
- [x] M13a probe (2026-11-03): UI drag/drop and the playing-slot case, `GET /layers/{L}` and
      `/layers/{L}/clips/{C}`. Recorded in `resolume-api-notes.md` §15, SPEC §4.5 adjusted.
- [x] `seq-core` model: lane `mode`, slot steps with `column`; file format version 3 (after merging main's
      v2 = sixteenths); v1/v2 load (v1 lengths doubled), slot lanes need v3, `.v<N>.bak` on first save;
      validation; round-trip + migration tests.
- [x] New media dropped onto the playing slot: no yield, no re-trigger; played at its next step (SPEC §4.5).
- [x] Scheduler: `StepTarget::Slot { column }` in the run snapshot; engine triggers the slot by position at send
      time; empty/out of range → clear. Pre-step slot fetch task (SPEC §4.5) feeding the engine by message. Tests incl.
      content swapped while running (silent swap) and empty slot = rest. (Not tested separately: columns
      inserted while running; that is a pushed structural change, handled like any composition push.)
- [x] Edit operations: set lane mode with step conversion (both directions), set step column; undo.
- [x] UI: mode switch in the lane header, `col N` blocks with live slot thumbnails, empty-slot state,
      browser drop onto slot lanes, inspector column stepper,
      column-number overlay (top left) on every clip browser thumbnail.
- [x] Sequence mosaic, `/plugin/v1/view.txt` and the FFGL view show the current slot contents.
- [x] Mock-resolume: slot GET route, silent slot swap and media drop; engine tests for both cases.
- [x] Live check in Resolume (Uli, passed 2026-12-23): swap clips in slots and drop media onto the playing slot while a
      slot sequence runs; also whether the slot's thumbnail updates after a media drop (Resolume kept
      its `last_update`, notes §15; the UI keys thumbnails by content as well).

## M15 — Themes (SPEC §9.7)  ✓ done 2026-11-18 (Windows check passed 2026-12-23)
Asked for on 2026-11-18, before M14: a look of its own instead of the typical generated-app look.
- [x] Direction chosen from a comparison of four looks: Rack (cool slate, cyan accent, square corners,
      condensed labels, no glow) becomes the default; the mockup's tokens and `web/src/tokens.css` updated.
- [x] All UI colours through tokens (the last hard-coded ones replaced), corner radii through
      `--radius-sm/-lg/-pill`, fonts through `--font/--font-label/--font-head/--mono`.
- [x] Five built-in themes, Preferences → Appearance with live preview, Save / Cancel.
- [x] Colour and font editor; save as new theme, save changes, delete; stored in `settings.json`,
      sent to every UI (`appearance`); validated in the app; integration test.
- [x] Fonts bundled (OFL 1.1) with their notices in the third-party licences; `§ SEQ` logo in Unbounded.
- [x] Windows check: desktop window and splash colours, fonts in WebView2, release zip size (Uli, 2026-12-23).

## M16 — Sync SEQ layer (SPEC §7.6)  ✓ done 2026-11-19
Asked for on 2026-11-18: a button that creates the SEQ layer if needed and adds a `§` clip (with the FFGL
plugin) for every sequence of the deck.
- [x] Probe: add layer / column without a body, rename layer and clip, opacity by id (notes §16).
- [x] Probe: load the "1000A Sequence" source by URL (needs the plugin installed, Resolume restarted).
- [x] `seq_core::seq_sync::plan` (pure, unit tests): layer state, missing clips, orphans, empty slots.
- [x] REST: `add_layer`, `add_column`, `clear_clip`, `layer_json`, `video_sources`.
- [x] Worker `seq_app::seq_sync` (fresh REST read, re-plan, act, verify; reports by `Aux::SeqSynced`);
      engine command `SyncSeqLayer`, plan in the live `DeckView`, `seq_sync_busy` in the runtime state.
- [x] UI: `Sync SEQ` button in the sequence list header (live deck), dialog with the plan and the
      "remove `§` clips without a sequence" option.
- [x] Live check with Blank (plugin not installed): create layer, add clips, orphan removal, no-op re-run.
- [x] Live check with the plugin: clips hold "1000A Sequence" and their `Sequence` parameter is bound.
- [x] Docs: SPEC §7.6, §9.2, §9.6; notes §16; manual (Setting up Resolume, Playing live); README.

## M17 — Resolume tempo as clock (SPEC §3.1)  ✓ done 2026-11-19
Asked for on 2026-11-19: follow Resolume's tempo when no MIDI clock is used. Probed: notes §17.
- [x] Probe: tempo, play state, tap and resync over WebSocket and OSC (notes §17); Resolume has no beat phase.
- [x] Setting `clock_source` (`midi` | `resolume`) in settings.json, Preferences → Clock, CLI `--clock resolume`.
- [x] Tick generator (`clock_in::ResolumeClock`, own thread; `thread::sleep` in 1 ms slices instead of a
      waitable timer, Rust's sleep already uses a high-resolution one): 24 PPQN at a given tempo; set tempo,
      pause, resume, resync. Unit tests on the pure `TickPlanner`; jitter example (0.4 ms median, 1.5 ms max).
- [x] Resolume side: tempo, play, resync subscribed by id from each composition push (also with the MIDI
      source), fed to the generator; reconnect stops the ticks until Resolume reports again. Mock Resolume has
      the tempo controller.
- [x] Engine: resync jumps every playing sequence to bar 1 (`Scheduler::rewind_all`: position 0, pass counter
      kept; unit tests); the release update of a press is ignored; Pause/Stop freeze with their own message.
- [x] UI: clock source in Preferences → Clock; chip `RESOLUME 128.0 BPM · press Resync` / `· synced` /
      `· paused` / `· stopped` / `RESOLUME TEMPO · not connected`.
- [x] Live check (2026-11-19, silent test sequence): tempo changes, 3 resyncs (one jump each), Pause/Play
      (no jump), Stop/Play (jump). Release build tested with real clips by the user ("works"). A Resolume
      restart while following its tempo was not checked separately.
- [x] Docs: SPEC §3, §3.1, §9.6, §10, §11; manual (Setting up the clock, Settings, Playing live,
      Troubleshooting, Glossary, FAQ, Interface, Introduction, Installation, Quick start); README, changelog,
      landing page.

## M18 — LUT editor, applied through Resolume's LUT effect  (built 2026-11-22, live check passed 2026-12-23)
Asked for on 2026-11-22: build LUTs in the app and apply them in Resolume live. Probed: notes §18. Resolume's
own **LUT** effect reloads its `.cube` file by itself when the file changes, and its path can be set over the
WebSocket, so the user chose it over an own FFGL plugin (2026-11-22; the plugin idea is dropped).
- **Applying:** the app writes each library LUT as `<data-dir>/luts/<name>.cube`, always as a temp file renamed over
  the old one. Resolume's LUT effect on a clip, layer, group or the composition points at that file (`LUT 3D`,
  `ParamFile`); its `Opacity` is the mix. It keeps working without the sequencer (the file stays on disk).
- **Live edits:** dragging a control rebakes and rewrites the file, throttled (about 10 writes per second at most,
  the last value always written); off the engine task. Every LUT effect using that file updates.
- **LUT library** in a new LUT tab:
  - library actions: new, duplicate, rename, delete, import `.cube` (1D/3D, resampled to 33³), export;
  - grading controls: exposure, contrast, temperature/tint, saturation, and lift/gamma/gain per channel;
  - **RGB curves** (master + R, G, B, monotone spline) from the start;
  - an imported table can be the base under the controls;
  - before/after preview (WebGL2, same baked table) on bundled test images and clip thumbnails.
- **Binding by reference:** the LUT effect's `LUT 3D` path is the link, saved by Resolume with the composition.
  - The app finds LUT effects in the composition JSON whose path is in its luts folder ("used by").
  - "Apply to…" lists all LUT effects and sets the chosen one's `LUT 3D` over the WebSocket.
  - Renaming a LUT renames the file and rewrites the path of the effects using it; deleting warns when in use.
- **Code and storage:** colour math only in a new pure crate `lut-core`; `<data-dir>/luts/<name>.lut.json`
  (versioned: params, curves, optional imported base table) next to the baked `<name>.cube`.

Tasks:
- [x] Probe (2026-11-22, notes §18): FFGL effect params at composition, layer and clip level; a 3D texture in an
      FFGL effect works; Resolume's LUT effect: `LUT 3D` path, reload on overwrite and on rename, path set over WS.
- [x] Check before relying on them (Uli, 2026-12-23: works; a reload usually takes under a second): Resolume with a 33³ `.cube` (probed only 17³), `DOMAIN_MIN/MAX`, and how fast
      it reloads during a fast drag (pick the write throttle from it).
- [x] `lut-core`: params, curves, bake to 33³, `.cube` read/write (1D/3D, domain), tests.
- [x] App: library storage, throttled atomic `.cube` writes, WS commands, LUT effect discovery (composition,
      layers, live deck's clips; not layer groups) and "apply to", mock-resolume effect parameters. Tests.
- [x] Web UI: LUT tab (Ctrl+2), library, controls, curve editor, WebGL2 preview, import/export, "used by",
      "Use <LUT>". Checked against the mock with Playwright.
- [x] Docs: SPEC §14, manual page "Colour LUTs" with screenshots, interface, shortcuts, glossary, README,
      changelog, landing page.

## M14 — In-app update  (planned 2026-11-04; built 2026-11-25; Windows test passed 2026-11-26; SPEC §15)
Goal: the user can check by hand whether a newer release exists, and install it from the app. Work out the
details in SPEC first (new section), then build it.

Decided (2026-11-04):
- ~~**Only by hand**~~ Changed 2026-11-25: a check **once at start-up** (Download and install / Skip this version /
  Later; off in Preferences or with `--no-update-check`), and **Help → Check for updates…** by hand (SPEC §15).
- **If a newer release is found:** show its version and release notes, and offer to install it.
- **Binary replacement (decided 2026-11-23): full replacement** by a helper after the app quits, with rollback
  (outline in `docs/release-0.5-plan.md` §D). Part of release 0.5.0.

Open points for the SPEC section:
- **Privacy texts:** the privacy note and the code signing policy (`site/landing/privacy.html`,
  `code-signing.html`: "no update check") and SECURITY.md say the app contacts nothing but Resolume. Reword them
  to: no automatic contact; **Check for updates** asks GitHub only when the user chooses it.
- **Source:** `GET https://api.github.com/repos/ghostrider/clip-sequencer/releases/latest` (no login). Compare
  semver with our version; ignore drafts and pre-releases. Network work in its own task, never on the timing path.
- **Binary replacement (to be decided):** e.g. rename the running exe and move the new files in, then restart; or
  a small helper that swaps the files after the app quits; or only download and open the folder. Whatever is
  chosen: verify the download first (`SHA256SUMS.txt`, and the signature once releases are signed through
  SignPath; the hash alone comes from the same place as the zip), touch only the `clip-sequencer` folder and never
  the data folder, keep the old version until the new one started, not while a sequence runs, and fall back to
  opening the release page if the folder isn't writable.
- **FFGL plugin:** after an update, the existing "FFGL plugin update available · Update…" hint takes over.
- **Console program:** `seq-app-cli --check-update` (and possibly `--update`).

Tasks (to refine when it starts):
- [x] SPEC section: the menu entry, the dialog, the check, the replacement once decided, failure and rollback.
- [x] Update check (GitHub API, version compare) with tests against a local fake release server.
- [x] Menu entry Help → Check for updates… (one menu bar for the desktop app and the browser UI since 0.4) and the
      result dialog ("up to date" / new version with notes / error); the check at start-up with Download and install /
      Skip this version / Later; Preferences → Updates.
- [x] Download, verification and binary replacement (helper = the new seq-app-cli, decided 2026-11-25), with
      rollback; `scripts/fake-update-source.mjs` and `--update-source` for testing (docs/RELEASING.md).
- [x] Privacy note, code signing policy, SECURITY.md, manual (installation → updating), README.
- [x] Test on Windows: no update, update found, no network, read-only folder, Resolume running with the plugin
      (with Uli 2026-11-26, 0.4.0 → 0.4.1, all passed), and the rollback (a broken 0.4.2: the old version came
      back). Found: the helper waited the full 60 s for a version that had already quit; now it rolls back at once
      when the new version quits, and waits 30 s for one that hangs.

---

# Release 0.5.0  (planned 2026-11-23/24)

Decided with Uli on 2026-11-23/24 (background and rejected ideas: `docs/release-0.5-plan.md`). Spec: format v4
(SPEC §6), quantized start (§3.2), starting a running sequence (§7.1), transitions per step (§7.7), editor (§9.3,
§9.4), in-app update (§15). Order: M19 first (everything else builds on the format); M21's probe needs Uli and
Resolume and can run whenever he has time; the rest in the order below. One milestone at a time, as always.

## M19 — Sequence file format v4 (SPEC §6)  ✓ done 2026-11-24
- [x] `seq-core` model: `start` object (`immediate` / `beat` / `bar` + `bars`), `sections`, lane and step
      `transition`, step `when`, `choices` + `pick`; strict serde forms (`deny_unknown_fields`, the repr pattern of
      `repeat`).
- [x] Load v1–v3 (`start: "immediate"` → object), v4; refuse > 4; first save writes v4 and keeps `.v<N>.bak`.
- [x] Validation for every new field (ranges, "only with" rules, kinds matching the lane mode, sorted sections).
- [x] Clip resolution (§4.3) and relink for every choice; unresolved marks per option.
- [x] Edit operations with undo (SPEC §9.6 list) and their protocol; round-trip, migration and validation tests.
- [x] The app keeps playing as before: new fields are carried but not acted on yet (the scheduler ignores them
      until their milestone); `--validate` reports v4 errors.
- [x] Samples: update `docs/samples/demo.seq.json` to v4 (keep a v3 copy for the migration test).

## M20 — Quantized start, cue, mute/solo (SPEC §3.2, §3.3, §7.8; G1, G2)  ✓ done 2026-11-25
- [x] Bar phase in the engine: MIDI Start, Resync (and Play after Stop), else first tick; `bar phase not synced`.
- [x] Scheduler (pure): pending starts with a target tick, ▶ again = now, Stop cancels, recompute on a phase reset,
      freeze with the clock; `§` starts wait too; deck switch first. Unit tests on boundaries.
- [x] UI: start mode in the editor header, `starts in …` on card and header.
- [x] SPEC section for **cue** (G1): how to cue (card action, key), cue points (start mode, end of the current pass
      of a running sequence, next 8/16 bars), one cue or a queue, cancelling; then build it.
- [x] SPEC section for **mute/solo** (G2): lane header buttons, a muted lane counts but doesn't trigger and comes
      back at its next step, solo = mute the others; not saved; what a mute does to the layer (clear or hold);
      then build it.
- [x] Docs: manual (Playing live), shortcuts, changelog.

## M21 — Transitions per step (SPEC §7.7; A)  ✓ done 2026-11-27
- [x] **Probe** with Uli in Resolume (`tools/resolume-probe`), recorded in notes §19 with samples: set layer
      `transition.duration` / `blend_mode` over WS (by id, by path; units); a set just before an OSC `connect` (same
      tick, 1 ms, 1/16 ahead); changing it during a running fade; does a layer clear fade; what `layer_determined`
      covers; do the param ids survive a deck switch / reload. Adjust SPEC §7.7 to the findings.
      Done 2026-11-27 (notes §19, Arena 7.29.0; reload not probed). Decided: the stop's clear uses the original.
- [x] Scheduler (pure): the transition each step gets (rules 1–4), decided one sixteenth ahead together with the
      condition and pick; "original" bookkeeping per layer (take over, hand over, release, user change). Tests.
      Done 2026-11-27: `scheduler` (`Fade`, `SetTransition`, `TransitionReleased`; waits for a running fade) and
      `seq_core::transition` (originals, seconds, own vs. user changes).
- [x] Engine + `resolume-client`: subscribe layer transition params by id, send ahead, tempo-change resend
      (throttled), 10 s cap, restore after clear, user-change detection, `transitions-pending.json` and restore on
      reconnect. Mock-resolume layer transition params. Integration tests: stop, finish, Stop all, deck change,
      takeover, user change, crash restore.
      Done 2026-11-27 (`engine/fades.rs`; the restore goes before the clear, decided 2026-11-27). Deck change
      and finish are covered by the scheduler tests and the finish test; no engine test of its own for a deck change.
- [x] UI: new token `--fade` (tokens.css, themes.ts, mockup); fade wedge, labels, own vs. inherited, cut, `›`,
      warnings; lane default chip; inspector Transition. Checked with Playwright against the mock.
      Done 2026-11-27 (`lib/fade.ts`, `FadePicker.svelte`; the lane chip edits in a small popover so the lane
      header keeps its height). Warnings use the clock's BPM, 120 without a clock.
- [x] Live check with Uli; docs: manual page "Transitions", changelog, README.
      Docs written 2026-11-27 (manual `transitions.md` with shots from the mock; `site/screenshots.mjs` doesn't
      make them yet). Live check passed 2026-11-27: fades, set ahead, other lane untouched, restore on stop (a cut),
      the user's value kept, restore after the app was killed.

## M22 — Pass conditions and choices (SPEC §6; G4, G5)  ✓ done 2026-11-25 (UI not yet checked in a browser)
- [x] Scheduler (pure): evaluate `when` per pass (loops of a short lane share the pass), `last` with count/once,
      infinite rules; pick (`cycle` counter per run, `random` from the engine's seed). Unit tests incl. a condition
      false (nothing sent) and a picked rest / unresolved option.
- [x] FFGL view and sequence mosaic: show option 1 (or the option playing). Both show option 1.
- [x] UI: condition chip and `1/3` badge on blocks, inspector Play on and Choices (add from the browser by drag onto
      the inspector, reorder, relink), warning for `last` with infinite repeat.
- [x] Docs: manual (Editing), changelog.

## M23 — Section markers (SPEC §6, §9.3; G7)  ✓ done 2026-11-25 (UI not yet checked in a browser)
- [x] UI: flags in the ruler, lines through the lanes, add (`M`, context menu), move, rename, delete, greyed beyond
      the end; guide lines 8/16/32/off as a view setting in `settings.json`.
- [x] Docs: manual, shortcuts, changelog.

## M24 — Starting a running sequence (SPEC §7.1; C)  ✓ done 2026-11-25
- [x] Engine: ▶ on a running sequence restarts but keeps the `§` link; the `§` clip connecting adopts the run;
      `§` connecting while pending links the pending start. Tests for every order.
- [x] Remove the "one place at a time" limitation from README and manual (Playing live); changelog.

## M25 — Record from Resolume (SPEC §7.9; G6)  ✓ done 2026-11-27
- [x] SPEC section: arm per sequence (which lanes, overwrite or insert, count-in), snap to 1/16, what a click on a
      layer without a lane does (new lane?), stop recording, undo as one step; slot lanes record columns.
      Done 2026-11-27 (§7.9): loops until Stop, one take per pass written at its end (one undo each) and played
      back the next pass; overwrite from the first click to the pass end; new layers get a lane.
      Recorded steps carry the transition Resolume used for the click (layer's or the clip's own), added the same day.
- [x] Probe with Uli: WS messages for clip clicks and the layer Clear button made by hand (shape, timing; a clear vs.
      switching clips), the transition values in effect when clicking (layer and clip own), notes §20.
      Done 2026-11-27: a clear is known by its `Disconnected` (one fade late), a fade end by another clip connected.
- [x] Pure part (`seq-core`): a take (clicks per layer, snapped) applied to a sequence (write out short lanes,
      overwrite, new lanes, slot columns, stop position); tested. Done 2026-11-27 (`seq_core::record`).
- [x] Engine: arm/disarm, loop while recording, clicks → take (own triggers and the SEQ layer excluded), yield from
      the first click, write the take at the pass end as one undo step and play it the next pass. Mock tests.
      Done 2026-11-27 (`engine/record.rs`; `Scheduler::set_next_pass` swaps the spec at the boundary).
- [x] UI: ⏺ arm in the editor header, `armed` / `REC` on the card and the editor. Checked with Playwright.
      Done 2026-11-27. The lane head keeps its height while running: M/S replace ▲▼, the yielded pill resumes the
      lane (no extra button), a lane yielded to recording shows `rec`.
- [x] After the first live checks (2026-11-27): punch in instead of overwrite, clicks shown at once, pattern length
      for empty sequences, held Piano clips overwrite, ties (format v4 `tie`) and clips running on over the loop;
      design round: lane inspector, count-in and sync chip, live take marks, ties on the grid, quantize and latency
      (Preferences → Recording), per-lane ⏺, new lanes switch, punch in / replace.
- [x] Docs (manual, changelog, README) and a live check with Uli. Live checks passed 2026-11-27 (design round too).

## M26 — Pre-show check (G16)
- [ ] Probe: the clip play mode field (Loop / Play once …) and the clip duration, notes §19 or §20.
- [ ] SPEC section: what is checked (unresolved clips and choices, missing layers, Beat Snap on (`clipbeatsnap`,
      notes §2), clips with their own transition, unknown blend modes, clips shorter than their step that don't
      loop, `last` with infinite repeat), where it shows (button, dialog, jump to the step).
- [ ] Build (pure checks in `seq-core` where possible), UI, docs.

## M27 — LUT preview side by side (requested by Uli 2026-11-25, SPEC §14.4)  ✓ done 2026-11-25 (not yet checked in a browser)
- [x] LUT tab preview: instead of the movable split, two panels next to each other: left the sample image as it is,
      right the same image with the LUT applied. Both scale the image to fit their panel (aspect kept, no cropping).
- [x] Keep the current sample images (and the "your clips" source); SPEC §14.4 and the manual (LUTs) updated.
- [x] Test images: the Kodak Lossless True Color Image Suite (decided with Uli 2026-11-25; 24 JPEGs in
      `web/public/kodak`, README and licence list entry). Not "Lenna": it is not free of copyright (a 1972 Playboy
      photo) and many journals no longer accept it.
- [x] New screenshot `site/manual/src/images/luts-tab.png` (`site/screenshots.mjs`, needs Playwright); also the update
      dialog, Preferences → Updates, and sections and badges in the editor and overview (2026-11-26).

## M28 — Remote Resolume (requested by Uli 2026-11-26)
Resolume runs on a computer next to the projector (short HDMI cable), the sequencer on another one further away,
connected over Ethernet. Today everything assumes one machine (`127.0.0.1`), although `--resolume-host` exists.
- [ ] Probe with Uli on two machines: REST, WebSocket and OSC to Resolume over the LAN (Resolume's web server and
      OSC input bound to the network, firewall), latency and jitter of OSC triggers, thumbnails; notes new §.
- [ ] SPEC section: what works remotely and what needs the Resolume machine — files Resolume must read from its own
      disk (LUT `.cube` files, M18; media dropped onto slots, M13), the FFGL plugin, which polls the sequencer on
      localhost (§12: needs the sequencer's address and the UI server bound beyond `127.0.0.1`, see its security note),
      "Resolume running" detection and FFGL install/update (local only), latency compensation per host.
- [ ] Build, docs (manual: two-machine setup), live check with Uli.

## M29 — UI access from other computers (requested by Uli 2026-11-26)
Today the UI server answers only on `127.0.0.1` (SPEC §12.2). Let another computer on the network open the UI.
- [ ] SPEC section: a setting "Allow access from other computers", **off by default**, in the Preferences dialog
      (and a command-line flag); when on, the server also listens on the network (all interfaces or a chosen
      one); what it means for security (anyone on the network can control the show: access key or PIN?, the
      Origin check of §12.2 with other hosts, a warning in the dialog, Windows firewall prompt); does a change
      apply at once or after a restart; the address to open shown in Preferences.
- [ ] Build: setting in the preferences file, bind address in `seq-app`, Preferences UI, tests (off: no answer
      on the LAN address; on: answers, foreign Origin still refused).
- [ ] Docs: manual (Preferences, privacy/security), README, SECURITY.md, changelog. Shares the network part with M28.

## M30 — Stems tab: per-stem control signals (requested by Uli 2026-12-19)
Live HPSS analysis of the DJ output (booth or master out into an audio interface) gives per-stem control signals
(kick, snare/clap, hats, bass, melodic, vocal presence, texture), sent to Resolume over OSC. Only numbers, never
audio, so it works with Tidal, Beatport streaming or files alike. Design doc: "Real-time HPSS stem analyser for VJ
control" (2026-12-19). The UI is open; the tab is a placeholder until the engine is in. It is named
"Stems (Experimental)" and sits right of Library, before Console (2026-12-23); drop "(Experimental)" when M30 is done.
- **Code:** DSP in a new pure crate `stems-core` (no IO, no clock, like `lut-core`); audio input, threads and OSC in
  `seq-app`, off the engine task (nothing on the sequencer's timing path may wait for it).
- **Later:** per-track feature cache keyed by track ID from a deck adapter (StageLinQ, Pro DJ Link), replayed by
  playhead with an early-send offset.

Tasks:
- [x] Scaffold (2026-12-19): `stems-core` crate (HPSS params, pseudo-stem bands), Stems tab (Ctrl+4) with placeholder.
- [x] Test material + offline prototype: replaced (2026-12-20) by tuning in Rust directly, with `examples/analyse_wav`
      and the plot scripts; test material are Uli's own tracks (next task).
- [x] `stems-core` HPSS (2026-12-19): streaming STFT (Hann, amplitude-normalised), sliding sorted-window medians,
      dual harmonic estimate (causal fast path for percussive, centred split P/H/R with `lookahead()` = 8 frames),
      soft masks with margin. Tests on synthetic tones and clicks; `examples/throughput` ≈ 37× real time on a
      2-core cloud VM.
- [x] `stems-core` features (2026-12-20): `StemAnalyser` → one `StemFrame` per hop (levels 0..1, envelopes dB,
      triggers with velocity, brightness). Trigger rules beyond flux + median threshold: level floor (18 dB under the
      stem's recent peak), snare dominance (−10 dB vs the other percussive bands). Normaliser with presence floor
      (30 dB under the loudest stem reads 0); bass ducked 250 ms after a kick. Bands changed after measuring: snare
      800 Hz–5 kHz, texture 3–16 kHz. `examples/analyse_wav` (CSV) + `scripts/plot_features.py`, `scripts/make_demo.py`.
      On the synthetic demo: kick 95/96 (first beat in warm-up), snare 16/16, hats 96/96, 9–19 ms after the hit.
- [ ] Tune on real tracks (Uli's own files): open points are kick tails in bass (~0.2 residual), bass notes with
      sharp attacks firing the kick (8 of 64 in the demo), normaliser start-up, brightness in drum-only parts.
      Then golden files from those clips.
- [ ] `seq-app`: audio input (`cpal`), lock-free hand-off, analysis thread, OSC output (address map from the design).
- [ ] Stems tab: input device and level, meters per stem, thresholds, beat-gate toggle, OSC target. Decide the layout first.
- [x] Beat gate in `stems-core` (2026-12-20): kick triggers only near a beat, off by default (`FeatureParams::beat_gate`, `StemAnalyser::set_beat_gate` / `set_beat_grid`). On five real tracks kick precision 0.42 → 0.95 at the same recall (with the fitted grid standing in for the clock).
- [ ] Beat gate in the app: grid from the MIDI clock (mapped to audio time, with a latency offset), on/off toggle in the Stems tab.
- [x] Stem tagger (2026-12-20, dev tool, `tools/stem-tagger`): browser page + local server; tags kicks, snares and breaks as overrides on top of the auto annotation (`tune … detected`). File format in its README.
- [x] Track library in the app: done in M33 (Library tab, `library_add_file` / `library_analyse`). Left for the tuning
      above: scoring over the library instead of `grid.txt`.
- [x] Waveform sidecar at import (done in M33 as `<entry>/waveform.bin`, 10 ms frames, no separate overview: the
      UI derives it) (requested by Uli 2026-12-20): 3-band waveform (bass, mids, highs; the tagger's
      colours), one byte per band per 10 ms (~90 KB for 5 min) plus a coarse overview (~1000 points), in a small
      binary file `<name>.wave.bin` (header: version, rate, step, bands). Computed in `stems-core` (pure), written by
      the app. For showing the playing track offline later, with grid, structure and kicks drawn on top.
- [x] Track key for matching (done in M33: audio hash, file name, title + artist + length, and the waveform
      alignment) (requested by Uli 2026-12-20): store title, artist, duration and a hash of the decoded
      audio per library entry, so a live "track playing" message can be mapped to its entry even when the paths
      differ between the DJ setup and this machine. Acoustic fingerprint (other encodings of the same track) later.
- [ ] Live check: latency (loopback + 240 fps video), 3 h soak.
- [ ] Docs: SPEC section, manual page, changelog.

## M31 — StageLinQ probe (requested by Uli 2026-12-20, after M30)
Denon decks announce the loaded/playing track, deck, position and tempo over StageLinQ. Nothing is known here yet:
don't guess message shapes.
- [x] Probe with Uli's Prime GO+ (2026-12-21): discovery, directory handshake, StateMap, BeatInfo, FileTransfer,
      Engine library (m.db, overview waveforms, beat grids); findings in `docs/stagelinq-notes.md`. Standalone deck
      view `tools/deck-view` (Node) behind a `DeckSource` facade; TCNet adapter from the published spec
      (`docs/tcnet-notes.md`) with a test sender, not yet checked against a real Bridge.
- [x] Decided (2026-12-23): Decks tab in the app (M32), track library and annotations shared with the tagger (M33).

## M32 — Decks tab (requested by Uli 2026-12-23)
What the DJ decks play, in the app: track, waveform, beat grid, playhead. Read-only towards the DJ gear.
- [x] `deck-link` crate (2026-12-23): facade (deck states, positions, track analysis), `DeckHub` (runs the chosen
      source, caches tracks, fetches new tracks ahead), StageLinQ and TCNet adapters ported from `tools/deck-view`.
      Own tasks only, nothing on the timing path. Example: `cargo run -p deck-link --example decks -- tcnet`.
- [x] `seq-app`: source in the settings (`deck_source`, default off: nothing is sent on the network), `decks` and
      `deck_positions` (20 Hz, only while the tab is open) over `/ws`, `set_deck_source`, `/api/decks/track`;
      goodbye on the network at shutdown.
- [x] Decks tab (Ctrl+5): source picker, status, decks 1–2 always (2×2 grid with four), zoom view and overview,
      bar and 16-bar lines, band toggles, bar shift per track, bright/club waveform colours, legend.
      Checked in a browser against the TCNet test sender.
- [x] Live check of the Rust StageLinQ adapter on the GO+ (2026-12-23, `examples/decks.rs`): connected
      (JP11 5.0.4), deck states, library copy, waveforms (1024 points) and grids, playheads, play/pause.
- [x] Pan through the waveform (2026-12-23): drag or Shift+wheel in the zoom view, click/drag in the overview; the
      view stays put and the playhead moves through it; "Back to live" button, double-click (this deck), L (all
      decks); a new track returns to live. Checked in a browser against the TCNet test sender.
- [x] On air (highlighting only, 2026-12-23): `Mixer` in the facade (`deck_mixer` over /ws while the tab is open);
      accent frame + ON AIR badge, level bar per deck. TCNet: on-air byte per layer (used once any layer was > 0);
      checked against the test sender (`simulate.mjs --mix`). StageLinQ: channel faders `/Mixer/CHnfaderPosition`
      (paths from the probe; channel n taken as deck n).
- [x] On air, live on the GO+ (2026-12-23): channel faders and crossfader are pushed while they move; CH1 = deck 1,
      CH2 = deck 2; crossfader 0 = left, 1 = right (notes: StateMap).
- [ ] On air, live with TCNet: a real Bridge + DJM (does it fill the on-air byte?).
- [x] Crossfader position, display (2026-12-23): bar in the header when the device reports it (StageLinQ
      `/Mixer/CrossfaderPosition`).
- [x] Crossfader for on air, Prime GO+ (2026-12-23): sides fixed (deck 1 left, deck 2 right, Uli), `sides` in the
      mixer state; on-air level = fader × crossfader gain.
- [ ] Crossfader for on air, other systems: Denon setups with assign switches (probe which state values say it;
      don't guess paths). TCNet: mixer data packet 150 with a DJM linked to the Bridge; the spec gives crossfader at 99,
      channel n fader at 127 + 24(n−1) and crossfader assign at 138 + 24(n−1), but not the assign values.
- [x] Docs (2026-12-23): SPEC §16, manual page "Following the DJ decks", network note in Settings, changelog,
      shortcuts list.

## M33 — Track library and annotations, shared by the tagger and the Decks tab (requested by Uli 2026-12-23)
One library entry per track, one set of annotations per track (annotation layers/sets that can be switched on and
off: later). The stem tagger moves into the app; tagging is also possible in the Decks tab while a track plays.
Replaces the M30 tasks "Track library in the app" and "Track key for matching".
Decided 2026-12-23 (Uli): format as in SPEC §17, audio referenced where it is (path + hash), tagger as its own
**Library** tab, tagging in both tabs (Decks: sections and markers live on the device's grid; Library: everything),
Decks tab first.
- [x] Format: SPEC §17 (`<data-dir>/library/<id>/entry.json`, `detected.json`, `waveform.bin`; annotations in
      beats; sources with beat offsets; the tagger's labels kept: intro, main, groove, break, build, outro).
- [x] `track-lib` crate (2026-12-23, pure): entry model + validation, grid beats ↔ seconds, source offsets, import
      of the tagger's `labels.json` + `detected.json` (bounds snapped to 1/8 notes), matching (source, file name in
      the Engine URI, title + artist + duration ±1 s). Dry run on Uli's 5 tracks:
      `cargo run -p track-lib --example tagger_import -- <folder>`.
- [x] Storage + API in `seq-app` (2026-12-23, `src/library.rs`, SPEC §17): load/save (writer task, temp file +
      rename), delete to `.trash`, tagger import (SHA-256 of the audio, one import at a time, in the background),
      `library` message, `matches` in `decks`, `library_import/save/delete/link/offset`. Checked over /ws on a
      scratch data folder with Uli's 5 tracks (5 imported, re-import: 5 skipped).
- [x] Decks tab, read side (2026-12-23): match each deck's track, sections and markers on the zoom view and the
      overview (device beats + offset), "Link…" / "Unlink" (`library_unlink`), "bars ◀ ▶" changes the source
      offset of a matched track. Local files: the GO+ sends no `TrackUri`, only `TrackName` (path on the player);
      that is now the key, so local tracks get their waveform and match by file name (checked on the GO+ with
      House Call and Chasing Waterfalls from the SD card; Beatport stream linked by hand). `library_save` keeps
      stored lanes (a UI save had dropped them).
- [x] Decks tab, tagging (2026-12-23, `web/src/lib/decktag.ts`, SPEC §16): I / O / M at the playhead (or the
      panned view's centre) on the beat, labels 1–6, select by click, drag edges and markers on half beats, relabel,
      delete, marker label and colour, undo / redo; a new entry without audio for a track that has none (names,
      length, source + bar shift). Checked in the browser on the GO+ (scratch library): split, marker, label, drag,
      undo ×3 / redo, relabel, delete, new entry (matched again by its source); lanes kept in the file.
- [x] Auto structure (2026-12-23, `web/src/lib/autophase.ts`, button in the tag bar): sections from the device's
      overview waveform and grid (the tagger's rules on 3 bands). Against the hand tags of 3 tracks: 14/16
      boundaries within ±2 bars (cuts at any bar; only on 4-bar phrases: 6/16), labels 80 % the same. Checked in
      the browser on a Beatport track on the GO+ (7 sections, new entry).
- [x] Library tab (Ctrl+6, 2026-12-23; list left, editor right): the stem tagger ported to Svelte
      (`LibraryTab.svelte`, `lib/tagger.ts`): waveform, kick/snare lanes, range brush, structure lane, kick
      pattern editor, markers, playback with clicks, grid, notes, sources. Detection moved from the tune example
      to `stems_core::detect` (output byte-identical on 5 tracks); `library_add_file`, `library_analyse`,
      `/api/library/{entry,detected,audio}`. Checked in the browser on scratch data: edits saved with lanes,
      sections round-trip unchanged, pattern applied, break + undo, playback, analyse (1:45 in a debug build),
      add + dedup, entry without grid.
- [x] Waveform sidecar (2026-12-23, `stems_core::waveform`, SPEC §17): `waveform.bin` at import / add, or on first
      use; `/api/library/waveform`; the Decks tab draws it when the player sends no waveform.
- [x] Alignment (2026-12-23, `track_lib::align`, `/api/library/align`): confirms a match and finds the shift and
      the beat offset from the player's overview and ours; Decks tab: "✓ same waveform" / "⚠ different
      waveform", **Align ±n beats**. Calibrated offline on 4 tracks with the GO+ overviews: same file 0.96–0.99,
      other pairings ≤ 0.46 (threshold 0.6); 3.3 s lead-in found exactly. Open: a live check on the GO+ (an
      unanalysed track for the own-waveform case) and TCNet's single-band waveform against a real player.
- [x] Docs: SPEC §17, manual (DJ decks: Library tab, alignment), changelog.

## M34 — One clock: decks, shift, Link and MIDI outputs (requested by Uli 2026-12-27, release 0.6.1, SPEC §18)
- [x] `beat-clock` crate: deck follower, MIDI prediction from the MIDI Clock Shifter, MIDI outputs, Resync.
- [x] ~~Link output~~ removed 2026-12-27: Resolume can't be put on bar 1, 5, 9 over Link (SPEC §18, report in
      `docs/research/`). Resolume on the app's MIDI clock instead, with Resync: checked live, works.
- [x] Decks as clock source; deck choice, shift per source, several outputs at once; bar shifts kept by the app.
- [x] UI: Decks tab ("Use as clock"), Preferences → Clock outputs, clock chip; checked with the TCNet test sender.
- [x] Beat indicator in the status bar (SPEC §9.5).
- [x] Live, Resolume (2026-12-27): Resync over OSC works with Resolume on MIDI clock and is ignored while it is on
      Link (notes §17).
- [ ] Live, GO+: does it report `/Client/DeckN/DeckIsMaster`? Changing over in a real mix; latency (shift).
- [ ] Live, MIDI: BeatStep Pro and KeyStep with Song Position; shift against the projector.
- [ ] Live, TCNet: sync master byte 29 and whether the BPM includes the pitch, on a real Bridge.

## M35 — Video Library: folders, scan, screenshots, browse (requested by Uli 2026-12-27, SPEC §19)  ✓ built 2026-12-27
- [x] Library folders (several), saved; recursive scan for `.mov` / `.mp4` (skips `._*`, hidden folders); new,
      changed, moved (fingerprint) and missing clips.
- [x] ffprobe (length, size, frame rate, codec, alpha) and 3 screenshots at ¼, ½, ¾ with ffmpeg: background
      workers at low priority, progress, stop / resume, errors per clip. ffmpeg found on PATH or set by hand.
- [x] SQLite store `<data-dir>/video-library/library.db`, screenshots in `thumbs/`; 960 px on demand.
- [x] Video Library tab (Ctrl+7): folder tree, clip grid (hover shows the 3 screenshots), inspector, Show in
      Explorer.
- [x] Browse… for a library folder: the system's folder dialog, desktop app (requested by Uli 2026-12-28).
- [x] Preferences → Video Library: preview pictures per clip (1–12), Re-index all clips (requested 2026-12-28).
- [ ] Live, Windows: Browse… with the Windows folder dialog (tried on Linux only).
- [ ] Drag clips from the grid into Resolume like from Explorer (desktop app, native drag; built, not yet tried with Resolume).
- [ ] Live: a full scan of `D:\video_library\encoded_library` (3,379 clips); drop into a Resolume slot.

## M36 — Video Library: tagging and search (requested by Uli 2026-12-27, SPEC §19)  ✓ done 2026-12-27
- [x] Tags (optional `group:` prefix) with autocomplete; several clips at once (Ctrl/Shift click, frame).
- [x] Tags by hand on top of automatic ones (added / removed), so auto-tagging (M37) never overwrites them.
- [x] Search: filename contains (all words), tags (all / any / not), folder, length, resolution, codec, alpha,
      status, untagged, missing.
- [x] Tag manager: rename (merges), delete. Status draft / done, rating, notes.

## M42 — Patterns: rhythms with banks over several layers (requested by Uli 2027-01-01, SPEC §20)  ✓ built 2027-01-01
- [x] `seq-core::pattern`: placeholders A–D, banks, length (repeat / keep), starter set, to a sequence; unit tests.
- [x] Scheduler: a start that ends another run on the same tick; a running spec changed in place.
- [x] Engine: `patterns.json`, one pattern at a time, edits and banks while it plays, lanes in layer order, undo.
- [x] Patterns tab: pads, the sequencer's timeline with A–D, bank and transition in the lane head, inspector.
- [x] Checked with the mock in a browser (play, take over, bank, copy / paste, edges, undo, 16 bars, to sequence).
- [ ] Live with Resolume: takeover on the bar, bank change, transitions, clips that take long to start.

## M43 — Opacity curve per lane, on the clip (SPEC §20 "Not yet", planned; on the clip decided 2027-01-01)
- [x] Probe: opacity of a clip and of a layer, ~30 values per second, by WebSocket and by OSC: smooth? Does each
      value cause a composition push (as for transitions, notes §19)? Smooth, no pushes, both ways (notes §21).
- [x] Then: format v5 (lane `opacity`, sequences and `patterns.json` v2), step position in the scheduler's lane
      status, the engine sending by OSC and putting the clip's opacity back, the curve under each lane of the
      timeline (Sequencer and Patterns); unit, mock and browser tests.
- [x] Per step instead of per lane (Uli 2027-01-01): step `opacity` (a lane curve from the first v5 builds goes to
      its steps), Opacity toggle above the lanes, flat 100 % blocks to drag from, Remove curve in the step inspector.
- [ ] Live with Resolume: a curve on a pattern and on a sequence, fade out with a transition, the clip's opacity
      after stop.

## M45 — Video Library: make a clip loop (requested by Uli 2027-01-01, SPEC §19.2)
- [x] Pure calculation (frames N, rational fps, overlap → D, xfade duration/offset, output frames, limited
      overlap); output names `<name>_loop_<seconds>_seconds.mov`, then `_2`, `_3`, …; unit tests (24, 25, 30, 29.97, 59.94 fps, short
      clips, limited overlap, D = N/2).
- [x] Probe: exact frame count (packets counted), rational frame rate, variable frame rate, audio; DXV encoder
      check (`ffmpeg -h encoder=dxv`).
- [x] Worker: one job at a time on its own thread, ffmpeg at below-normal priority, into a hidden temp file,
      checked (codec dxv, N − D frames), then renamed; temp file deleted on failure and cancel; one failed clip
      doesn't stop the rest. The new clip goes into the library with the original's tags plus `auto-loop`.
- [x] "Already loops?" hint: last frame against the first, compared with a normal frame step.
- [x] Inspector: Make loop… for one or more clips; dialog with overlap (remembered), length per clip, warnings;
      progress, cancel, errors per clip; the new clips are selected.
- [x] Integration test (skipped without ffmpeg): generated moving clip → loop → codec, frame count, first/last
      frame, seam step ≈ normal step. Tried on a copy of a real DXV clip.

## M44 — Start patterns from Resolume (requested by Uli 2027-01-01, SPEC §20.1)
- [x] Engine: `¶` clips on the PAT layer start, take over and stop patterns; cut grace; PAT layer cleared when the
      app starts or stops a pattern; no lanes and no recording on it; `--pat-layer`, `--pat-prefix`.
- [x] Sync PAT (the §7.6 sync for patterns), plugin `Sequence` names on the PAT layer, `view.txt` finds patterns.
- [x] Patterns tab: Sync PAT button and dialog, `¶` on pads that have a clip; mock test.
- [ ] Live with Resolume: Sync PAT, start by clip, cut to another `¶` clip on the bar, clear to stop, the plugin
      showing a pattern.

## M41 — Pro DJ Link direct: Pioneer without the Bridge (requested by Uli 2026-12-30, SPEC §18, notes `docs/prodjlink-notes.md`)
- [x] `deck-link::prolink::packets`: CDJ status, precise position, beat, on-air, mixer status; unit tests.
- [x] `deck-link::prolink::direct`: source `prolink`, announced all the time, status on UDP 50002, positions and
      on-air on 50001; track key `pdl:<player>:<slot>:<id>`, title/artist/length from export.pdb (artists table),
      analysis from the ANLZ files; status line for missing status (Bridge, firewall).
- [x] Decks tab "Pro DJ Link direct", "As player" 1..15; library matching by names (as TCNet).
- [x] `scripts/open-firewall.cmd` (ports 50000–50002, 51337, 60000–60002, 65023–65535; `check`, `remove`), in the
      release zip.
- [x] Checked against a simulated player on 127.0.0.1 (deck state, tempo, positions, on air, master).
- [ ] Live at the venue: real players, waveforms, the clock on it; a player number above 6.

## M40 — Ableton Link as a clock source (requested by Uli 2026-12-29, SPEC §18)
- [x] `beat-clock`: source `Link` (join the session, read only; quantum 16 → bar 1, 5, 9; runs with peers, honours
      start/stop sync once a peer uses it); peers in the clock view.
- [x] Settings `clock_source: "link"`, its own shift, `--clock link`; Preferences, clock chip, manual.
- [ ] Checked live with a Link peer (Live, Traktor, djay or Resolume).

## M39 — Pioneer beat grids and waveforms over Pro DJ Link (requested by Uli 2026-12-29, SPEC §18, notes `docs/prodjlink-notes.md`)  ✓ built 2026-12-29
- [x] Probe: the Bridge withholds TCNet data 8/16/32; the players' dbserver is closed; their file server answers
      once we announce ourselves (checked live, nothing shown on the players).
- [x] `deck-link::prolink`: keep-alives as player 6 while fetching, file server client (MOUNT v1, NFS v2),
      `export.pdb` tracks table, ANLZ beat grid and waveforms (3-band, blue as fallback); unit tests.
- [x] TCNet asks Pro DJ Link first, by track ID and title; checked live: three decks with beat grid and 3-band
      waveforms, tracks from another player's USB found too.
- [ ] Live in the desktop app: the Decks tab draws them (checked over the API only).
- [x] A setting for the player number ("As player" 1..6, `prolink_player` in the settings).

## M37 — Video Library: auto-tagging without models (SPEC §19, planned)
- [x] From the name / folder (SPEC §19.1): artists, sources, packs, words; dialog to choose, kept for later
      scans; checked on a copy of Uli's library (3,448 clips: 194 artists, 14 packs, tags on 3,428 clips).
- [ ] From the file (resolution, portrait, alpha, frame rate, length, codec).
- [ ] Colours (main colours, warm / cold, dark / bright, saturated / mono, black background), motion, seamless loop.

## M38 — Video Library: auto-tagging with models (SPEC §19, planned)
- [ ] Faces and eyes (YuNet); content words with CLIP (optional download, started by the user); pure-Rust ONNX.

## M14 — In-app update (SPEC §15) — see above, now part of 0.5 with full replacement

## Release 0.5.0 — before tagging

Drafted 2026-11-27 (version 0.5.0, changelog dated) with M14, M19–M25 and M27. **M26 (pre-show check) is not in
0.5.0**; it moves to the next release together with M28 and M29. The open checks below were not run before the
draft; the live checks of M21 and M25 were.

- [ ] Housekeeping: M11c and the plugin docs boxes (shipped since 0.2.0; the "⟵ next" markers are already gone); dependency PRs
      (cargo/npm/actions minor bumps; TypeScript 7 only after `npm run check` passes); LUT effects in layer groups
      (optional).
- [x] Open checks (all passed, Uli 2026-12-23): M6 (2 lanes in time, live), M10 2 h soak, M13 slot lanes live, M15 Windows look and zip size,
      M18 33³ `.cube`, `DOMAIN_MIN/MAX`, reload speed.
- [ ] Changelog, manual, landing page; `docs/RELEASING.md`.
