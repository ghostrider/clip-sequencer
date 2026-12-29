# TCNet notes

TCNet is TC Supply's (ShowKontrol, Event Imagineering Group) open protocol for sharing time code and track data
between DJ and show systems. Pioneer DJ players speak Pro DJ Link among themselves; Pioneer's free
**PRO DJ LINK Bridge** (Windows/macOS) and ShowKontrol translate that into TCNet. Resolume, lighting desks and
media servers receive TCNet.

Source: **TCNet Link Specification V3.5.1B** (02/03/2022), linked as "TCNET PROTOCOL SPECIFICATION (V3.5.1B)" on
https://www.tc-supply.com/support-documents (PDF: https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf).
Everything below is from that document; the implementation is `tools/deck-view/sources/tcnet/`. **Nothing here
has been checked against a real Bridge yet** (see "Open points").

## Network

- UDP. Broadcast: 60000 (opt-in, opt-out, status, application data), 60001 (time packets), 60002 (listen as well,
  says the join procedure). Unicast: each node's own listener port, 65023..65535 (default 65023), announced in
  its opt-in.
- Joining: listen on 60000..60002, send an opt-in every 1000 ms (broadcast to 60000 and unicast to every known
  node's port), keep a list of the nodes from their opt-ins, drop nodes that disappear.
- Node types: 1 auto, 2 master, 4 slave, 8 repeater. Only a master or repeater sends data; a slave or repeater
  requests it.
- Node options (sum of flags): 1 needs authentication, 2 listens to control messages, 4 listens to application
  data, 8 do not disturb.
- Node timer: microseconds within the current second (0..999999).

## Management header (24 bytes, little endian)

| byte | size | field |
|---|---|---|
| 0 | 2 | node ID (unique per IP) |
| 2 | 1 | protocol version major |
| 3 | 1 | protocol version minor |
| 4 | 3 | "TCN" |
| 7 | 1 | message type |
| 8 | 8 | node name (ASCII, 8 characters) |
| 16 | 1 | sequence number |
| 17 | 1 | node type |
| 18 | 2 | node options |
| 20 | 4 | timestamp (µs) |

Message types: 2 opt-in, 3 opt-out, 5 status, 10 time sync, 13 error/notification, 20 request, 30 application
data, 101 control, 128 text, 132 keyboard, 200 data, 204 data file (artwork), 254 time.

## Packets used

- **Opt-in** (2, 68 bytes): node count 24 (u16), listener port 26 (u16), uptime 28 (u16 seconds, rolls over every
  12 h), vendor 32 (16), application 48 (16), version 64/65/66.
- **Opt-out** (3, 28 bytes): node count 24, listener port 26. Sent once when leaving.
- **Status** (5, 300 bytes, every 1000 ms): node count 24, listener port 26, layer sources 34..41, layer states
  42..49, track IDs 50..81 (u32 per layer), SMPTE mode 83, auto master mode 84, layer names 172..299 (16 each).
- **Time sync** (10, 32 bytes): step 24 (0 initialise, 1 response), listener port 26, remote timestamp 28. A node
  that gets step 0 answers with step 1, its own timestamp, and the sender's timestamp as remote timestamp.
- **Error / notification** (13, 30 bytes): data type 24, layer 25, code 26 (u16: 1 unknown request, 13 not
  possible, 14 no data, 255 OK), message type of the request 28 (u16).
- **Request** (20, 26 bytes): data type 24, layer 25. Unicast to the master's listener port; the answer is a data
  packet or an error notification.
- **Time** (254, 162 bytes, every 1..40 ms, broadcast to 60001 and unicast to local nodes). Per layer i = 0..7
  (layers 1, 2, 3, 4, A, B, M, C): current time ms 24+4i, total time ms 56+4i, beat marker 88+i (0 unknown,
  1..4), layer state 96+i, on air 154+i (fader 0..255). SMPTE time code per layer 104..153.
- **Data** (200): data type 24, layer 25 (1..4 decks, 5 A, 6 B, 7 master out, 8 reserved).
  - **Metrics** (2, 122 bytes; sent on change and on request): state 27, sync master 29 (≠ 0 taken as "is the master"; not checked on a Bridge), beat marker 31, track
    length ms 32, position ms 36, speed 40 (32768 = 100 %), beat number 57, BPM 112 (u32), pitch bend 116 (u16,
    32768 = 100 %), track ID 118.
  - **Metadata** (4, 548 bytes): artist 29 (256 bytes), title 285 (256), key 541 (u16), track ID 543. Text is
    UTF-8 up to protocol 3.4.9 and UTF-16 from 3.5.0.
  - **Split data** (beat grid 8, small waveform 16, big waveform 32): total size 26, total packets 30, packet
    number 34, cluster size 38 (reserved for the small waveform), payload from 42. Beat grid and small waveform
    at most 2400 payload bytes per packet (2442 bytes in all), big waveform 4800.
  - **Beat grid**: 8 bytes per beat at beat number × 8 (offset in the packet: beat × 8 − packet number × 2400):
    beat number (u16), type (20 downbeat, 10 upbeat), reserved, time ms (u32).
  - **Small waveform**: 1200 bars, **big waveform**: length depends on the track; each bar a colour byte and a
    level byte. Drawing as described in the spec: red = green = colour value, blue = 255 (Pioneer's blue look).
  - Cue data (12) and mixer data (150) are in the spec but not used yet.

Layer states: 0 idle, 3 playing, 4 looping, 5 paused, 6 stopped, 7 cue button down, 8 platter down, 9 fast
forward, 10 fast reverse, 11 hold.

## How the adapter uses it

- Joins as slave "DECKVIEW", follows the first node that sends time packets (the master), treats layers 1..4 as
  decks 1..4.
- Position from time packets (current time / 1000 = track seconds), play state from the layer state (3 and 4 =
  playing), length from total time.
- Asks for metrics once a second per loaded deck (BPM, track ID) and for metadata when the track changes.
- On `getTrack`: beat grid, small waveform (overview), big waveform (zoom view), one after the other, each up to
  three times; incomplete data is not used. The beats are renumbered so the first downbeat is beat 0. The analysed
  BPM is the average over the grid.
- Track key: master, layer and track ID. TCNet data is per layer, so a track's data can only be fetched while it is
  loaded.

## What our Bridge does (probe of 2026-12-29)

PRO DJ LINK Bridge 1.1.67 on another PC, protocol 3.5, **no players connected** (`tools/tcnet-probe.mjs`):

- Opt-in: node type 2 (master), options 7: it wants a login for extended data. Listener port 65102.
- **Source port and route don't matter here:** metrics were answered on all three routes (broadcast from 60000, unicast
  from 60000, unicast from 65023), so the source port rule reported below does not hold for this version. Metadata
  and mixer came three times in all, probably once per route, but too late for, or filtered out by, that probe.
- **Mixer** data (150, 270 bytes) comes without login, with layer 0. All zero without a DJM.
- **No answer and no error** for beat grid, cues, small and big waveform, artwork. Either the login or the missing
  track; only a player with a track can tell.
- Time packets have 154 bytes: **no on-air bytes** (154..161). On air has to come from the mixer packet.
- Data comes from its port 60002, opt-ins to known nodes from 60009.

## What a real Bridge does (reported by others)

From the notes of [9c5s/node-tcnet](https://github.com/9c5s/node-tcnet) (docs/wiki, April 2026), tested by its author
against PRO DJ LINK Bridge:

- **Source port:** the Bridge only takes packets sent from port 60000, and data requests broadcast to 60000 with
  node options 0 (not so with our 1.1.67, see above). We still send everything from 60000. Metrics and metadata are asked for both ways (broadcast, and
  unicast as the spec says); grid and waveforms one way, the other way after a request without any answer.
- **Waveform bytes:** colour first, then level.
- **Login:** beat grid, big waveform, cues and artwork need the TCNASDP login. It takes a secret that TC Supply gives
  to licensed partners; we don't have one and don't take one from other products. Ask: dev@eiglive.com. Whether the
  small waveform needs it is not stated.
- **Bridge on the same PC:** some metrics fields may be 0. Time packets may have current time, total time and beat
  marker at 0 (its author has not checked that again). If so, there is no playhead from them.
- Metadata: track ID and key are always 0; the status packet has the track ID.

`tools/tcnet-probe.mjs` shows what the Bridge at hand answers to which way of asking (no players needed).

## Open points (to check against a real Bridge)

1. **BPM unit**: the spec gives "0.01~999.99" for a u32 without saying how it is encoded; read as hundredths.
   The adapter logs the first raw value.
2. **Waveform byte order**: "odd bytes are levels, even bytes colours"; read as colour first (counting from 0, see
   above).
3. **UTF-16 byte order** in the metadata: not stated; little endian is assumed, big endian is detected.
4. **Packet numbers**: 0- or 1-based is not stated (the beat grid offset formula suggests 0); the adapter only
   sorts and joins them, so either works.
5. **Authentication**: node option 1 means "authentication for extended communication needed"; the procedure is
   not in the public spec ("full documentation upon request", dev@eiglive.com). If the Bridge sets it, data
   requests may be refused; the adapter logs a warning and the error codes it gets back. Time packets are
   broadcast and need nothing.
6. **Big waveform resolution**: not stated; derived as track length / number of bars.
7. Whether the Bridge answers requests from nodes it has not seen for long, and whether it sends metrics and
   metadata on its own.
8. **Track ID**: the spec only says "usually the database ID number". Most likely the rekordbox export database
   of the media the track was loaded from (USB/SD), so the same on every player reading that media but different on
   another stick or after a new export (Deep Symmetry's Pro DJ Link findings; not checked). Open: whether the Bridge
   passes it through unchanged, what it sends for rekordbox Link Export and streaming, and whether anything tells
   which media a track came from. Until then the ID is a short-term key, not a song's identity (M33 matching).
9. **Crossfader and channel faders**: the mixer data packet (data type 150) and the on-air byte per layer in the
   time packet; whether the Bridge fills them depends on a DJM linked to it. The spec's mixer packet (270 bytes,
   unicast when it changes): mixer name 29 (16), crossfader 99, channel n (1..6?) from 125 + 24(n−1): source select
   +0, audio level +1, fader level +2, … crossfader assign +13 (all 0..255). What the assign values mean is not
   stated. The adapter uses only the on-air byte so far (M32); the mixer packet is not parsed yet.

## This PC: ports 60000..60002 are reserved

On the development PC Windows reserves the UDP range 59950..60049 (`netsh int ipv4 show excludedportrange
protocol=udp`), so nothing can bind 60000..60002: not the adapter, and not a Bridge or Resolume's TCNet input on
the same machine either. These ranges usually come from Hyper-V / WSL / Docker (WinNAT) and can change after a
restart of the WinNAT service. For tests, `TCNET_PORT_BASE=61000` moves the three broadcast ports (adapter and test
sender alike); real devices always use 60000..60002.

## Test sender

`tools/deck-view/sources/tcnet/simulate.mjs` plays the master: two synthetic decks, or (`--from
http://127.0.0.1:8097`) whatever a running deck view shows, e.g. the GO+ over StageLinQ. It sends by unicast only,
and only to nodes named DECKVIEW, so other TCNet receivers on the network see nothing of it. It shares the packet
code with the adapter, so it checks the plumbing, not our reading of the spec.
