# Setting up the clock

The sequencer moves its sequences forward on a clock of 24 pulses per beat. Without a clock, nothing advances. It
takes that clock from one of four sources:

- **MIDI clock** (the default): it counts the MIDI clock on a MIDI input.
- **Resolume tempo**: no MIDI needed. The sequencer makes its own clock at Resolume's BPM and follows its Play,
  Pause, Stop and Resync.
- **DJ decks**: the beat and the bars of what the DJ plays (Denon or Pioneer, [Following the DJ decks](dj-decks.md)).
- **Ableton Link**: the tempo and the beat of a Link session on the network (Live, Traktor, djay, rekordbox,
  Engine DJ, Resolume and many more).

## Which one to use

**Use the MIDI clock when your show already has one**, from a DAW, a clock or BPM-detection tool, or hardware, and
Resolume follows that clock too. Both then get the same pulses, so the sequencer is on the beat from the first
pulse, keeps it through restarts, and you can delay the clock for projector latency.

**Use Resolume tempo when there is no MIDI clock**: you set the tempo in Resolume itself, by typing the BPM or
tapping. Nothing else to install or connect. The catch: Resolume tells the sequencer its tempo, but not where its
beat is, so you press **Resync** in Resolume once to line the two up.

| | MIDI clock | Resolume tempo |
|---|---|---|
| Needs | a MIDI clock source and a MIDI input (often a virtual port such as loopMIDI) | nothing but Resolume |
| Tempo comes from | the clock source | Resolume's BPM (typed, dragged or tapped) |
| On the beat | always, from the first pulse | after you press **Resync** in Resolume; again after a reconnect |
| Resolume's Resync | doesn't touch running sequences | jumps every playing sequence back to bar 1 |
| Resolume's Pause / Stop | ignored by the sequencer | freezes running sequences |
| Latency compensation | yes: delay the clock for both | no |
| Good for | shows with a DAW or a band clock, tight sync to music | quick setups, rehearsal, VJ sets on Resolume's own tempo |

If Resolume itself follows an external clock, give the sequencer that same clock as **MIDI clock**: following
Resolume's tempo would only copy the BPM, not the beat.

## Choosing the source

Open **File → Preferences…** and the **Clock** tab (or click the clock chip in the status bar at the bottom, or press Ctrl+,). Pick
the source under **Clock source**, then click **Save**. The sequencer switches at once and remembers it for the
next start. For one run, `--clock midi` or `--clock resolume` on the command line wins over the saved choice
([Settings](settings.md)).

## MIDI clock

Anything that sends MIDI clock to a MIDI input on the Resolume computer works:

- a DAW or another app, through a **virtual MIDI port** (for example loopMIDI);
- a hardware clock or MIDI interface;
- a tool that derives the clock from the music (BPM detection) or shifts it.

On Windows the sequencer can't create a virtual port itself: it connects to an existing input by name. Start the
clock source (or create the virtual port) before choosing it.

Resolume and the sequencer must both receive **the same MIDI clock**, so Resolume's tempo and the sequencer's
steps agree.

#### Projector latency

