# Following the DJ decks

The **Decks** tab (or **Ctrl+4**) shows what the DJ's players are playing, live: the track on each deck, its
waveform, the beat grid with bar numbers and where the playhead is. It is meant for the visual operator next to the
DJ: you see a break or a drop coming before you hear it. The sequencer only reads from the DJ gear; it never changes
anything on it.

## Choosing the DJ system

Pick the system in the drop-down at the top of the tab (the choice is saved), then press **Connect**. Only then does
the sequencer listen to the DJ gear; before that it sends nothing on the network. One system at a time: while
connected the drop-down is locked and the button reads **Disconnect**. Press it to leave the DJ network, for example
before you choose another system. The sequencer always starts disconnected.

- **Denon (StageLinQ):** Denon players with Engine OS (for example a Prime GO+), on the same network as this
  computer. The sequencer finds the player by itself and shows *connected* with the player's name.
- **Pioneer (TCNet):** Pioneer players need a **PRO DJ LINK Bridge** (or ShowKontrol) that sends TCNet on the
  network. The sequencer joins as a listener called `SEQDECKS`. The Bridge doesn't pass on the waveforms and beat
  grids, so the sequencer reads them from the USB stick or SD card in the players: while it loads a new track it
  shows up on Pro DJ Link as **player 6** (`SEQ-DECKS`) for about a minute. It only reads; nothing shows on the
  players. If one of your players uses number 6, pick a free number under **As player** next to the source (saved). Tracks streamed or played from
  rekordbox have no waveform this way.

- **Pro DJ Link direct:** Pioneer players and mixer **without the Bridge**: the sequencer talks to them directly.
  It shows up on Pro DJ Link as a player all the time (**As player**, 6 unless you change it; 7 to 15 never collide
  with a real player), because the players send their state only to players they know. Title, artist, waveforms and
  beat grids come from the USB stick or SD card the track was loaded from; the DJM-V10 says which channels are on
  air. Close the PRO DJ LINK Bridge and rekordbox on this computer first: only one program gets the players' state.
  Nothing shows on the players.

**Tracks seen before:** the sequencer keeps the waveform and beat grid of every track it has seen on a deck (in
the data folder, `library\deck-waveforms`). When a DJ plays it again, from any player and any USB stick, the waveform
is there at once, also when the player can't send it at that moment. A track is recognised by artist, title and
length. Pioneer and Denon analyses are kept apart.

If the status stays at *waiting*, check that the player (or the Bridge) and this computer are on the same network
and that Windows' firewall lets the sequencer receive on it. The release folder has **open-firewall.cmd**: double-click
it once (it asks for administrator rights) to open the ports the DJ systems use. `open-firewall.cmd check` shows which
programs use those ports, for example a Bridge still running.

## What a deck shows

- **Title and artist**, ▶ or ❚❚, **time / length**, the **bar** (bar.beat) and the **BPM** with the pitch.
- The **zoom view**: a few seconds either side of the playhead. Thin lines are beats, brighter lines bars (with the
  bar number), a thick yellow line every 16 bars. **Wheel** or **+ / −** zooms.
- The **overview**: the whole track, the part already played darkened, a frame around what the zoom view shows.
- **Bass / Mids / Highs** hide or show a band of the waveform (Denon, Pioneer CDJ-3000). **Colours** explains every colour; the second
  drop-down switches to **Club colours**, a dark set for the booth.
- **bars ◀ ▶** moves the bar lines by one beat when the player counts the downbeat in the wrong place. The
  sequencer remembers it per track. When the decks are the clock, beat 1 moves for everything that follows it.

## Looking ahead or back

Drag the zoom view sideways, use **Shift+wheel**, or click (or drag) in the overview to look at another part of the
track. The view stays there while the track plays on: the playhead moves through it, a dashed line marks the
middle of the view. **Back to live** (top right of the view), a **double-click** on the view, or **L** (all decks)
follows the playhead again. Loading a new track does too.

## On air

When the player reports the mixer, the deck you can hear gets an accent frame and an **ON AIR** badge; a playing
deck that is faded out is dimmed. The small bar next to the deck number shows the level this is based on:

- Denon: the channel fader of that deck. On a Prime GO+ the crossfader counts too (deck 1 is always on the left,
  deck 2 on the right): a deck the crossfader cuts off is not on air.
- Pioneer: the on-air value the Bridge sends (it needs a DJM mixer linked to the Bridge).

The crossfader is shown in the header when the player reports it. With other Denon setups and with Pioneer it
doesn't count for *on air* yet: the sequencer doesn't know which deck sits on which side there.

## Sections and markers (track library)

