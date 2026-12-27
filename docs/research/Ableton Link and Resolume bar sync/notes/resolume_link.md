# Resolume Arena/Avenue 7 and Ableton Link: tempo, phase, and the 4-bar beat counter

Research method note: resolume.com/forum returns HTTP 403 to automated fetches, so forum statements below come from search-engine snippets of those threads, not from reading the full pages. Where a quote is marked "(snippet)", the wording comes from the search index and should be checked by opening the link in a browser before it is quoted as exact. The official support article (resolume.com/support/en/link) and the BPM article were read directly.

## 1. Which Link quantum does Resolume use, and does its 4-bar display follow Link's phase?

### Takeaway
Resolume says only that Link keeps "the BPM and the current position in the measure" in sync. That means bar phase (4 beats). It never claims that the 16-beat (4-bar) phrase position is shared. No Resolume source names its quantum, so whether it is 4 or 16 has to be tested.

### Cited Findings
- Official manual: "It will now automatically keep the BPM and the current position in the measure in sync between all connected computers." — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- "It's primarily used to sync the tempo of different devices or software." — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- Resolume's beat indicator is phrase-based: "this square will light up with a little outline every 16 beats". Resync makes everything BPM-synced "jump back to the first beat of the first bar of the first phrase." — [Resolume support: BPM](https://resolume.com/support/en/bpm)
- Users of VirtualDJ to Link to Resolume report a persistent phase offset in the beat (snippet: "there is a phase shift in beat") and say neither VirtualDJ nor Resolume lets you reset the downbeat, while Traktor does. — [Resolume forum: VirtualDJ > Ableton Link > Resolume](https://resolume.com/forum/viewtopic.php?t=19361); [VirtualDJ forum: Ableton link & VDJ shifted by one beat](https://virtualdj.com/forums/244465/VirtualDJ_Technical_Support/Ableton_link___VDJ_shifted_by_one_beat.html)
- Zoltán (Resolume team), snippet: "most DJ softwares and applications completely ignore the beat grids with Ableton link, that's where this issue comes from." — [Resolume forum p=92602](https://www.resolume.com/forum/viewtopic.php?p=92602) / [p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652)

### Inferences
- "Position in the measure" points to a Link quantum of 4 (one bar). If that is right, Link fixes which beat of the bar Resolume is on, and Resolume keeps its own count of which of the 4 bars (beats 1–16) it is in. A Link peer can then shift Resolume's bar phase but not the bar number of its 16-beat counter. Another possibility is that Resolume uses quantum 16. Then Link's beat time (beat mod 16) sets the 4-bar position, and a peer could change it by forcing beat time (for example a Link start with "sync start/stop" or a request at quantum 16). Test both: run a Link peer at quantum 16, start it at beat 4 or 8 mod 16, and see whether Resolume's square shows bar 2 or 3.
- Link's design adds to the problem. Phase is only guaranteed to align modulo each peer's own quantum. Two peers with different quanta (DJ software at 4, an app at 16) agree on beat phase but not on phrase position.

### Gaps
- No Resolume source (manual, changelog, staff post) names the quantum value. Not found.
- No source says whether Resolume implements Link Start/Stop Sync (the Link 3.0 feature). The official article does not mention it.

## 2. Does Resolume support Link start/stop sync?

### Takeaway
No first-party source documents Link Start/Stop Sync in Resolume 7. The only start/stop-to-Resolume bridge found is third-party: ShowSync's Resolume M4L device, which works over OSC from inside Ableton Live, not over Link.

### Cited Findings
- The official Link article covers joining, BPM and measure sync, equality of peers, and the disabled Resync/Pause. It says nothing about start/stop. — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- ShowSync Resolume M4L options: "`Link Tempo` Links Resolume's global tempo to Ableton Live." / "`Link Start/Stop to Pause` Links Resolume's transport state to Ableton Live." / "`Resync on Start` Links Resolume's re-sync position to Ableton Live." Setup note: "In Resolume make sure the default port is set to receive OSC, and that bundles are turned on." — [ShowSync: Resolume M4L](https://support.showsync.com/sync-tools/resolumem4l/introduction)

### Inferences
- "Resync on Start" in an OSC-based tool suggests the tool sends Resolume's resync over OSC when Live's transport starts. That would be a non-Link way to set bar 1. It matters for the "Pulse app syncs Resolume through Ableton" observation: such tools likely use Ableton (M4L) plus OSC, not Link alone.
- The project's own probe (2026-12-27) found that start/stop works but does not reset Resolume's counter. That fits Resolume either ignoring Link start/stop or mapping it only to play/pause.

### Gaps
- Whether Resolume 7.2x reads Link's start/stop state at all. Not documented and needs a test.
- The ShowSync page does not list the OSC addresses it sends.

## 3. Why are Resync and Pause (and tap, x2, /2) disabled or ignored under Link? Has it changed?

### Takeaway
This is deliberate. Resolume disables Resync and Pause under Link so it does not push a hard reset or a pause to every peer. Staff say they "may look at how to offer the option", but no release note found adds a local-only resync. Tap and x2 stay active and change the tempo for the whole Link session.

### Cited Findings
- Manual: "When using Link, the Resync and Pause buttons for the BPM are disabled. It's considered bad musical practice to do a hard reset of the measure like this, or completely pause the BPM altogether." — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- Manual: "Link assumes complete equality of everyone in the session." It also says changing the BPM (for example x2) in Resolume speeds up every other app, and that "you can change the BPM just as abruptly as anybody else." — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- Resolume staff, snippet: they don't want to send it out, which is why those buttons are disabled when Link is enabled. Another staff snippet: a resync would manipulate the beat grid and pause playback across other applications. — [Resolume forum p=92602](https://www.resolume.com/forum/viewtopic.php?p=92602); [p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652); [p=92716](https://resolume.com/forum/viewtopic.php?p=92716)
- Zoltán, snippets: "it's not recommended to change the beat position in link, but we're looking at how we could offer the option." Also: "you can take Resolume out of the Link any time, and have the Resync available." — [Resolume forum p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652); [p=91877](https://resolume.com/forum/viewtopic.php?p=91877)
- User feature request (about 2023–2025): make the BPM section "'local only' when Link is active", so Resolume takes tempo from Link but keeps Resync, x2 and /2 local. Another user: "I'm currently doing this through middleware I wrote but it would be great to have this built in by default." — [Resolume forum p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652); [p=92716](https://resolume.com/forum/viewtopic.php?p=92716)
- Changelog items found (third-party summary, not the official page): 7.27, a fix so that loading a composition with Link enabled does not change the composition tempo display; 7.22, a global stop button that stops and rewinds timeline and BPM animations. Neither changes Resync under Link. — search summary; the official [release notes](https://downloads.resolume.com/release-notes) URL returned 404 to the fetcher.

### Inferences
- There is no evidence that a "local only" Link mode exists in 7.2x. Treat it as not existing until someone checks it in the live Preferences or the BPM panel.

### Gaps
- The exact staff wording and post dates could not be checked (forum 403). Open the threads above in a browser.
- The official 7.x changelog could not be fetched (downloads.resolume.com/release-notes returned 404). Check resolume.com/news or the in-app update notes for 7.2x/7.3x Link entries.

## 4. Is there a Resolume setting that changes how the bar counter aligns with Link?

### Takeaway
No Link quantum, phase offset or bar offset setting is documented. The only documented controls are Show Ableton Link (View menu) and the toolbar Link button. Beat Snap (clip launch quantisation) is the one setting users report as a partial workaround.

### Cited Findings
- "By default, Link is hidden in the View menu. After making it visible via View > Show Ableton Link, a button will pop up in the toolbar." — [Resolume support: Ableton Link](https://resolume.com/support/en/link)
- User workaround, snippet: setting Beat Snap to 1/4 bar let them launch clips at any beat position, though it did not fix effect parameters. — [Resolume forum p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652)

### Gaps
- None of the sources found mentions a quantum, phase or offset preference. A visual check of Preferences > MIDI/OSC and the BPM panel in 7.26 is still needed.

## 5. MIDI clock in Resolume: Start, Stop, Continue, SPP; MIDI clock together with Link; Resync over MIDI or OSC

### Takeaway
Resolume receives MIDI clock and does not send it. It waits for Clock Start when clock input is first enabled. Users switch from Link to MIDI clock because Resync is then allowed. No source documents Song Position Pointer handling. MIDI clock and Link at the same time is not documented, and would mean two tempo masters.

### Cited Findings
- Resolume cannot send MIDI clock, only receive it. Clock input is enabled per device in the MIDI preferences, and "When you first enable Clock Input for a device, Resolume will wait for the Clock Start signal." — search summary of the Resolume manual ([Resolume Avenue & Arena Manual PDF](https://transquebec.com/wp-content/uploads/Resolume-Manual.pdf); [Arena 7 manual PDF](https://audioeffetti.com/product/documents/RES/ARENA7X4-01.pdf), too large to fetch)
- User workaround: switch to MIDI clock because Resolume then lets you reset the downbeat (Resync). — [Resolume forum t=19361](https://resolume.com/forum/viewtopic.php?t=19361)
- Another workaround: a "sync" clip in Live that triggers Resolume's resync periodically, with the side effect that "Resolume will always jump to the opposite end of the loop bracket when Resync is triggered" (snippet). — [Resolume forum t=19361](https://resolume.com/forum/viewtopic.php?t=19361)
- Background (MIDI spec, not Resolume): MIDI Start resets Song Position to 0; Continue resumes; SPP should only be sent while stopped. — [MIDI spec: Syncing Sequence Playback](http://midi.teragonaudio.com/tech/midispec/seq.htm)
- Older thread on external MIDI ticks and BPM-synced clips (Resolume 3/4 era, flagged as old). — [Resolume forum t=8882](https://resolume.com/forum/viewtopic.php?t=8882)

### Inferences
- If Resolume follows the MIDI spec, MIDI Start (and possibly SPP 0 followed by Continue) would set bar 1 on the MIDI clock path. Whether Start resets the 16-beat counter, or only starts the clock, is undocumented. Test it with the project's clock_gen.

### Gaps
- SPP support: no source found.
- Whether MIDI clock input can run with Link enabled, and which one wins: no source found.

## 6. OSC, WebSocket and REST for the tempo controller: can anything set the beat position, and does it work under Link?

### Takeaway
No address sets a beat or bar position. The 7.x tempo controller exposes tempo, play_state and the events tempo_tap, resync, tempo_push and tempo_pull. The older `/playbackcontroller/resync` OSC address belongs to Resolume 3–5 (flagged as old). The project's own probe says OSC resync on `/composition/tempocontroller/resync` worked "Link on and off" on 7.26, but this conflicts with the user's later report that resync messages are ignored.

### Cited Findings
- Old OSC reference (Resolume 4/5 era): `/playbackcontroller/resync` (Int 0/1, "resetting the BPM clock"), `/playbackcontroller/tap`, `/playbackcontroller/paused`, `/playbackcontroller/timingmulttwo`. — [artteknika Resolume OSC reference](https://artteknika.hatenablog.com/entry/resolume-osc-reference-en); [CDM: Resolume OSC reference and tricks](https://cdm.link/resolume-osc-reference-and-tricks/); [Resolume forum p=20885](https://resolume.com/forum/viewtopic.php?p=20885)
- How to find exact addresses in 7.x: "enter OSC Shortcut mode (Shortcuts > Edit OSC), and click a control. The Shortcuts panel will show the OSC address." — search summary (see [CDM](https://cdm.link/resolume-osc-reference-and-tricks/))
- Project probe, Arena 7.26 (local file `D:\video_library\clip-sequencer\docs\resolume-api-notes.md`, lines 328–344): REST `tempocontroller` has `tempo`, `play_state` (Play/Pause/Stop), and events `tempo_tap`, `resync`, `tempo_push`, `tempo_pull`, with "No beat or bar position anywhere in it". On the WebSocket, Resync shows up as two `parameter_update`s (press and release, about 100 ms apart). The OSC input `/composition/tempocontroller/resync` with 1 then 0 "works … its beat display then counts from bar 1 (checked by eye 2026-12-27, Arena 7.26, Link on and off)", but press and release sent back to back was "mostly ignored". The Ableton Link state was "not probed".
- Workaround: a VirtualDJ script that sends TAP and RESYNC to Resolume (over MIDI or OSC, not Link). — search summary of [Resolume forum p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652)

### Inferences
- The two observations conflict and need a controlled retest: resync under Link "works" by eye versus is "ignored". Possible explanations:
  - (a) The UI button is greyed out under Link, but the OSC or parameter event still fires on the WebSocket without moving the phase.
  - (b) Resolume resets for one frame and then snaps back to Link's phase (quantum 4 would keep the bar phase, and 16-beat phase snaps back if the quantum is 16).
  - (c) Timing: press and release must be held about 100 ms apart.

  Option (b) is consistent with the manual's statement that Link keeps "the current position in the measure" in sync.
- No REST, WS or OSC target found writes a beat position. Under Link, the only levers on phase that remain are Link's own timeline (a peer changing the session's beat time, which Link only lets a peer do via a "forced" timeline commit) and leaving Link.

### Gaps
- Whether the 7.x OSC resync has any lasting effect while Link is on: conflicting local evidence, and no public source.

## 7. Forum threads on aligning Resolume's 4-bar counter with DJ software or Ableton under Link, and the fixes users found

### Takeaway
This is a known, recurring complaint with no in-Link fix. Users fall back to one of these:
- MIDI clock instead of Link (Resync allowed)
- leaving Link to resync, then rejoining
- OSC or MIDI resync from a script or middleware (VirtualDJ script, Live "sync" clip, ShowSync M4L "Resync on Start")
- a VDMX Link relay on Mac
- Beat Snap 1/4 bar

### Cited Findings
- VirtualDJ to Link to Resolume: phase or downbeat offset. MIDI clock and M4L (Resolume Dispatcher) are suggested as workarounds, as is a VDMX relay. Notes that "Link only works with ASIO" on Windows (2018, old). — [Resolume forum t=19361](https://resolume.com/forum/viewtopic.php?t=19361); [Resolume forum t=17965 (Link on same computer)](https://resolume.com/forum/viewtopic.php?t=17965)
- Serato and Link threads. — [Can't Link Resolume to Serato p=67950](https://resolume.com/forum/viewtopic.php?p=67950); [p=87717](https://www.resolume.com/forum/viewtopic.php?p=87717)
- Beat-synced layers triggering issues under Link. — [Issue triggering beat synced layers t=19683](https://resolume.com/forum/viewtopic.php?f=12&t=19683)
- VirtualDJ wish: an "Ableton Link reset downbeat" button (the DJ-side request matching the same problem). — [VirtualDJ forum](https://virtualdj.com/forums/250681/Wishes_and_new_features/Ableton_Link_reset_downbeat__effect_button.html)
- The "local only" BPM-section request and Zoltán's replies (see section 3). — [p=92652](https://www.resolume.com/forum/viewtopic.php?p=92652), [p=92602](https://www.resolume.com/forum/viewtopic.php?p=92602), [p=91877](https://resolume.com/forum/viewtopic.php?p=91877)

### Inferences
- Users with the same goal (DJ downbeat into Resolume's 4-bar counter) have only got there outside Link. The practical options for this app:
  - drive Resolume by MIDI clock with a Start/resync path
  - briefly take Resolume out of Link, send Resync, then rejoin (Link keeps bar phase but Resolume's own bar count stays)
  - align the Link session's beat time itself so that beat 0 mod 16 lands on the DJ phrase. This only helps if Resolume derives its 16-beat counter from Link beat time, so test whether its quantum is 16.

### Gaps
- No thread found reports that an external Link peer can set Resolume's 4-bar counter.
- No Reddit or YouTube source with concrete 7.2x results was found in the time available.
