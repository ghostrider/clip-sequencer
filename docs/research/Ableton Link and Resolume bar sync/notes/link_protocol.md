# Ableton Link: what peers share (wire protocol and API), and whether any of it can reset another peer's bar counter

Primary source: the Ableton/link repository, shallow-cloned at tag `Link-5.0b4` (commit fd3cc12, 17 Dec 2026). Code citations point to that tag: `https://github.com/Ableton/link/blob/Link-5.0b4/<path>`, shortened below as `L5b4:<path>`. Where 3.x behaviour differs, I say so (based on the 5.0b4 code plus the release notes). I did not diff it line by line against a 3.x checkout.

## 1. Which state is shared, and every payload entry type

### Takeaway
A Link 3.x/4.x peer broadcasts exactly three kinds of musical state: a timeline (`tmln`: tempo, beatOrigin, timeOrigin), a session id (`sess`), and a start/stop state (`stst`: isPlaying, beats, timestamp). The rest is endpoints and ping/pong clock measurement. Link 5.0 (beta since Nov 2026) adds a fourth: `artl`, the arrangement timeline, which is the first mechanism that shares an absolute beat position. There is no quantum field, no bar or phrase number, and no free-form payload.

### Cited Findings
- **Transport.** Discovery uses UDP multicast to 224.76.78.75:20808 (IPv4) or ff12::8080%scope:20808 (IPv6) ([L5b4:include/ableton/discovery/IpInterface.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/discovery/IpInterface.hpp)).
- **Discovery messages.** The protocol header is `'_asdp_v' 1`. Message types are kAlive=1, kResponse=2 and kByeBye=3. The message header carries messageType, ttl, groupId and the sender NodeId ([L5b4:include/ableton/discovery/v1/Messages.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/discovery/v1/Messages.hpp)). The TTL is 5 s with a ttlRatio of 20, so the nominal broadcast period is 250 ms ([L5b4:include/ableton/discovery/PeerGateway.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/discovery/PeerGateway.hpp) lines 248-249; [UdpMessenger.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/discovery/UdpMessenger.hpp) line 209: `nominalBroadcastPeriod = mTtl*1000/mTtlRatio`).
- **Measurement messages.** These use a separate header, `'_link_v' 1`, with kPing=1 and kPong=2 and a 512-byte maximum message size ([L5b4:include/ableton/link/v1/Messages.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/v1/Messages.hpp)).
- **NodeState payload.** `NodeState::Payload = makePayload(Timeline, SessionMembership, StartStopState, OptionalArrangementTimelineEntry)` ([L5b4:include/ableton/link/NodeState.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/NodeState.hpp)). The NodeState struct holds `nodeId, sessionId, timeline, startStopState, optional<ArrangementTimeline>`. Nothing else is in it.
- **PeerState payload.** This is NodeState plus `mep4`/`mep6` (the measurement endpoint, IPv4 or IPv6) and `aep4`/`aep6` (the Link Audio endpoint) ([L5b4:include/ableton/link/PeerState.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/PeerState.hpp)).
- **Every payload key in the 5.0b4 tree** (from a grep for `key =`):