The sequencer keeps a library of tracks with their sections (intro, main, groove, break, build, outro) and markers.
When a deck plays a track from the library, its sections show as a coloured strip under the waveform and its
markers as lines; the line under the deck says which library entry it is. A track is found by the file name, by
title, artist and length, or because you linked it: **Link to library entry…** (Denon) picks the entry by hand,
**Unlink** undoes it. The **bars ◀ ▶** buttons of a library track move its sections and markers along.

To mark a track while it plays, press **Tag** on its deck. The keys then go to that deck:

| Key | What it does |
|---|---|
| **I** | A section starts here, with the chosen label. Inside a section it splits it. |
| **O** | The section ends here. |
| **M** | A marker here. Give it a label and a colour in the tag bar. |
| **1**–**6** | Label: intro, main, groove, break, build, outro (for the next section, or the selected one). |
| **Del**, **Esc** | Delete the selected section or marker; deselect. |
| **Ctrl+Z**, **Ctrl+Shift+Z** | Undo, redo. |

"Here" is the playhead, or the middle of the view when you have moved it away from the playhead, rounded to the
nearest beat. Click a section or marker to select it; drag a section edge (in the strip) or a marker to move it.
Everything is saved straight away. A track that is not in the library yet gets a new entry the first time you tag
it.

Marking a break: **Tag**, label **4 break**, click the overview where the break starts and drag the waveform until
the bar sits on the middle line, **I**; then the same where it ends, **O**. **M** adds a marker at the drop, with a
label and a colour. **Back to live** (L) returns to the playhead.

![Marking a break and a marker on a deck](images/decks-tag-break.gif)

Fixing a section: click it in the strip to select it, drag its edge, press a number to change its label.
**Ctrl+Z** undoes each step; **Esc** deselects.

![Moving a section edge, relabelling it, undoing both](images/decks-tag-edit.gif)

**Auto structure** in the tag bar proposes the sections from the player's waveform: intro, main parts, breaks,
builds and outro. It replaces the track's sections (markers stay); **Ctrl+Z** brings the old ones back. The
player's waveform is coarse, so check the result: the boundaries are usually right within a bar or two, the
labels less often (a build may come out as a break). Fix them with the keys and the mouse as above. Below, the
second half of a break came out as a build: select it and press **4**.

![Auto structure, then one label fixed](images/decks-tag-auto.gif)

## The Audio Library tab

**Audio Library** (Ctrl+5) lists every track in the library: search by title or artist, filter by status (draft, done),
by tracks with audio or tracks seen on a DJ deck. Under the list you import a stem tagger folder or add a single
WAV file; give its BPM and it is analysed straight away (beat grid, kicks, snares, hats, structure).

Pick a track to edit it on the right. Tracks with a WAV file open in the tagger:

| Where | What you do |
|---|---|
| Waveform | click: jump there · drag: scroll · wheel: zoom · click a marker: label, colour, delete · drag a marker: move it |
| Kick / snare lane | click: add a marker (snapped to the attack) or remove the one under the mouse; click a crossed-out one to bring it back · Shift+click: add without snapping · Ctrl+drag: remove all in a range · Ctrl+Shift+drag: bring the found ones back |
| Structure lane | drag an edge: move it in eighth notes (Shift: whole bars) · drag inside: mark a break · click a section: label, no kicks, kick pattern, split, merge |

The **kick pattern** of a section is one or more bars of eighth notes: switch the steps on and off and apply it to
the section or to all sections with the same label. Kicks that fit the pattern stay, the others are removed and
missing ones are added at the nearest attack. Useful for broken beats, where the analysis misses kicks.

Keys: **Space** play / pause (with kick clicks; snare clicks and the music volume in the toolbar), **K** / **S**
add a kick / snare at the playhead, **B** start and end a break, **M** marker, **← →** one bar (Shift: one beat),
**+ −** zoom, **Home** back to the start, **Ctrl+Z** / **Ctrl+Y** undo / redo. Everything is saved as you go.

The toolbar sets the beat grid (BPM and the time of the first beat, nudged by 5 ms; **auto grid** goes back to the
detected one), what the kick and snare lanes start from, and **auto structure** drops your sections in favour of
the detected ones. **Analyse** (below the editor) runs the analysis again, for example after correcting the BPM.
Tracks that were only seen on a DJ deck have no audio here: tag those in the Decks tab.

## Checking a library track against the player

When a deck plays a track that has audio in the library, the app compares the player's waveform with the
library's. **✓ same waveform** means it is the same recording; hover it for the details. If the grids of the two
disagree (the player counts the bars from another beat, or the file has a longer lead-in), an **Align +1 beat**
(or similar) button appears: it moves the track's sections and markers to where the waveforms put them. **⚠ different
waveform** means the entry is probably another track or another mix: check it, and **Unlink** it if it is wrong.

If the player sends no waveform of its own, the deck shows the library's waveform instead ("waveform from the
library").
