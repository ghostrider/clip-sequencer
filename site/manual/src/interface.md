# The interface

The window has a top bar, the sequence list on the left, the editor in the middle, the clip browser and step
inspector on the right, and a status bar at the bottom.
Drag the edge between a side panel and the editor to make the panel wider or narrower; double-click the edge to
go back to the default width. The app remembers the widths.

![The whole window](images/overview.png)

## Top bar

![Top bar](images/top-bar.png)

- The **logo** and the tabs **Sequencer | Patterns | Video Library | LUTs | Decks | Audio Library | Stems (Experimental) |
  Console** (Ctrl+1 to Ctrl+7, left to right; Patterns has Ctrl+8). [Patterns](patterns.md) plays rhythms over
  several layers. Video Library shows and tags your video clips
  ([The Video Library](video-library.md)). The LUTs tab edits colour LUTs for Resolume
  ([Colour LUTs](luts.md)). Decks shows what the DJ's players play and Audio Library holds your tagged tracks
  ([Following the DJ decks](dj-decks.md)). Stems is experimental: it only reserves the place for per-stem control
  signals from the DJ output and does nothing yet. The Console tab shows the log; a red number on it counts new errors.
- **Composition**: the name of the composition open in Resolume. Sequences are saved per composition.
- **Deck tabs**: one per Resolume deck. The tab you select is the deck shown below; **LIVE** marks the deck
  Resolume is playing. Selecting a tab never switches Resolume ([Working with decks](decks.md)). A dashed tab is a
  deck that no longer exists in Resolume but still has sequences; "same name" marks two decks with one name.
- **Stop all** stops every running sequence and clears every layer the sequencer is using.

## Menus

The **desktop app** has a menu bar in the window frame:

- **File:** Reload composition (read the composition from Resolume again), Save now, Open data folder,
  Preferences… (the clock source and MIDI input, and the look of the app: [Themes](themes.md)), Install FFGL plugin… ([Installing the FFGL plugin](ffgl-plugin.md)),
  Quit (Ctrl+Q).
- **View:** Zoom in / out / reset (Ctrl+= / Ctrl+- / Ctrl+0), Toggle Console, **Always on top**.

**📌 On top** at the right of the menu bar keeps the window above Resolume and other windows (the same as View →
Always on top). The app remembers it for the next start.
- **Help:** Keyboard shortcuts, User manual, Report an issue, Licenses, About.

In the **browser** (headless mode, see [Settings](settings.md)) the page has its own menu bar with the same
items, except *Open data folder*; *Quit server…* stops the sequencer after asking. Press **Alt** or **F10** to
reach it with the keyboard.

## Sequence list

![Sequence list](images/sequence-list.png)

The sequences of the deck shown. Each card has:

- the sequence's **mosaic** (its clips in miniature, one row per lane);
- its **name**, a **RUN** badge while it plays;
- lanes, length in bars, and repeat (`once`, `×4`, `∞`);
- its **placeholder** on the SEQ layer (`§ Drop A · col 1`), or in red "no SEQ clip in deck";
- **▶ / ■** to start and stop it.