| Key | Hex | Contents | Source file |
|---|---|---|---|
| `tmln` | 0x746d6c6e | Tempo (int64 microsPerBeat), beatOrigin (Beats, int64 micro-beats), timeOrigin (int64 µs, ghost time) | link/Timeline.hpp, link/Tempo.hpp |
| `sess` | — | SessionId: 8-byte NodeId of the founding peer | link/SessionId.hpp, link/NodeId.hpp (`std::array<uint8_t,8>`, random) |
| `stst` | 0x73747374 | isPlaying (bool), beats (Beats on the session timeline), timestamp (µs, ghost time) | link/StartStopState.hpp |
| `artl` (5.0b+) | 0x6172746c | beatOrigin (Beats), launchBeats (Beats), timestamp (µs, ghost time). Optional: serialized only if present | link/ArrangementTimeline.hpp |
| `mep4` / `mep6` | 0x6d657034 / ...36 | UDP endpoint of the ping/pong measurement server | link/PeerState.hpp |
| `aep4` / `aep6` (4.0+) | 0x61657034 / ...36 | UDP endpoint for Link Audio | link/PeerState.hpp |
| `__ht` | 0x5f5f6874 | HostTime (µs), in ping/pong | link/PayloadEntries.hpp |
| `__gt` | 0x5f5f6774 | GHostTime (µs), in ping/pong | link/PayloadEntries.hpp |
| `_pgt` | 0x5f706774 | PrevGHostTime (µs), in ping/pong | link/PayloadEntries.hpp |
| `__pi` (4.0+, Link Audio) | 0x5f5f7069 | PeerInfo: peer name string | link_audio/PeerInfo.hpp |
| `auca` / `aucb` (4.0+) | 0x61756361 / ...62 | Audio channel announcements (name, id) and channel byes | link_audio/ChannelAnnouncements.hpp |
| `chid` (4.0+) | — | ChannelId | link_audio/ChannelId.hpp |
| `_abu` (4.0+) | 0x5f616275 | AudioBuffer: channelId, sessionId, chunks (each with `beginBeats`, `tempo`), codec, PCM bytes | link_audio/AudioBuffer.hpp |

- **Timeline semantics.** `toBeats(t) = beatOrigin + tempo.microsToBeats(t - timeOrigin)` ([L5b4:include/ableton/link/Timeline.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Timeline.hpp)).
- **Ghost time.** Each peer keeps a GhostXForm (slope, intercept) that maps host time to a shared "ghost" time. It gets this from ping/pong measurement of a session peer, preferring the founding peer ([L5b4:include/ableton/link/Sessions.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Sessions.hpp), `launchSessionMeasurement`). The session is re-measured every 30 s (`scheduleRemeasurement`, 30000000 µs).
- **Link's own summary.** The README says Link "synchronizes musical beat, tempo, phase, and optionally start/stop state and arrangement position" ([README](https://github.com/Ableton/link/blob/Link-5.0b4/README.md)).

### Inferences
- Nothing in the 3.x/4.x payload names a bar, phrase or quantum. A receiving peer can only learn the tempo, the shared beat grid (anchored at session beat 0), and the time and session beat at which someone pressed play or stop.
- Link Audio's `_abu` carries `beginBeats` per chunk. That is the session beat of the audio, which a receiver could in theory read as a position. It is audio-stream metadata, though, not a control channel, and only Link Audio receivers use it.

### Gaps
- I did not confirm whether the discovery header's `groupId` field is ever non-zero (it is always written as 0 in `Messages.hpp` line 78).

## 2. Is the quantum shared? Is beat magnitude shared, or only phase?

### Takeaway
The quantum is purely local. It is an argument to every API call and never goes on the wire. Up to Link 4.x only phase relative to each peer's own quantum is synchronized: beat magnitude is "unique to this Link instance". Link 5.0's opt-in Arrangement Sync is the exception: it shares an absolute beat among peers that enable it.

### Cited Findings
- The `beatAtTime` doc comment: "The magnitude of the resulting beat value is unique to this Link instance, but its phase with respect to the provided quantum is shared among all session peers... When arrangement synchronization is enabled this beat time is shared with all other peers that have arrangement synchronization enabled." ([L5b4:include/ableton/Link.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.hpp), around line 285)
- Ableton's concepts page: "This property says nothing about the magnitude of beat values on each timeline, which can be different"; "Link-enabled apps each have their own independent timelines"; "Link guarantees that session participants with the same quantum value will be phase aligned"; "an application provides a quantum value to Link that specifies, in beats, the desired unit of phase synchronization" ([ableton.github.io/link](https://ableton.github.io/link/)).
- **How phase is computed.** `toPhaseEncodedBeats(tl, time, quantum)` "interprets the given timeline as encoding a quantum boundary at its origin". It returns `closestPhaseMatch(beat, beat - tl.beatOrigin, quantum)`, so the phase is measured from the timeline origin, which is session beat 0, for any quantum ([L5b4:include/ableton/link/Phase.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Phase.hpp)).
- **How a peer keeps its own beat magnitude when it receives the session timeline.** `updateClientTimelineFromSession` "preserves the magnitude of beats on the client timeline while encoding the quantization reference point in the time and beatOrigins". The comment says beat 0 on the session timeline "serves as the origin of the quantization grid for all participants" ([L5b4:include/ableton/link/ClientSessionTimelines.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/ClientSessionTimelines.hpp)).
- **What the network sees of a local timeline change.** `updateSessionTimelineFromClient` sends the session a new timeline only "if beat 0 was ... shifted" or the tempo changed. It anchors the new session beat 0 at the client's `timeOrigin` and sets the new session beatOrigin to `max(curSession.toBeats(atTime), curSession.beatOrigin + 1)`, explicitly so that "a modification applied by the client [can't] artificially increase or reduce the timeline's priority" (same file).

