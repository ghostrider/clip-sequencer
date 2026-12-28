# How other apps align Resolume's bar/phrase counter with a DJ or a DAW

Scope: Resolume 7 era (2019-2026). Terms used below. "Beat alignment" means beats coincide. "Bar alignment" means the downbeat (beat 1 of 4) coincides, which is Link quantum 4. "Phrase alignment" means Resolume's 4-bar / 16-beat counter starts at bar 1 together with the music's phrase.
Note on access: resolume.com/forum returned HTTP 403 to automated fetches. Forum findings below therefore come from search-result snippets, not from reading the full threads. They are marked "(snippet)".

## Pulse (Hybrid Constructs, "Pulse 2"): how it syncs with Resolume

### Takeaway
Pulse detects tempo and downbeat from audio. It reaches Resolume only through Ableton Link, which carries tempo and 4/4 bar phase (bar alignment). Its open-source Resolume FFGL plugin, "PulseControl", only sends Tap/Resync/colour back to Pulse. It does not resync Resolume. Nothing documents 16-beat phrase alignment.

### Cited Findings
- Pulse "sends the tempo and bar phase to every application and device that supports Ableton Link". Its outputs "carry the position in the 4/4 bar". Pressing Resync (Return/Enter) "on the first beat of the bar" resets Pulse's own downbeat. Tap, Resync, Half and Double can be controlled over MIDI, OSC and PulseNet. — [Pulse overview](https://hybridconstructs.com/support/pulse/overview)
- Product page: one beat goes out over Ableton Link, MIDI, OSC and PulseNet. "Tempo and bar phase for every Link peer on the network". "Plugins for Resolume and grandMA3, or your own client over UDP." — [Pulse 2 product page](https://hybridconstructs.com/pulse)
- PulseNet is JSON over UDP. It has the fields `measure` (0-4, "where we are in the bar"), `beat` (0-3, 0 = downbeat), `confidence`, `bpm`, `color` and `lock`. There is no phrase field. The Resolume plugin, PulseControl, is open source. — [PulseNet protocol](https://hybridconstructs.com/support/pulse/pulsenet); [PulseControl source](https://github.com/Hybrid-Constructs/OpenSourceFFGL/tree/main/PulseControl)
- PulseControl.cpp is an FFGL effect (ID `HV37`). Its parameters are Tap and Resync (event), plus Color H/S/B/A and Sample Color. It sends JSON `tap`, `resync` and `color` over PulseNet. It never reads host BPM or beat info, and it never changes Resolume's tempo or resyncs Resolume. — [PulseControl.cpp](https://raw.githubusercontent.com/Hybrid-Constructs/OpenSourceFFGL/main/PulseControl/PulseControl.cpp)
- Resolume forum users: Pulse "works through Ableton link". With Link on, "the Resync and Pause buttons are ... greyed out", and that is by design (snippet). — [Resolume forum p=92716](https://resolume.com/forum/viewtopic.php?p=92716), [p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652)
- In a 2025 "Pulse Help" thread about using ShowKontrol BPM, the developer said "Try Ableton Link, but it won't be grid accurate" (snippet). — [Resolume forum p=103777](https://resolume.com/forum/viewtopic.php?p=103777)
- Name clash: DjMirror also sells a product called "Pulse", which has Link output in a paid tier. It is not the same product. — [djmirror.com](https://djmirror.com/)

### Inferences
- Pulse realigns Resolume like this. The user presses Resync in Pulse, which moves Pulse's own downbeat. Pulse is a Link peer, so the shared Link bar phase moves, and Resolume follows that Link phase. This gives bar alignment (quantum 4). It cannot pick which of Resolume's 4 bars is "bar 1". So Pulse does not reset Resolume's counter directly. It shifts the Link timeline that Resolume follows.
- Our own app can do the same as a Link peer: commit a new timeline (`setTempo`, plus `requestBeatAtTime`/`forceBeatAtTime`) so that beat 0 lands on the desired downbeat. Whether Resolume's 16-beat display also lines up depends on the quantum Resolume uses, or whether it derives its bar count from the Link beat value modulo 16. That is not documented. See Gaps.

### Gaps
- No Pulse documentation says whether Resolume's 4-bar counter ends up phrase-aligned. The full forum threads could not be read (403).

## Beat Link Trigger / beat-carabiner (Deep Symmetry, Pro DJ Link)

### Takeaway
BLT drives Ableton Link through Carabiner. It aligns either beats or whole 4-beat bars ("Align bars", on by default), and it can send Link start/stop (Link 3 transport). The guide does not mention phrase (16-beat) alignment or Resolume.

### Cited Findings
- "Triggers that work with Link can align the beat grid with either individual beats, or entire bars of four beats (the default)." Uncheck `Align bars` to get beat-only alignment. In Passive mode the Carabiner window offers the same choice, and `(carabiner/align-bars true)` sets it from expressions. "Pioneer gear will only sync to individual beats, and won't attempt to line up downbeats." — [BLT guide, Link](https://blt-guide.deepsymmetry.org/beat-link-trigger/Link.html)
- The Start/Stop checkbox uses Link Transport Control (protocol version 3). The other system will "start playing when the trigger activates, and stop when it deactivates". Expressions can call `(beat-carabiner/start-transport)` and `stop-transport`. — [BLT guide, Link](https://blt-guide.deepsymmetry.org/beat-link-trigger/Link.html)
- beat-carabiner "manages the binding between Ableton Link and Beat Link", in both directions. — [beat-carabiner GitHub](https://github.com/Deep-Symmetry/beat-carabiner)

### Inferences
- BLT targets quantum-4 bar alignment. Pioneer's beat-within-bar from the CDJs becomes the Link bar phase. Phrase alignment of Resolume's counter is not a documented BLT feature.

### Gaps
- The exact quantum value BLT passes to Carabiner, and whether BLT has any Resolume-specific OSC integration, were not found.

## ShowKontrol / TCNet / Pro DJ Link Bridge to Resolume

### Takeaway
Resolume's native Pioneer (TCNet) integration syncs video playheads to track time. It is not a beat or phrase counter feed. The official article mentions no BPM, bar or phrase use.

### Cited Findings
- "Resolume will now sync the playhead of the video to the audio" / "will perfectly follow the time of the audio track". The setup uses Pro DJ Link Bridge or ShowKontrol and the View > Pioneer DJ TCNet option. The article does not mention BPM, beat, bar or phrase. — [Resolume: Sync to Pioneer DJ Players](https://resolume.com/article/137)
- Resolume 7.12 (2022) added Pioneer DJ sync. — [CDM](https://cdm.link/2022/06/resolume-7-12-now-syncs-your-live-visuals-with-pioneer-dj-gear-among-other-goodies/)
- A forum user says Pro DJ Link provides Beat, Bar and Phrase data for the playing track (snippet; unverified). — search results around [Resolume forum p=90097](https://resolume.com/forum/viewtopic.php?p=90097)

### Gaps
- ShowKontrol's own docs on sending bar/phrase cues to Resolume over OSC/MIDI were not found.

## DJ software over Link (VirtualDJ, Traktor, djay, Serato, rekordbox, Engine DJ)

### Takeaway
DJ apps share tempo and beat phase over Link. Several cannot "resync" the downbeat from the DJ side. Users who needed Resolume's downbeat reset moved Resolume to MIDI clock. No source documents a DJ app using a 16-beat quantum, or reaching Resolume phrase alignment over Link.

### Cited Findings
- VirtualDJ: "there's no way to 'resync' the beat in Virtual DJ with Ableton Link". Traktor has a resync button. A VJ's effects drift out of the DJ's downbeat (sean, 5 Oct 2023). The feature request for a downbeat reset (dj manos, 25 Jan 2023) shows no developer reply. — [VirtualDJ forum](https://virtualdj.com/forums/250681/Wishes_and_new_features/Ableton_Link_reset_downbeat__effect_button.html)
- A VirtualDJ user found that "neither Virtual DJ nor Resolume allow you to reset the downbeat". They ended up using MIDI clock, "which Resolume allows you to reset the downbeat on" (snippet). — [Resolume forum, VirtualDJ > Ableton Link > Resolume](https://www.resolume.com/forum/viewtopic.php?p=78118)
- Another VirtualDJ thread: "Ableton link VDJ shifted by one beat". — [VirtualDJ forum 244465](https://virtualdj.com/forums/244465/VirtualDJ_Technical_Support/Ableton_link___VDJ_shifted_by_one_beat.html)
- Traktor (NI): "due to tempo offsets or when you resume playback after having stopped, your sync to Ableton Link may be out of phase with other peers" (snippet; the NI article URL returned 404 on fetch).
- djay "synchronizes its tempo and beat position with the shared session". — [Algoriddim djay manual, Ableton Link](https://help.algoriddim.com/user-manual/djay-pro-mac/dj-tools/performance-tools/ableton-link)
- Serato to Resolume: one user "can never get the tempo to update Serato->Resolume only the other way around" (snippet). — [Resolume forum p=67950](https://resolume.com/forum/viewtopic.php?p=67950)
- Link itself syncs "beat, tempo, phase, and start/stop commands". It carries no Song Position. — [Ableton Link docs](https://ableton.github.io/link)

### Gaps
- No primary docs were found for the Link quantum used by rekordbox, Engine DJ, Serato or Traktor.

## ResolumeM4L (Showsync), TouchDesigner and other OSC tools

### Takeaway
ResolumeM4L does not use Link for this. It drives Resolume over OSC (tempo, pause and "Resync on Start"), which only works while Resolume is NOT in Link mode. TouchDesigner users do the same: they read Link in TD and send x2, /2 and resync back to Resolume over OSC.

### Cited Findings
- ResolumeM4L's Dispatcher sends OSC to Resolume, with the default port and bundles enabled. Options: `Link Tempo` ("Links Resolume's global tempo to Ableton Live"), `Link Start/Stop to Pause` ("Links Resolume's transport state to Ableton Live") and `Resync on Start` ("Links Resolume's re-sync position to Ableton Live"). — [Showsync ResolumeM4L intro](https://support.showsync.com/sync-tools/resolumem4l/introduction)
- A TouchDesigner user takes Link into TD, has "their own x2, /2, resync functions that send values back to Resolume via OSC" (snippet). — [Resolume forum p=87724](https://resolume.com/forum/viewtopic.php?p=87724) / [p=87676](https://resolume.com/forum/viewtopic.php?p=87676)
- rkbx_link bridges rekordbox to OSC/Link and sends tempo plus a "looping counter which increases on every beat". — [rkbx_link GitHub](https://github.com/grufkork/rkbx_link)
- A Resolume team member suggested setting Beat Snap to the drop length, so clips launch in sync to any beat without resetting the downbeat (snippet). — [Resolume forum p=79317](https://resolume.com/forum/viewtopic.php?p=79317)

## Does any tool reset Resolume's bar counter while Resolume is in Link mode?

### Takeaway
No. Resolume deliberately disables Resync and Pause in Link mode. That explains why OSC resync messages are ignored when Link is on. The tools that do phrase-level resets (ResolumeM4L, TD scripts, MIDI clock setups) run Resolume off Link. Link-based tools such as Pulse and BLT can only move the shared Link timeline, and that gives bar (quantum-4) alignment.

### Cited Findings
- With Link on, "the Resync and Pause buttons for the BPM are disabled". "It's considered bad musical practice to do a hard reset of the measure like this, or completely pause the BPM altogether." Link keeps "the BPM and the current position in the measure in sync". — [Resolume: Ableton Link](https://resolume.com/support/en/link); [Resolume article 63](https://resolume.com/article/63)
- The forum's advice for anyone who needs resync is to turn Link off. A VirtualDJ user resolved downbeat resets by switching Resolume to MIDI clock (snippets). — [Resolume forum p=92716](https://resolume.com/forum/viewtopic.php?p=92716); [p=78118](https://www.resolume.com/forum/viewtopic.php?p=78118)

### Inferences
- There are three workable routes for our app.
  - (a) Resolume on its own clock or MIDI clock, not Link. Then send the OSC tempo-controller resync or MIDI Start/SPP at the phrase start. This is what ResolumeM4L and TD users do.
  - (b) Stay on Link as a peer. Force the Link timeline (`forceBeatAtTime`) so that the beat at the phrase start is a multiple of 16. This only realigns the phrase if Resolume derives its 16-beat display from the absolute Link beat, or uses quantum 16. That needs a probe.
  - (c) Accept bar alignment over Link and handle phrase alignment inside our own sequencer.

### Gaps
- Resolume's internal Link quantum (4 or 16), and whether its 4-bar display is "beat mod 16" of the Link timeline, are undocumented. Determine this by probe: as a Link peer, force beat 0 / beat 4 / beat 8 at a known time and watch Resolume's bar display.
