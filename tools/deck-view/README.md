# Deck view

A browser page that shows what the DJ decks play: track, waveform, playhead and beat grid, live. A dev tool next
to the stem tagger, and the prototype for M31 (track matching and the playing track's waveform in the app).

```
node tools/deck-view/serve.mjs [--port 8097] [--source stagelinq|tcnet]
```

Sources: `stagelinq` (Denon Engine OS players, default) and `tcnet` (Pioneer players through PRO DJ LINK Bridge,
ShowKontrol, or anything else that sends TCNet).

Open http://127.0.0.1:8097. Node 22.5 or newer (uses `node:sqlite`), no other dependencies. The server binds
127.0.0.1 only.

## What it shows

Per deck:
- title, artist, play state, time, bar.beat, the deck's BPM and the pitch against the analysed BPM;
- a zoom view around the playhead (±12 s; wheel or +/− to zoom) with beat lines, bar numbers and a yellow line
  every 16 bars;
- the whole-track overview with the played part darkened and the zoom window framed.

StageLinQ: the waveform is the device's overview (1024 points per track, three bands: low red, mid green, high
blue), so the zoom view is coarse; there is no high-resolution waveform on the device's card. TCNet: one level per
point, coloured blue to white by the device's colour value; the overview is the small waveform (1200 points), the
zoom view the big one. Bar lines are on every 4th beat as
the device counts them; whether beat 0 is always a downbeat is not checked.

## How it is built

```
serve.mjs                 HTTP + server-sent events; talks only to a DeckSource
index.html                the page
sources/source.mjs        the facade: DeckSource, DeckState, DeckPosition, TrackInfo (seconds, beats, 0..1)
sources/stagelinq/        adapter for Denon Engine OS (StageLinQ)
  protocol.mjs            discovery, directory handshake, StateMap, BeatInfo, FileTransfer
  engine.mjs              Engine library files: m.db, overview waveforms, beat grids
  index.mjs               StageLinqSource: maps all of that onto the facade
sources/tcnet/            adapter for TCNet (Pioneer via PRO DJ LINK Bridge, ShowKontrol)
  protocol.mjs            packet layouts (TCNet Link Specification V3.5.1B), TcnetNode (opt-in, node list, requests)
  index.mjs               TcnetSource
  simulate.mjs            test sender (plays the master, synthetic or mirroring another deck view)
  protocol.test.mjs       layouts against the spec's byte offsets (node --test tools/deck-view/sources/tcnet/)
```

Another DJ system is a new folder under `sources/` with a class that extends `DeckSource`
and emits the same events, plus one line in `SOURCES` (`sources/source.mjs`); the server and the page stay as they
are.

Endpoints: `/` the page, `/events` (server-sent events: `status`, `deck`, `positions` at 20 Hz), `/api/track?key=`
(TrackInfo as JSON, 404 while the track isn't in the device's library).

## StageLinQ adapter

- Finds the first player on the network (not the analyser, not Resolume) and keeps reconnecting.
- Read-only towards the device: subscribes to deck state, receives beat info, downloads the library database
  (`m.db`, once, again when a loaded track is missing from it, at most every 10 s) and each loaded track's
  overview file. The database copy goes to the OS temp folder (`deck-view/`) and is deleted on exit.
- Announces itself on the network as "clip-sequencer deck view" and says goodbye on Ctrl+C.

Protocol and file formats: `docs/stagelinq-notes.md`.

## TCNet adapter

- Joins the TCNet network as a slave node "DECKVIEW" (opt-in every second on UDP 60000, unicast listener on
  65023..), follows the first master that sends time packets, and shows its layers 1..4 as decks 1..4.
- Read-only: besides opt-in/opt-out and time sync answers it only sends data requests (metrics, metadata, beat
  grid, small and big waveform) to the master.
- Not yet tried with a real PRO DJ LINK Bridge; the points to check are in `docs/tcnet-notes.md`.

Without Pioneer hardware, the test sender plays the master:

```
node tools/deck-view/sources/tcnet/simulate.mjs [--from http://127.0.0.1:8097]
node tools/deck-view/serve.mjs --source tcnet --port 8098
```

Without `--from` it plays two synthetic decks; with it, it mirrors a running deck view (e.g. the GO+ over
StageLinQ on 8097), so real tracks arrive over TCNet. It only talks to DECKVIEW nodes, by unicast.

If Windows has reserved the TCNet ports (`netsh int ipv4 show excludedportrange protocol=udp` shows a range
around 60000, typical with Hyper-V/WSL/Docker), nothing can open them; for tests set `TCNET_PORT_BASE=61000` for
both processes.

Protocol and open points: `docs/tcnet-notes.md`.