### Inferences
- Session beat 0, and with it every multiple of any quantum, is the one grid all peers share. A peer with quantum 16 (Resolume-style 4 bars) and a peer with quantum 4 agree on where beat 0 mod 16 falls, because both measure phase from the same session beat-0 anchor. So the shared grid is 16-beat aligned. However, the integer count of 16-beat cycles each peer displays is local.
- Moving the session grid (shifting session beat 0) is the only network-visible lever in 3.x/4.x. Any shift that is a multiple of the receiver's quantum is invisible to it, because phase mod quantum does not change.

### Gaps
- None for the protocol. How Resolume maps its own 4-bar/16-beat counter onto Link phase is a Resolume implementation detail that this source does not cover.

## 3. forceBeatAtTime, requestBeatAtTime, requestBeatAtStartPlayingTime, setIsPlayingAndRequestBeatAtTime: what other peers see

### Takeaway
`requestBeatAtTime` (when peers are connected) only re-maps the local beat magnitude at the next phase-matching time, so other peers see nothing. `forceBeatAtTime` shifts the session's phase grid for everyone. That is the one 3.x/4.x lever that changes another peer's phase, and it moves another peer's 16-beat cycle boundary only if the shift is not a multiple of that peer's quantum. It cannot "reset" another peer's absolute counter, because the magnitude part of the change stays local. Only `setArrangementBeatAtTime` and `forceBeatAtTime` with Arrangement Sync on (5.0b) push an absolute beat to other peers, and only to peers that also enabled Arrangement Sync.

### Cited Findings
- **`forceBeatAtTimeImpl`.** "There are two components to the beat adjustment: a phase shift and a beat magnitude adjustment". It first calls `shiftClientTimeline(timeline, closestInPhase - curBeatAtTime)`, which is a phase shift, then sets `timeline.beatOrigin += beat - closestInPhase`, which is the magnitude part, always a multiple of the quantum ([L5b4:include/ableton/Link.ipp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.ipp) lines 363-375).
- **`shiftClientTimeline`.** "Using this function and then setting the session timeline with the result will change the phase of the session by the given shift amount." ([ClientSessionTimelines.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/ClientSessionTimelines.hpp))
- **`forceBeatAtTime` doc.** "Rudely re-map the beat/time relationship for all peers in a session... unconditionally map the given beat to the given time and broadcast the result to the session. This is very anti-social behavior... One of the few legitimate uses... is to synchronize a Link session with an external clock source." 5.0 adds: "When arrangement synchronization is enabled it additionally moves the shared arrangement beat to the same position, so peers with arrangement sync follow the jump. The arrangement jump is immediate and non-quantized and preserves the current launch time, so it does not restart transport." ([Link.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.hpp) lines ~362-379)
- **`requestBeatAtTime`, non-arrangement path, with peers connected.** It computes `time = timeAtBeat(nextPhaseMatch(beatAtTime(time,q), beat, q), q)` and then calls `forceBeatAtTime(beat, time, q)`. At that moved time the phase already matches, so the phase shift is zero and only the local magnitude changes ([Link.ipp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.ipp) lines 326-361). The doc says: "If there are other peers... the given beat will be mapped to the next time value greater than the given time with the same phase as the given beat." It exists for "quantized launch" ([Link.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.hpp)).
- **`mbRespectQuantum`.** This SessionState flag selects between the quantized path and the free path. When no peers are connected, a peer "is free to re-map the beat/time relationship whenever it pleases" (Link.hpp doc for `requestBeatAtTime`). I inferred that the flag tracks "peers connected" from the docs and did not trace it in the code.
- **`requestBeatAtTime` with arrangement sync on (5.0b).** If the peer is already playing, it does nothing: `// Ignore request when playing ... return;`. Otherwise it quantizes to the next phase match, calls `setArrangementBeatAtTime(beat, time)`, and sets `launchTime` ([Link.ipp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.ipp) lines 331-349).
- **`requestBeatAtStartPlayingTime(beat, q)`.** If `isPlaying()`, it calls `requestBeatAtTime(beat, startStopState.time, q)`. Otherwise it is a no-op. `setIsPlayingAndRequestBeatAtTime` sets the start/stop state and then calls the former (Link.ipp lines 427-442).
- **`setArrangementBeatAtTime(beat, time)` (5.0b).** It sets `arrangementTimeline = {timeline.toBeats(time) - beat, launchTime}`. Doc: "DANGER: Arrangement synchronization lets peers share an absolute beat time. This method performs an immediate, non-quantized jump: after it is called, beatAtTime(time) == beat." It is a no-op unless arrangement sync is enabled (Link.ipp lines 445-457; Link.hpp lines ~428-441).

