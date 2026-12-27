# StageLinQ notes (M31 probe)

Observed on Uli's Denon Prime GO+ (Engine OS 5.0.4), 2026-12-21, from this PC on the same LAN. Only what was seen
on the wire is written here; anything not yet observed is marked open.

## Discovery (UDP 51337, broadcast, about once a second)

`"airD"` + token (16 bytes) + four strings + port (u16 BE). Strings are u32 BE byte length + UTF-16BE.

| Field | GO+ device | GO+ analyser | Resolume Arena |
|---|---|---|---|
| source name | `primegoplus` | `primegoplus` | `Admin` (the Windows user) |
| action | `DISCOVERER_HOWDY_` | `DISCOVERER_HOWDY_` | `DISCOVERER_HOWDY_` |
| software | `JP11` | `OfflineAnalyzer` | `Resolume Arena` |
| version | `5.0.4` | `1.0.0` | `7.29.0` |
| port | 43425 | 44119 | own |

Leaving: the same message with `DISCOVERER_EXIT_` (sent by the probe on exit; not yet seen from the device).

Resolume Arena announces itself as a StageLinQ peer too.

## Directory (TCP, the announced port)

Messages, u32 BE id first:
- `0` service announcement: token (16) + string name + u16 port.
- `1` timestamp: token (16) + token (16) + u64. The device sends one every 5 s.
- `2` services request: token (16). The device sends one right after connecting.

**Handshake that works** (copied from Resolume, captured with `pktmon` on 2026-12-21):
1. Our token must look like Resolume's: `00000000-0000-4000-8000-0000xxxxxxxx`. Random tokens (also random v4
   UUIDs) were ignored: the device connected but never listed its services. Exactly which bits it checks is open.
2. The device sends `2` (request) right after the connection opens.
3. We answer with our own services, **one message per TCP packet** (Nagle off, ~30 ms apart), like Resolume:
   `0` StateMap, FileTransfer, BeatInfo, TimeSynchronization (idle listeners; the device opens them), then `0`
   `DirectoryService` with our local port, then our `2` request. With the right token the device lists its
   services at once.
4. Echo its timestamps (`1`) with our token, its token and its value, at most once a second. Echoing every
   message can start an endless ping-pong with the device (seen after about 3 h: one CPU core at 100 %).

The device also connects to the directory port we announce over UDP and asks for our services there; we answer
with the same list. Port numbers change when the device restarts: always take them from discovery.

Services seen:
- device (`JP11`): `StateMap`, `Broadcast`, `TimeSynchronization`, `BeatInfo`, `FileTransfer`
- analyser (`OfflineAnalyzer`): `FileTransfer` (with no sources)

## Service connections

The first message on a new service connection: u32 0 + our token + string service name + u16 0. After that, every
message is framed with a u32 BE length.

### StateMap

- Subscribe: `"smaa"` + u32 `0x7d2` + string path + u32 0.
- Value: `"smaa"` + u32 `0` + string path + string JSON.

Values seen (deck 1 playing a Beatport LINK stream, deck 2 empty):

| Path | Example |
|---|---|
| `/Engine/DeckN/Play`, `/PlayState` | `{"state":true,"type":1}` |
| `/Engine/DeckN/CurrentBPM`, `/Track/CurrentBPM` | `{"type":0,"value":123.446}` |
| `/Engine/DeckN/Track/SongName` | `{"string":"…","type":8}` |
| `/Engine/DeckN/Track/ArtistName` | `{"string":"…","type":8}` |
| `/Engine/DeckN/Track/TrackName`, `/TrackUri` | `streaming://Beatport%20LINK/Track/<id>` |
| `/Engine/DeckN/Track/TrackNetworkPath` | `net://<device uuid>/(Unknown)` |

**Local files** (probe 2026-12-23, GO+ JP11 5.0.4, WAVs on the SD card): `TrackUri` is `""`; `TrackName` is the path on
the player, `/media/9C33-6BBD/Five Seven - Move.wav` (volume ID, then the path on the card); `TrackNetworkPath` is
`net://<device uuid>/NO NAME (SD)/Five Seven - Move.wav` (volume label). For untagged files `SongName` is the file
name with extension and `ArtistName` is `""`. The adapter takes `TrackUri`, else `TrackName`, as the deck's track
key; the Engine Library lookup by file name then finds the overview and the grid.

| `/Engine/DeckN/Track/TrackLength` | `{"type":10,"value":16978544}` (samples) |
| `/Engine/DeckN/Track/SampleRate` | `{"type":14,"value":44100}` |
| `/Engine/DeckN/Track/SongLoaded`, `/TrackData` | bool |
| `/Engine/DeckN/ExternalMixerVolume` | 0 |
| `/Engine/DeckCount` | 2 |
| `/Mixer/CH1faderPosition`, `/CH2…`, `/CrossfaderPosition` | 0..1 |
| `/Client/Preferences/Player` | `"1"` |
| `/Client/DeckN/DeckIsMaster` | not seen yet; path from the `stagelinq` npm library, subscribed since 0.6.1 |