If you delay the clock to make up for projector or LED processor latency, give the sequencer the **same
shifted clock** as Resolume. Or let the sequencer do it for both: see [Shift](#shift).

### Choosing the MIDI input

1. Open **File → Preferences…** (or click the **CLOCK** chip in the status bar at the bottom, or press Ctrl+,).
2. Under **Clock source**, choose **MIDI clock**.
3. Pick the input under *MIDI clock input*. **Refresh MIDI ports** lists the ports again if you just started the
   source.
4. Click **Save**.

![Preferences, Clock tab: MIDI clock chosen, with the MIDI inputs of this computer](images/prefs-clock-midi.png)

The sequencer switches at once and remembers the input for the next start. *No MIDI clock* switches the input off.

For one run you can also start the app with `--midi-port "<name>"`. A part of the name is enough
(`--midi-port loopMIDI`). It wins over the saved choice for that run ([Settings](settings.md)).

### Checking it

The **CLOCK** chip in the status bar at the bottom shows the state:

| Chip | Meaning |
|---|---|
| `CLOCK 128.0 BPM · locked` (green) | Ticks arrive; the BPM is measured from them. |
| `CLOCK · no clock` (red) | The input is open, but no ticks arrive. Start the clock source. |
| `CLOCK · no port` (red) | No input selected, or the port isn't there (yet). The sequencer keeps trying. |

From the console, `seq-app-cli.exe --clock-debug --midi-port "<name>"` shows the incoming clock (bar.beat.tick and
BPM), and `seq-app-cli.exe --list-midi-ports` lists the inputs.

## Following Resolume's tempo

With **Resolume tempo** as the source, the sequencer needs no MIDI at all. It reads Resolume's BPM and transport
over the connection it already has, and makes its own clock at that tempo.

### Switching to Resolume tempo

1. Open **File → Preferences…** (or click the clock chip in the status bar at the bottom, or press Ctrl+,).
2. Under **Clock source**, choose **Resolume tempo**. The MIDI input list disappears; your MIDI input stays saved
   for switching back.
3. Click **Save**. The clock chip now reads **RESOLUME** with Resolume's BPM.
4. In Resolume, press **Resync** in the tempo controls, next to the BPM. The chip changes from
   *press Resync* to *synced*.

![Preferences, Clock tab: Resolume tempo chosen](images/prefs-clock-resolume.png)

| Before the Resync | After it |
|---|---|
| ![Clock chip: RESOLUME 120.0 BPM · press Resync](images/clock-chip-resolume.png) | ![Clock chip: RESOLUME 120.0 BPM · synced](images/clock-chip-synced.png) |

### What Resolume's controls do

Resolume tells the sequencer its tempo, but **not where its beat is**. So the sequencer's beat runs at the right
speed, but at first it can sit up to half a beat off Resolume's. To line the two up, press **Resync** in
Resolume's tempo controls once: that moment becomes beat 1 for both.

| In Resolume | The sequencer |
|---|---|
| Change the BPM (type, drag, tap) | follows at once. |
| **Resync** | lines up with Resolume's beat, and **every playing sequence jumps back to bar 1**. |
| **Pause** | freezes running sequences where they are. |
| **Play** after Pause | continues from there. |
| **Stop** | freezes running sequences. |
| **Play** after Stop | counts as a Resync: lines up, playing sequences start again at bar 1. |

### Checking it

The clock chip shows:

| Chip | Meaning |
|---|---|
| `RESOLUME 128.0 BPM · synced` (green) | Running and lined up with Resolume's beat. |
| `RESOLUME 128.0 BPM · press Resync` (green) | Running at Resolume's tempo, not lined up yet. Press Resync in Resolume. |
| `RESOLUME 128.0 BPM · paused` / `· stopped` (red) | Resolume's transport is paused or stopped; sequences wait. |
| `RESOLUME TEMPO · not connected` (red) | No connection to Resolume; nothing advances. After it reconnects, press Resync again. |

### Good to know

- A Resync restarts *every* playing sequence, also one you started a moment ago. Press it on a downbeat of the
  music, or before you start sequences.
- Tapping the tempo changes the speed but doesn't line anything up. Press Resync after tapping.
- The MIDI input you chose stays saved, so you can switch back to MIDI clock at any time.

## What the sequencer does with the clock

For both sources:

- Steps start **exactly on the tick** where they fall: a sixteenth note is 6 ticks, a bar 96 ticks (4/4 only).
- A sequence starts **at once** when you start it; it isn't quantized to the next bar. Start it on the beat if it
  should line up with the music.
- MIDI clock: **Start, Stop and Continue** messages are ignored: a clock source that sends Start (for example on a
  resync) doesn't restart running sequences. Only Resolume's own **Resync** does that, with the Resolume tempo
  source.
- If the clock **stops** for more than two beats, running sequences freeze where they are (no triggers) and the
  chip shows "no clock". When the clock comes back, they continue from that point.
- MIDI clock: if the port disappears (the source app was restarted), the sequencer reconnects by itself.

## Ableton Link

Choose **Ableton Link** under **Clock source**. The sequencer joins the Link session on your network and follows
its tempo and beat. It only listens: it never changes the session's tempo or beat.

- **Bars:** Link has no bars of its own, only a cycle the apps agree on. The sequencer takes a cycle of 16 beats:
  bar 1, 5, 9… start where the session's 16-beat cycle starts. An app that leads with a 4-beat cycle lines up the
  bar, but the 4 bars may be off by a bar or more.
- **Running:** the clock runs while at least one other Link app is there. If one of them uses Link's start/stop
  sync, it runs only while the session plays.
- **Status bar:** `LINK 124.0 BPM · 2 peers`, `LINK · no peers` (no other Link app found: check that they are on the
  same network and Link is on), `LINK · stopped`.
- **Shift** works as for the other sources.

Don't feed Resolume over Link from the sequencer: it sends the clock on as MIDI clock (see below).

## DJ decks

Connect the DJ system in the **Decks** tab, then press **Use as clock** on a deck, or **Use decks as clock** with
*Auto*: the clock then follows the tempo master, or the loudest deck if the player doesn't name one. It always changes
over on the first beat of a bar. Running sequences stay on the beat; sequences with a bar start line up with the
track's bars. If beat 1 is in the wrong place, move it with **bars ◀ ▶**; the clock follows on the next bar.

If the DJ network **hangs** (no more news from the decks, as when the PRO DJ LINK Bridge stalls), the clock doesn't
stop: it runs on at the last tempo, and the status bar shows **LINK LOST, running on** in red. When the news is back,
it joins the deck again on its next bar. If the deck is stopped meanwhile, the clock stops as soon as the player
says so.

## Sending the clock on

**Preferences → Clock outputs** sends the clock to other programs and devices, as many as you like at the same time:

- **Resync in Resolume**: presses Resync on beat 1 of 16 when Resolume's own count is off, so its 4 bars start on
  bar 1, 5, 9 of the track. Needs OSC input in Resolume. The **Resync** button in the Decks tab presses it once, on
  the next beat 1 of 16.
- **MIDI clock** to the ports you tick. The sequencer doesn't create ports: to reach another program on the same
  computer, create one with loopMIDI. A port the clock comes in on can't be an output.

**For Resolume, use MIDI clock, not Ableton Link.** Tick a MIDI port here (for example *Default App Loopback (A)*),
switch Link off in Resolume and set its BPM to follow MIDI clock from the other end of the loopback (*Default App
Loopback (B)*). Resolume ignores Resync while it is on Link, and Link only lines up the bar, not the 4 bars.

Resync is off while the clock comes from Resolume itself.

### Shift

Each source has its own shift in milliseconds. With `200`, everything goes out 200 ms ahead of the music, to make up
for a projector that is 200 ms late. For the *Resolume tempo* source it applies to the MIDI outputs only. If a separate
clock shifter already does this, leave it at 0.