For the live deck, **Sync SEQ** next to **+ New** creates the SEQ layer and the missing placeholders in Resolume
([Setting up Resolume](resolume-setup.md#the-quick-way-sync-seq)); it is highlighted while a placeholder is
missing.

Click a card to edit the sequence. **+ New** adds a sequence to the deck shown. Right-click a card for **Rename**,
**Duplicate** and **Delete…**; a double-click on the name renames it too.

![Right-click menu of a sequence](images/sequence-menu.png)

## Editor

![Editor](images/editor.png)

**Header:** the name; the placeholder it is bound to (`bound to § Drop A · SEQ layer · col 1`, or a red note that
there is none); start, length, grid and what happens after the last pass (click *clear* / *hold* to switch).
While the sequence runs and you edit it, an **edited · applies at next start** badge appears.

Below: **Start** (now / beat / bar / 2 · 4 · 8 · 16 bars: when a start begins, [Playing live](playing-live.md)),
**Repeat** (Once / × with a number / ∞), the pass counter while it runs, **+ Lane**,
**Push thumbnail to Resolume** ([Thumbnails](thumbnails.md)) and **▶ Start / ■ Stop** (**Shift**+click cues it).

**Lanes.** Each lane has a head on the left:

- the **layer** it plays on (only named layers of the deck; [Setting up Resolume](resolume-setup.md)), and while
  the sequence runs **M** (mute) and **S** (solo) ([Playing live](playing-live.md));
- a one-line summary of its settings, such as `clip · loop · ↗ 1 beat`;
- the lane's **state**: `idle`, `playing`, `muted`, `rec` (you play it while recording,
  [Recording from Resolume](recording.md)), or `yielded ↺`: click it to resume the lane.

Click a lane head for its settings in the **lane inspector** on the right:

- **Clips | Slots**: whether its steps play particular clips or the clips in columns of the layer
  ([Slot lanes](slot-lanes.md));
- what happens when the lane is shorter than the sequence: *Loop to end* (start the lane's steps again), *Hold*
  (keep the last clip playing), *Clear* (clear the layer and stay silent);
- the **default transition** of its steps ([Transitions](transitions.md));
- **Move up**, **Move down** (display only) and **Delete lane** (**Ctrl+Z** brings it back). You can also drag a
  lane head up or down to move the lane; a line shows where it lands.

The **ruler** numbers the bars, with eighth (and, zoomed in, sixteenth) ticks. Zoom with **Ctrl+mouse wheel** over
the grid.

**Sections** are named markers ("Intro", "Drop") shown as flags in the ruler with a line down through the lanes.
Add one by right-clicking the ruler, or press **M** for one at the playhead (while it runs) or at the selected step.
Drag a flag to move it (1/8 grid, **Shift** for 1/16), double-click it to rename, select it and press **Del** (or
right-click it) to delete. A section beyond the end of the sequence is greyed out; shortening lanes never moves or
deletes sections. They are only marks for you: they don't change what plays.

**View → Guide lines** draws a dashed line every 8, 16 or 32 bars (or none); the choice is remembered.

**Steps** are blocks as wide as their length, with the clip's thumbnail:

| Look | Meaning |
|---|---|
| clip thumbnail | a clip step |
| dashed, "rest" | a rest: clears the layer at its start |
| `col N` | a step of a slot lane; `col N · empty` plays as a rest ([Slot lanes](slot-lanes.md)) |
| red, "unresolved" | the clip can't be found in the deck; nothing is triggered ([Troubleshooting](troubleshooting.md)) |
| accent outline | selected |
| ⚠ | the clip was found on another layer than the lane's; it plays there |
| accent top edge | playing now |
| red top edge | "not confirmed": Resolume didn't report the clip as playing |
| `1st`, `!1st`, `last`, `!last`, `2:4` badge | plays only on some passes (see Play on below); red: never or always plays with repeat ∞ |
| `1/3 ⤨` or `1/3 ↻` badge | the step has choices, picked at random or in turn; while it plays, the first number is the option playing; red: a choice is unresolved |

Editing: drag clips from the browser onto a lane; drag a step's **right edge** to resize (1/8 grid, **Shift** for
1/16), or its **left edge** to move its start (the step before gives or takes the difference); while you drag, a
marker through the grid shows where the edge is (`bar.beat.sixteenth`) and the new length; drag a step to move it within the lane, **Alt+drag** to copy it; **Del** removes the selected step, **R**
inserts a one-bar rest after it. **Shift+click** another step in the same lane to select the steps from the selected
one to it; **Ctrl+C** copies them and **Ctrl+V** adds them at the end of the lane of the selected step (or the
selected lane, also in another sequence), so a run of steps repeats; **Del** removes the whole run; **Ctrl+Z** / **Ctrl+Shift+Z** undo and redo. All changes are saved automatically.

## Clip browser and step inspector

![Clip browser and step inspector](images/side-panel.png)

The **clip browser** lists the clips of the deck shown, one row per layer, top layer first as in Resolume, with
the SEQ placeholders on top. Type in **Search clips** to filter by name, layer or file. Drag a clip onto a lane to
use it. Decks that aren't live show the clips cached from the last time they were live.

The **step inspector** shows the selected step:

- the clip and how it was found: **1 · clip ID**, **2 · name in deck**, **3 · media file**, each with ✓ or ✕
  ([Files and data](files.md) explains the order);
- **Relink to clip…**: then click a clip in the browser to use it for this step (Esc cancels);
- **Make rest**;
- **Length** in sixteenths, with − / +, and the length in bars;
- **⌒ Tie to the step before**: if the clip of the step before still plays when this step starts (also across
  the loop), it plays on instead of starting again. Useful for one long clip over several steps, or a clip that
  runs over the end of the loop. A tied step shows `⌒` in its length line;
- **Play on**: every pass, the first, all but the first, the last, all but the last, or pass *A* of every *B* (2:4 =
  passes 2, 6, 10 …). On other passes the step sends nothing, so the clip before it keeps playing; for silence on
  some passes, use a rest with a condition, or a rest among the choices;
- **Choices**: up to 3 more clips (columns in a slot lane) or rests; each time the step plays, one option is picked,
  **⤨ random** or **↻ cycle** (1, 2, 3 … in turn; every start begins at 1). Add one with **+ Choice from clip…** and
  a click in the browser, by dropping a clip onto the box, or **+ Rest**; reorder with ↑ ↓ (moving one to the top
  makes it the step's own clip), relink with ⇄, remove with ×. An unresolved choice is red and plays nothing when
  it is picked.

For a step of a slot lane it shows the column and the clip in it now instead ([Slot lanes](slot-lanes.md)).

## Status bar

The bottom line shows what is playing and where (`bar.beat`) and notices: a lane that yielded, a failed trigger,
a problem with a file. Each trigger sent to Resolume and its confirmation can be logged in the Console tab
(**Preferences → Log → Log debug messages**).

The **beat indicator** counts like the one in Resolume: the ring fills with the four beats of a bar, the four marks
next to it show which of 4 bars is playing, and the ring flashes when a new round of 16 beats begins. It is grey
until the clock has said where bar 1 is ([Setting up the clock](clock.md)), and empty when no clock runs.

On its right are the **connection chips**: **CLOCK** (MIDI clock, with BPM; **RESOLUME** when it follows
Resolume's tempo), **REST**, **WS** and **OSC** (Resolume). Green is fine, red needs attention
([Troubleshooting](troubleshooting.md)). **OSC** also turns red when Resolume ignores the triggers (they are sent
but never start a clip), typically because Resolume's OSC input is off. Click the clock chip to choose the clock
([Setting up the clock](clock.md)).

## Console tab

The log of the app, live: time, level, source and message. Filter by level (**Error**, **Warn**, **Info**,
**Debug**) and by text. Scrolling up pauses the view ("paused · N new"; click to continue). **Clear view**,
**Copy visible**, **Save log…** (today's log file), and in the desktop app **Open logs folder**. Attach the log to
a bug report ([Troubleshooting](troubleshooting.md)).

![Console tab](images/console.png)