Pushed on change (checked 2026-12-23 on the GO+, Rust adapter): `PlayState`, and the mixer values while a fader
moves (many steps per second, 0..1 with two decimals or more). `CH1faderPosition` moved with the left channel
fader (deck 1), `CH2…` with the right one (deck 2); 0 = closed, 1 = fully open. `CrossfaderPosition`: 0 = fully
left, 1 = fully right, ~0.5 in the middle. No crossfader assignment values seen (none subscribed; whether the GO+
has assign switches at all is open).

### BeatInfo

Start: one framed message of 4 zero bytes. Then about 30 messages a second, each 16 + 32 × decks bytes:
u32 `2`, u64 clock (nanoseconds), u32 deck count, per deck f64 beat, f64 total beats, f64 BPM (live, with
pitch), then per deck f64 play position in samples (track time, at the track's sample rate). The beat is the
same as the one computed from the library beat grid at that position (checked: difference 0.000 beats).

### FileTransfer

Messages: `"fltx"` + u32 request number + u32 id + payload. The device answers under the request number it
was asked with. Resolume uses a new number per request (0x64, 0x65, …) and closes each with id `0x7d3` (no
payload) under that number; without the close the device does not serve the same file a second time (seen:
no answer to the second `0x7d4` for `m.db`). Resolume also sends id `8` with its name (string) once.
- On connect the device sends id `8` (payload `00000002 0031`) and id `0x7d2` (u32 0).
- Sources request: id `0x7d2` + u32 0. Answer: id `3` + u32 count + strings + 3 bytes (`010101`), then id `2`
  (`01 00000000 7fffffffffffffff`). Device: 1 source, `NO NAME (SD)`. Analyser: 0 sources.
- Directory listing: id `0x7d2` + string path + u32 0. Answer: id `3` + u32 count + strings + 3 bytes (the
  last byte seems to say files vs folders: `m.db …` came with `000100`, folders with `010101`/`010100`).
- Stat: id `0x7d1` + string path. Answer: id `1`, 65 bytes; the file size is in it (not decoded further).
- Read a file: id `0x7d4` + string path + u32 0. Answer: id `4` + u64 size + u32 transfer id. Then
  id `0x7d5` + u32 0 + u32 transfer id + u64 first chunk + u64 last chunk (chunks of 64 KiB). Answers: id `5` +
  u64 offset + u32 length + data, one message per chunk. Open: whether a "done" message is expected afterwards.
- Paths are `/<source>/…`, e.g. `/NO NAME (SD)/Engine Library/Database2/m.db`. (From Git Bash, set
  `MSYS_NO_PATHCONV=1` or it rewrites them into Windows paths.)

Card layout: `Engine Library/{Artwork, Database2}`; `Database2` has `m.db` (622 KB), `sm.db`, `stm.db`, `hm.db`
(each with a `-journal`) and `OverviewData/<uuid>/<n>.rgb`.

## Library and waveforms

`m.db` is SQLite (Engine schema 3.0); `Information.uuid` is the library id (`ad2327d1-…`), which is also the
folder name under `OverviewData`. Tables: Information, AlbumArt, Pack, Track, PerformanceData, Playlist,
PlaylistEntity, PreparelistEntity, Smartlist. `Track` has id, title, artist, length (s), bpmAnalyzed, path,
streamingSource, uri (`streaming://Beatport%20LINK/Track/<id>`, the same as the StateMap `TrackUri`), isAnalyzed …
`PerformanceData` has trackData, overviewWaveFormData, beatData, quickCues, loops.

**Beat grid** (`PerformanceData.beatData`, `qCompress`ed): f64 BE sample rate, f64 BE length in samples, u8
(beat data set), then two grids (default, adjusted), each u64 BE marker count + markers of 24 bytes: f64 LE sample
position, i64 LE beat number, i32 LE beats to the next marker, i32 LE unknown; then 9 more bytes (unknown).
Constant tempo between markers. Seen: two markers per track (beat −4 shortly before the start, the last beat
at the end), i.e. one tempo per track; default and adjusted grid identical. The tempo from the markers equals
`Track.bpmAnalyzed`; the live deck BPM differs by the pitch. Not decoded yet: quickCues, loops, trackData.

Streaming tracks are in the library and analysed: on Uli's card all 99 tracks are Beatport LINK, 97 analysed, and
cached audio sits under `data/downloads/Beatport LINK/<hash>.mp4` (relative path; not readable over FileTransfer
yet).

**Overview waveform** `OverviewData/<library uuid>/<track id>.rgb`: Qt `qCompress` (u32 BE uncompressed size +
zlib). Unpacked: u64 entry count (1024), u64 (1024 again), f64 samples per entry (13018.67 for a 302 s track at
44.1 kHz: 1024 × that = the track length), then 1024 × 3 bytes (low, mid, high; interleaved), then 3 bytes:
not the per-band maxima (the data goes up to ~1.5× higher; meaning unknown). Rendering it with bass red, mids green, highs blue shows the track structure clearly.
Open: whether the bands are exactly that (the order low/mid/high is a guess from how the pictures look), and the
high-resolution waveform (not seen as a file; maybe computed on the fly).

So a live "track playing" message (`TrackUri`) can be matched to `Track.uri` and its overview drawn, without any
audio on this PC.