### Inferences
- **Pre-5.0.** A peer cannot make another peer's 16-beat counter restart from bar 1 while keeping the grid. It can only slide the shared grid by a fraction of the receiver's quantum, using `forceBeatAtTime` with a non-multiple shift. That moves the receiver's downbeat, which is exactly the "phase jump" Ableton calls anti-social. Whether the receiver then counts the new boundary as "bar 1" depends on whether it derives its counter from phase (`phaseAtTime(t,16)`, which follows the shift) or from its own beat magnitude (which does not).
- In particular, forcing beat 0 at "now" from our app shifts the session grid so that a 16-beat boundary lands at "now" for every peer that uses phase. So a phase-derived 4-bar counter in Resolume would jump to its start. That is the only theoretically workable pre-5.0 trick. It changes the downbeat for all peers, Ableton Live included.

### Gaps
- I did not verify in Controller.hpp how the "peers connected" state sets `mbRespectQuantum` (it is constructed in `captureAppSessionState`).

## 4. Start/stop sync (Link 3.0+): opt-in, semantics, what a peer should do on start

### Takeaway
Start/stop sync, added in Link 3, is opt-in per peer (`enableStartStopSync`). It shares only a user's intent: isPlaying, plus the session beat and time of the request. On a start, each peer is expected to start on its own quantum boundary, typically with `requestBeatAtStartPlayingTime(0, quantum)`, which resets that peer's own local beat magnitude to 0. It does not reset anyone else's. The newest start/stop state wins, by timestamp.

