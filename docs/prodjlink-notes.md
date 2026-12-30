# Pro DJ Link notes (beat grid and waveforms from Pioneer players)

The PRO DJ LINK Bridge sends TCNet (`docs/tcnet-notes.md`), but it never answers the requests for beat grids and
waveforms (data types 8, 16, 32): no data, no error, on every layer (checked 2026-12-29 with Bridge 1.1.67). It sets
the TCNet option "needs authentication", and that procedure is not public. Metadata and metrics are answered.

So the app reads the analysis from the players' own media instead, over Pro DJ Link, read-only: the module
`crates/deck-link/src/prolink/`. It runs next to TCNet (track IDs, positions and titles still come from TCNet).

Sources: Deep Symmetry, "DJ Link Ecosystem Analysis" (https://djl-analysis.deepsymmetry.org/djl-analysis/), pages
*startup*, *vcdj* and *track_metadata*; the layout of `export.pdb` and the ANLZ files as read by Deep Symmetry's
crate-digger (https://github.com/Deep-Symmetry/crate-digger). Everything below was checked against the user's
players on 2026-12-29 (CDJ-3000X ×3, CDJ-3000, DJM-V10, Bridge on the Resolume PC).

## What the players do

- **Keep-alives** (UDP 50000, broadcast, type 0x06, 54 bytes, about every 1.5–2 s): `Qspt1WmJOL`, type at 0x0a,
  name 0x0c (20 bytes), number 0x24, MAC 0x26, IP 0x2c, kind 0x34 (1 player, 2/3 mixer). Listening on 50000 works
  beside the Bridge (SO_REUSEADDR). The Bridge shows up as `TCS-SHOWKONTROL`, device 213/215.
- **dbserver** (TCP 12523 "RemoteDBServer" query): the CDJ-3000X answers port 0xFFFF (none), also while we are
  announced. Not used.
- **File server**: ONC RPC over UDP, portmapper 111, MOUNT v1 and NFS v2 (port 2049). Path names are UTF-16LE.
  Exports `/C/` (USB) and `/B/` (SD). **MOUNT answers 13 (access denied) until we announce ourselves** with
  keep-alives; after about 2 s it works. An empty slot answers 13 too.
- Announcing did not show anything on the players (checked by the user: CDJ-3000X with player numbers 2, 3 and 6).

## What the app does

1. Listens on 50000 and keeps a list of players (number, IP).
2. When a deck gets a new track: sends keep-alives as **player 6** (default; the setting `prolink_player` picks 1..6) every
   1.5 s, waits 2.5 s, and stays announced for a minute after the last fetch. The keep-alive copies the layout the
   CDJ-3000X sends (0x21 = 3, 0x34 = 1, 0x35 = 0xe4): the docs warn that players 5 and 6 on a CDJ-3000 network need
   the CDJ-3000 variant, or real players on those numbers can drop off. A conflict packet (0x08) for 6 is logged.
3. Reads `/PIONEER/rekordbox/export.pdb` from each player's USB and SD (kept 10 minutes; read again if a track is
   missing from a copy older than 20 s), the deck's own player first. Looks up the TCNet track ID; the title from
   TCNet must match too, because rekordbox IDs are per media (a deck can play a track from another player's USB).
4. Reads `ANLZ0000.DAT`, `.EXT` and `.2EX` beside the track's analyze path.

## Files

- **export.pdb** (little endian): page length at 4, table count at 8, tables from 0x1c (16 bytes: type, empty
  candidate, first page, last page). Tracks table type 0. Page header 0x28 bytes: type at 8, next page at 0x0c, row
  counts at 0x18 (small) and 0x22 (large; 0x1fff = use small), flags 0x1b (0x40 = index page). Rows from the end of
  the page in groups of 16: presence bitmap at end − 4, offsets (from 0x28) at end − 6 − 2·row, group size 0x24.
  Track row: ID 0x48, duration (s) 0x54, 21 string offsets from 0x5e (analyze path = 14, title = 17). Strings:
  odd kind byte = short ASCII (length = kind >> 1, including the kind byte), 0x40 long ASCII, 0x90 long UTF-16LE
  (u16 length at +1 including the 4-byte header).
- **ANLZ** (big endian): `PMAI` header, then sections (tag, header length, section length).
  - `PQTZ` (DAT): count at 20, beats of 8 bytes: beat in bar (1–4), tempo × 100, time ms.
  - `PWAV` (DAT): blue preview, count at 12; `PWV3` (EXT): blue detail, 150 per second, count at 16. One byte:
    height low 5 bits, whiteness high 3 bits.
  - `PWV6` (2EX): 3-band preview, 1200 entries; `PWV7` (2EX): 3-band detail, 150 per second. Bytes per entry at 12
    (3), count at 16; entries **mid, high, low** (checked: the third byte follows the kicks, 30 on the beat against
    12 between beats). The app shows them as low, mid, high (the Denon order), scaled to 0..255.
  - Also there, not used yet: `PWV4`/`PWV5` (colour preview / detail), `PCOB`/`PCO2` (cues), `PSSI` (phrase
    structure), `PQT2`, `PWVC`, `PVDI`.

## Pro DJ Link direct (the source without the Bridge, 2026-12-30)

Packet layouts from the Deep Symmetry analysis (vcdj, beats, mixer pages) and Beat Link's code (PrecisePosition,
CdjStatus, MixerStatus, BeatFinder). Big-endian; device number at 0x21. Built and unit-tested on 2026-12-30 without
the venue: checked only against a simulated player on 127.0.0.1 so far.

- **CDJ status** (type 0x0a, UDP 50002, unicast to every announced device, ~200 ms; ≥ 0xcc bytes, CDJ-3000 0x200):
  source player 0x28, slot 0x29 (2 SD, 3 USB), track type 0x2a (1 rekordbox), rekordbox ID 0x2c (4), P1 play mode
  0x7b, flags 0x89 (0x40 play from 0xd4 bytes on, 0x20 master, 0x10 sync, 0x08 on air), pitch 0x8d (3, 0x100000 =
  normal), BPM × 100 0x92 (2, ffff none), beat 0xa0 (4, ffffffff none), beat in bar 0xa6.
- **Precise position** (type 0x0b, UDP 50001, CDJ-3000, 0x3c bytes, every 30 ms while a track is loaded): length
  in whole seconds 0x24 (4), playhead ms 0x28 (4), pitch 0x2c (4, signed, hundredths of a percent), effective BPM
  × 10 0x38 (4, ffffffff unknown).
- **Channels on air** (type 0x03, UDP 50001, from the DJM): channels 1–4 at 0x24..0x27; the 6-channel packet
  (0x35 bytes, DJM-V10) adds 5, 6 at 0x2d, 0x2e. Non-zero = on air.
- **Mixer status** (type 0x29, UDP 50002, 0x38 bytes): flags 0x27, 0x20 = tempo master.
- **Beat** (type 0x28, UDP 50001, 0x60 bytes): BPM × 100 0x5a, pitch 0x55 (3), beat in bar 0x5c. Parsed, not used
  yet (positions come from the precise position packets).
- The status packets did not reach us on 2026-12-29 because we only listened on 50000; they go to 50002, where
  only one program on the PC gets them (the Bridge, if it runs).
- Numbers above 6: the players send status to any announced number (Beat Link uses 7..15). Whether their file
  servers answer a 7 is to be checked (they refused us before we announced at all).

## Open points

- Live check of the direct source at the venue: status, positions, on air, a 7 as our number.

- Player 6 may be taken: "As player" in the Decks tab picks another free number (1–15).
- CDJ-3000 firmware 3.64 (2026-12-10) is said to encrypt Pro DJ Link (a Beat Link fork's issue, not confirmed);
  whether the file server still answers after it is unknown.
- Tracks streamed (Beatport/SoundCloud) or from rekordbox over Link have no media to read.
- Status packets (port 50002) did not reach us while announced; the source player and slot of a track are found by
  searching the media instead.