### Cited Findings
- The concepts page: from Version 3, peers share a user's intent to start or stop transport, but only with peers that enable the feature. "Start/stop state changes only follow user actions." "After a peer joins a session it exposes and listens to all upcoming start/stop state changes." The start/stop state is not aligned on join. "It is not expected that applications start or stop at the same time." Each app starts according to its own quantum ([ableton.github.io/link](https://ableton.github.io/link/#arrangement-sync)).
- Test plan STARTSTOPSTATE-1: "App should start playback according to its quantization." STARTSTOPSTATE-2: a newly joined app "should not be playing while LinkHut continues playing" ([ableton.github.io/link](https://ableton.github.io/link/)).
- The Link.hpp class doc: "The transport start/stop state is only shared with other peers when start/stop synchronization is enabled." "When observing a change of start/stop state, audio playback of a peer should be started or stopped the same way it would have happened if the user had requested that change at the according time locally. The start/stop state can only be changed by the user." ([Link.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.hpp))
- **On the wire.** `stst.beats = sessionTimeline.toBeats(hostToGhost(client.time))`, so the start time is expressed as a session beat. A receiver maps it back with `ghostToHost(sessionTimeline.fromBeats(beats))` ([L5b4:include/ableton/link/Controller.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Controller.hpp) lines ~106-126).
- **Acceptance rule.** A received state is adopted only if `startStopState.timestamp > mSessionState.startStopState.timestamp`, only for the current session id, and only if `mStartStopSyncEnabled` (Controller.hpp `handleStartStopStateFromSession`, lines ~514-560).
- **No re-send while playing.** Calling `setIsPlaying(true, …)` while already playing is just a new user request with a new timestamp. I found no code that turns it into a "restart". Receivers whose transport is already playing see isPlaying go from true to true. Whether that does anything depends on the app.

### Inferences
- In the session's own test, start/stop worked against Resolume but did not reset its counter. That fits the protocol: `stst` carries no bar index. Resolume presumably starts or stops its transport at its own quantum boundary and keeps counting phase from the shared session grid, so its 4-bar position follows `phase(sessionBeat,16)`, not "bars since start".

### Gaps
- Whether Resolume calls `requestBeatAtStartPlayingTime(0,16)` and derives its counter from local beat magnitude or from phase is not documented publicly. See the Resolume forum notes in §5.

## 5. Extensions or custom data channels; versions newer than 3.x (2024-2026)

### Takeaway
Link has no generic custom-payload channel. Unknown keys are ignored by parsers that only look for the entries they know. New features arrive as new versioned entries: Link Audio in 4.0 (released 2026) and Arrangement Sync in 5.0 (beta since 10 Nov 2026). Arrangement Sync is the only Link mechanism designed to share an absolute beat or position. It works only if the other peer, here Resolume, ships Link 5 and enables it, and nothing found so far says Resolume does.

### Cited Findings
- **Releases** ([GitHub releases](https://github.com/Ableton/link/releases); tag dates from `git log` on the tags):
  - Link-3.1.5: tag commit 1 Dec 2025.
  - Link 4.0.0 beta 2 (06 Mar): "Make discovery work across subnets."
  - Link 4.0.0 beta 3 (01 Apr): Link Audio in the abl_link C API.
  - Link 4.0 (04 May 2026): "Add support for Link Audio".
  - Link 4.1 (23 Sep 2026) and 4.1.1 (Oct 2026): Link Audio fixes and asio 1.38.2.
  - Link 5.0 beta 1 (10 Nov 2026): "Add Link Arrangement Sync."
  - 5.0b2 (24 Nov): fixes Windows discovery. 5.0b3 (26 Nov): fixes a crash. 5.0b4 (17 Dec 2026): "Harden message parsing". All 5.0 releases are pre-releases.
- **Link Audio** "extends Link with the ability to share audio channels between peers in a Link session" ([ableton.github.io/link](https://ableton.github.io/link/)). Its entries are listed in the §1 table. Audio chunks carry `beginBeats` and `tempo` ([L5b4:include/ableton/link_audio/AudioBuffer.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link_audio/AudioBuffer.hpp)).
- **Arrangement Sync API.** `enableArrangementSync(bool)`: "Enabling arrangement synchronization also enables start/stop synchronization", and disabling start/stop sync also disables arrangement sync. `timeForArrangementIsPlaying()` returns "the quantized launch time at which this peer, and all peers with arrangement sync and the same quantum, begin playing". `setArrangementBeatAtTime(beat, time)` jumps immediately. `beatAtTime` returns the shared arrangement beat while playing, and while stopped "keep[s] the arrangement beat's magnitude but realign[s] its phase" ([Link.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.hpp); [Link.ipp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/Link.ipp) lines 272-294).
- **On the wire, `artl`** = {beatOrigin (session-beat offset of arrangement beat 0), launchBeats, timestamp}. The newest timestamp wins: `arrangementTimeline->timestamp > mSessionState.arrangementTimeline->timestamp` (Controller.hpp lines ~546-560).
- **Asymmetry.** "a start-stop-only peer must NOT change the transport of a peer that has arrangement sync enabled. Start-stop from arrangement propagates to start stop only peers." (Controller.hpp, comment near line 536; also the Link.hpp `setIsPlaying` doc.) The concepts page says the same: changes from start/stop-only peers don't change the transport of arrangement-synced participants ([ableton.github.io/link](https://ableton.github.io/link/#arrangement-sync)).
- Test plan ARRANGEMENT-1: both apps "should begin at the same quantized launch time and show the same arrangement beat as playback advances" ([ableton.github.io/link](https://ableton.github.io/link/)).
- **Resolume's stance (forum, via search snippet only; the forum returns 403 to fetch, so I could not read full posts or dates).** A Resolume developer said "the Link protocol explicitly warns against hard setting the measure position like you'd like, with the re-sync, so we've also decided to honor that and disable re-sync while in Link." Another reply: "generally it's not recommended to change the beat position in link, but we're looking at how we could offer the option" ([Resolume forum p=92716](https://resolume.com/forum/viewtopic.php?p=92716); [p=92602](https://www.resolume.com/forum/viewtopic.php?p=92602)). Treat these as unverified secondary quotes.

### Inferences
- A pre-5.0 receiver, which Resolume Arena 7.26 almost certainly is (it predates Nov 2026), will not parse `artl`. Its parser only handles the keys it knows, and the README's 5.0 feature applies only to "participants that have the feature enabled". So Arrangement Sync from our app cannot reach Resolume 7.26.
- Ableton's "Pulse"-type tools that seem to sync Resolume "through Ableton" most likely use OSC or MIDI next to Link, not Link itself. That is out of scope here; flagged for the other researchers.

### Gaps
- I did not find which Resolume version embeds which Link version, or whether any Resolume release has adopted Link 5 / Arrangement Sync.
- I did not verify that the discovery parser silently skips unknown keys rather than rejecting the message. The 5.0b4 note "Harden message parsing" suggests stricter parsing; I did not read `discovery/Payload.hpp` in full.

## 6. Session timeline conflict resolution (which timeline wins)

### Takeaway
There are two levels. Within a session, the timeline with the larger `beatOrigin` wins. Between sessions, a peer measures the other session's ghost time and joins it if its ghost clock is more than 500 ms ahead (the "older" session, one that has been running longer). Within ±500 ms the lower session id wins. A joining peer adopts the session's tempo and phase. It keeps its own beat magnitude and its own start/stop state.

### Cited Findings
- `updateTimeline`: "We use beat origin magnitude to prioritize sessions. if (timeline.beatOrigin > session.timeline.beatOrigin) ... Adopting peer timeline ... else Rejecting peer timeline" ([L5b4:include/ableton/link/Sessions.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Sessions.hpp) lines ~230-247).
- Local edits must not game this priority. The new session beatOrigin is `max(curSession.toBeats(atTime), curSession.beatOrigin + 1)`, "because otherwise it will get ignored" ([ClientSessionTimelines.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/ClientSessionTimelines.hpp)). So every tempo change or forced shift produces a strictly larger beatOrigin, and the latest edit wins.
- **Joining another session.** After a successful measurement, `ghostDiff = newGhost - curGhost`. The peer switches if `ghostDiff > SESSION_EPS (500000 µs)`, or if `|ghostDiff| < SESSION_EPS && id < mCurrent.sessionId`. Unknown sessions are measured via a peer in them, preferring the founding peer whose NodeId equals the session id. The peer tracks at most `kMaxOtherSessions` other sessions ([Sessions.hpp](https://github.com/Ableton/link/blob/Link-5.0b4/include/ableton/link/Sessions.hpp) lines ~79-190).
- Start/stop: the newest timestamp wins, current session only (Controller.hpp, see §4). Arrangement: the newest timestamp wins (§5).
- Local modifications have a 1000 ms grace period (`kLocalModGracePeriod`) before session updates overwrite the realtime client state (Controller.hpp line 86).
- Test plan principle: apps must not hijack "a jams tempo when joining" ([README](https://github.com/Ableton/link/blob/Link-5.0b4/README.md)).

### Inferences
- If our app joins Resolume's session, it does not take over Resolume's grid. After that, any `forceBeatAtTime` from our app produces a higher beatOrigin and wins, so the phase shift does propagate to Resolume. This is consistent with §3.

### Gaps
- I did not trace what the GhostXForm does to the session timeline when a peer switches sessions. Per `updateClientTimelineFromSession`, the client keeps its beat magnitude and only takes the new phase anchor.
