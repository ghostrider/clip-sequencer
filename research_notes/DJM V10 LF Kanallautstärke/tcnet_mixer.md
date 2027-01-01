# DJM channel fader levels via TCNet (PRO DJ LINK Bridge, ShowKontrol) and other software bridges

Research date: 2026-12-31. Primary sources: TCNet Link Specification V3.5.1B (PDF, read in full for the mixer part),
PRO DJ LINK Bridge instruction manual (EN PDF), Resolume support article, Pioneer DJM-V10 product page, and the
MIT-licensed source of SuperTimecodeConverter (STC), which implements the DJM side natively from packet captures of the
real Bridge. Local copies of the PDFs and the STC header were extracted to the session scratchpad only.

## 1. Does the TCNet "Mixer Data" packet (type 150) carry real channel fader positions, and what is its layout?

### Takeaway
Yes. TCNet data packet type 150 ("Mixer Data", added in TCNet 3.4.1, extended in 3.4.2) has a 270-byte layout with
6 channel strips, 24 bytes per strip. The channel fader byte is at **127 + 24·(n−1)** (127, 151, 175, 199, 223, 247),
crossfader at **99**, crossfader assign at **138 + 24·(n−1)**, and there is also a per-channel **Audio Level** (126 + 24·(n−1)),
plus trim, compressor, 4-band EQ, filter/colour, send and CUE A/B. The field set (compressor, 4-band EQ, send FX, multi
isolator, Send Return 3) matches the DJM-V10 family. TCNet is a *Bridge → consumer* protocol, though: these bytes are only
filled if something on the TCNet side (Bridge/ShowKontrol) is getting the data from the DJM.

### Cited Findings
- Spec metadata: "Functionality: Updates Metrics Data for Layer; Type: Unicast; Port: UDP(Target-Node-Port); Size: 270;
  Behavior: Unicast when cache changes." TOC lists it as "200 - TCNet Data Packet - Mixer Data (Unicast to all slaves) (Type 150)". —
  [TCNet Link Specification V3.5.1B, 02/03/2022, pp. 23–28](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- Change log: "12/03/19 Revision 3.4.1 Added Mixer Data Packet (Type 150)"; "06/22/20 Revision 3.4.2 Added Extended Data to Mixer
  Data Packet (Type 150)"; "11/11/19 Revision 3.3.3 Added Fader values to On Air bytes in Time Packets". — [TCNet spec V3.5.1B](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- Header (bytes 0–23, little endian): Node ID 0 (2), Proto major 2, minor 3, "TCN" 4–6, Message Type 7 = 200, Node Name 8 (8),
  SEQ 16, Node Type 17, Node Options 18 (2), Timestamp µs 20 (4). — [TCNet spec V3.5.1B](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- Mixer Data body (byte offset, all 1 byte unless noted, values 0–255 unless noted) — [TCNet spec V3.5.1B, pp. 24–27](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf):
  - 24 Data Type = 150; 25 Mixer ID ("Standard = 0"); 26 Mixer Type ("Standard = 0, Extended = 2"); 27–28 reserved; 29 Mixer Name (16, ASCII); 45 reserved (12); 57 reserved (2, "for Mic 1-2 level")
  - 59 Mic EQ Hi; 60 Mic EQ Low; **61 Master Audio Level**; **62 Master Fader Level**; 63 reserved (4); 67 Link Cue A; 68 Link Cue B; 69 Master Filter; 71 Master CUE A; 72 Master CUE B
  - 74 Master Isolator on/off; 75/76/77 Isolator Hi/Mid/Low; 79 Filter HPF; 80 Filter LPF; 81 Filter Resonance
  - 84 Send FX Effect; 85/86 Send FX Ext 1/2; 87 Send FX Master Mix; 88 Size/Feedback; 89 Time; 90 HPF; 91 Level; 92 Send Return 3 Source Select; 93 SR3 Type; 94 SR3 on/off; 95 SR3 Level
  - **97 Channel Fader Curve (0–2); 98 Cross Fader Curve (0–2); 99 Cross Fader (0–255)**
  - 100 BeatFX on/off; 101 Level/Depth; 102 Channel Select; 103 Select; 104–106 Freq Hi/Mid/Low; 107 Headphones Pre EQ; 108 HP A Level; 109 HP A Mix; 110 HP B Level; 111 HP B Mix; 112 Booth Level; 113/114 Booth EQ Hi/Low; 115 reserved (10)
  - Channel 1 block at 125: **125 Source Select, 126 Audio Level, 127 Fader Level**, 128 Trim, 129 Comp, 130 EQ Hi, 131 EQ Hi Mid, 132 EQ Low Mid, 133 EQ Low, 134 Filter/Color, 135 Send, 136 CUE A, 137 CUE B, **138 Crossfader Assign**, 139 reserved (10)
  - Channel n block starts at 125 + 24·(n−1): 125, 149, 173, 197, 221, 245. Fader bytes therefore 127, 151, 175, 199, 223, 247; audio level 126, 150, 174, 198, 222, 246; XF assign 138, 162, 186, 210, 234, 258. Last reserved block 259 (10) → ends at 268.
- Details page: "Channel Audio Level: Value of Channel Level"; "Channel Fader Level: Value of Channel Fader"; "Cross Fader: Value of Cross Fader";
  "Channel Crossfader Assign: (0=THRU, 1=A, 2=B)"; "Channel Source Select: (0=USBA, 1=USBB, 2=DIGITAL, 3=LINE 4=PHONO, 5=INT, 6=RTN1, 7=RTN2, 8=RTN3, 9=RTN_ALL)";
  "Channel Fader Curve (1,2,3)" (table says 0–2: inconsistency in the spec); "If you are not sure what mixer type to implement, use type 0." — [TCNet spec V3.5.1B, p. 28](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- Spec typos exist: Channel 3 Audio Level has no value range; "Channel 6 Trim Level … Channel 4 Trim Level" description; Send Return 3 Level listed as 0–1. — [TCNet spec V3.5.1B](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- A third-party .NET implementation notes that the Mixer packet is sent at 270 bytes although the fields end one byte earlier, and that the spec's tables contain offset typos elsewhere (Time packet). — [WebSearch summary of evanminton/TCNet-dotnet (repo page 404 when fetched)](https://github.com/evanminton/TCNet-dotnet)
- The TCNet **Time packet** (type 254, broadcast on port 60001) also carries per-layer "OnAir" bytes at 154–161 (layers 1–4, A, B, M, C):
  "Layer OnAir State, Fader Position (0-255) (Example: 0=Not on Air, >=1 =On Air)". — [TCNet spec V3.5.1B](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- Delivery rules: "only a Master or Repeater can send data and … a Slave or Repeater only can request data"; nodes opt in with Opt-IN packets (broadcast UDP 60000, every 1000 ms) that carry a listener port 65023–65535 for unicast; node option flag "1 – NEED AUTHENTICATION (Authentication for extended communication needed)". — [TCNet spec V3.5.1B, pp. 2–4](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)

### Inferences
- The field set (per-channel compressor, 4-band EQ, send, Send Return 3, Master Mix, isolator) is DJM-V10-shaped; the DJM-V10-LF has the same
  controls, so the same bytes should apply.
- Because Mixer Data is "unicast to all slaves" and "when cache changes", a consumer must opt in as a TCNet slave with a listener port to get it;
  a passive sniffer on 60000/60001 will only see the Time packet's OnAir bytes (which are fader-derived, 0–255, but per *layer/player*, not per mixer channel).
- The Time packet's OnAir byte is probably what the clip sequencer's `on_air: BTreeMap<u8, f64>` in `crates/deck-link/src/model.rs` already models ("TCNet's on-air value").

### Gaps
- The spec does not say which Bridge version first emitted type 150, nor whether type 150 needs the "NEED AUTHENTICATION" licence handshake (the authentication procedure is "Full documentation upon request", dev@eiglive.com).
- No capture of a real Bridge emitting type 150 was found.

## 2. What does it take for the Bridge (or ShowKontrol) to get DJM fader data, and how does it obtain it?

### Takeaway
The DJM-V10/-V10-LF sends its full mixer state over the **Pro DJ Link LAN** (not USB) as a unicast packet **type 0x39** (248 bytes) — but only
to a device that announces itself as the PRO DJ LINK Bridge / ShowKontrol. VU meters come as type **0x58** after a 0x57 subscribe. Pioneer
officially lists DJM-V10 and DJM-V10-LF as Bridge-supported devices and markets the V10's "extended PRO DJ LINK ShowKontrol protocol" for
fader and knob positions. Official docs also warn that some information types need a licence on the receiving application.

### Cited Findings
- Bridge manual FAQ: "PRO DJ LINK Bridge connects via PRO DJ LINK to Pioneer DJ CDJ-3000, DJM-V10, DJM-V10-LF, CDJ-2000NXS2, DJM-900NXS2, CDJ-TOUR1
  and DJM-TOUR1 devices. Via TCNet it connects to any TCNet enabled applications or devices. For some information types, there is an extra license
  needed by connecting application." — [PRO DJ LINK Bridge Instruction Manual (EN)](https://assets.pioneerdjhub.com/PRO_DJ_LINK_Bridge_Instruction_Manual_EN.pdf)
- Bridge manual: "I am using ShowKontrol. Do I need PRO DJ LINK Bridge? No. ShowKontrol has the same features built in as PRO DJ LINK Bridge." Troubleshooting:
  "PRO DJ LINK Bridge doesn't send any information to my application/device → Make sure that your device or application is licensed to use the PRO DJ LINK information."
  Requires a switching hub for PRO DJ LINK; a second hub/interface for TCNet when the consumer is on another machine; UDP 50000, 50002 must be free. — [Bridge manual (EN)](https://assets.pioneerdjhub.com/PRO_DJ_LINK_Bridge_Instruction_Manual_EN.pdf)
- The manual has no settings for mixer data; menus are only PRO DJ LINK, TCNET (interface, node mode AUTO/SERVER/CLIENT, node name) and UTILITY. — [Bridge manual (EN)](https://assets.pioneerdjhub.com/PRO_DJ_LINK_Bridge_Instruction_Manual_EN.pdf)
- Pioneer: the DJM-V10 "supports the extended PRO DJ LINK ShowKontrol protocol", letting "DJs, technical producers, LJs, and VJs … use all the key information from the DJM-V10,
  such as fader and knob positions", and some settings can be configured remotely via ShowKontrol. — [Pioneer DJ DJM-V10 product page](https://www.pioneerdj.com/en/product/dj-mixers/djm-v10/)
- Contradiction: Arcane Wizards says the Bridge is a lite ShowKontrol without "Beat Grid, Mixer, Cue, and Waveform information", while listing "Mixer information (fader, EQ, crossfader positions, etc...)" as a TCNet capability. — [Arcane Wizards TCNet KB](https://arcanewizards.com/docs/knowledge-base/protocols/tcnet); this conflicts with the Bridge manual's "same features" statement and with STC's captures of a real Bridge receiving 0x39 (below). The Arcane statement may mean the Bridge does not *forward* everything to TCNet, or it may be outdated.
- STC (MIT, 2026): it "announces itself as that bridge … not as a virtual CDJ, and receives player state, beat, position and mixer data directly from the devices"; this "is what unlocks the DJM mixer data that a plain Virtual CDJ cannot see". Supports "Real-time mixer data from DJM-900NXS2, DJM-A9, and DJM-V10" (V10: 123 parameters incl. channels 5–6), per-channel peak metering (15 segments) and on-air. — [SuperTimecodeConverter README](https://github.com/fiverecords/SuperTimecodeConverter)
- STC source `ProDJLinkInput.h`, modelled "on captures of the official bridge" — [ProDJLinkInput.h](https://github.com/fiverecords/SuperTimecodeConverter/blob/main/ProDJLinkInput.h):
  - **Mechanism:** a 54-byte broadcast keepalive on UDP 50000 with bridge identity → "the DJM registers the bridge and unicasts its mixer status (0x39)". "0x57 subscribe to each DJM (port 50001) -> the DJM sends its VU meters (0x58); the 0x39 comes with the keepalive identity alone." In a capture of the real Bridge, "first 0x39 arrives 96ms after the bridge's first keepalive, BEFORE its first 0x57; first 0x58 arrives 10ms after the first 0x57". The real Bridge re-sends 0x57 every 1.0 s from UDP source port 50006.
  - **54 B keepalive bytes (as STC sends it):** magic "Qspt1WmJOL" at 0; [0x0a]=0x06; name "TCS-SHOWKONTROL" at 0x0c; [0x20]=0x01, [0x21]=0x01, [0x23]=0x36; [0x24]=device number; [0x25]=0; MAC at 0x26 (6); IP at 0x2c (4); [0x30]=identity/count byte; [0x34]=0x05; [0x35]=0x20. Broadcast only; "The real Pioneer Bridge only broadcasts keepalives -- it never sends unicast copies to the DJM."
  - **Identity bytes:** three real-Bridge captures showed (0x24, 0x30) = (0xF9, 0x04), (0xC0, 0x03), (0xE4, 0x05). On a DJM-A9 + 3×CDJ-3000 rig only E4/05 unlocked the mixer; the DJM "judges the FIRST keepalive it sees and does not re-evaluate", so after a refused announcement a mixer power-cycle may be needed. Their model: 0x30 must be ≥ the network's high-water mark of that byte (≈ device count incl. the bridge). Labelled a hypothesis by the author.
  - **0x57 subscribe (40 B, to DJM UDP 50001):** magic; [10]=0x57; "TCS-SHOWKONTROL" at 11; [31]=0x01; [33]=0x98 (other values got no reply from a DJM-A9); [34..35]=0x0004; [36]=0x01.
  - **0x39 mixer packet (248 B, unicast; handled on 50001 and 50002), "confirmed from DJM-900NXS2, DJM-A9, and DJM-V10 packet captures":** per-channel 24-byte blocks at 0x024, 0x03c, 0x054, 0x06c, 0x084, 0x09c (CH5/6 V10 only); within a block: +0 input source, +1 trim, +2 comp, +3 EQ hi, +4 EQ (hi-)mid, +5 EQ low-mid, +6 EQ low, +7 colour/filter, +8 send, +9 CUE, +10 CUE B, **+11 channel fader (0=closed, 255=open)**, **+12 XF assign (0=THRU,1=A,2=B)**. Channel fader absolute offsets: **0x02F, 0x047, 0x05F, 0x077, 0x08F, 0x0A7**. Globals: **0x0b4 crossfader (0=A, 255=B)**, 0x0b5 fader curve, 0x0b6 XF curve, **0x0b7 master fader**, 0x0bf booth, 0x0e3/0x0e4 HP A mix/level, etc. V10 packets are also 248 bytes.
  - **0x58 VU packet (≥524 B, port 50001):** 15 big-endian u16 segments per strip (0 = silence, 32767 = clip), stride 0x3c; CH1–4 at 0x02c, 0x068, 0x0a4, 0x0e0; Master L/R 0x11c, 0x158; V10 CH5/CH6 at 0x194, 0x1d0.
  - Mixer status 0x29 (port 50002) has "NO per-channel on-air flags"; per-channel on-air comes from the 0x03 broadcast on 50001.
  - STC selects 6 channels when the DJM's model name contains "V10" (would also match "DJM-V10-LF").
  - Known issue: DJMs "may fail to deliver mixer fader data on the first connection" after power-on (README, macOS subscribe race).

### Inferences
- The fader data path is LAN-only (Pro DJ Link), triggered by a Bridge/ShowKontrol identity; nothing in the sources suggests USB is needed.
- The project's `deck-link` "Pro DJ Link direct" mode already reads 0x03 on-air (`crates/deck-link/src/prolink/packets.rs`) but no 0x39/0x58. Reading 0x39 would require the app to send the 54-byte bridge-style keepalive ("TCS-SHOWKONTROL"), which means impersonating Pioneer's Bridge on the network. Risks: conflict with a real Bridge/ShowKontrol on the same network, licensing/ToS questions (Pioneer says some information types need a licence), and firmware-dependent acceptance (identity bytes are reverse-engineered, not documented).
- The less invasive route: run the official Bridge and consume TCNet type 150 as a licensed or unlicensed TCNet node. Whether an unlicensed node gets type 150 is unconfirmed (see Gaps).
- A passive packet recording while moving the faders will not show 0x39 unless a Bridge/ShowKontrol (or bridge-identity node) is on the network, because the DJM only unicasts it to the registered bridge. With the real Bridge running, a capture on the PC running it (or a mirrored switch port) should show 0x39 to the Bridge's IP.

### Gaps
- No official Pioneer/AlphaTheta document of packet 0x39/0x57/0x58; everything at byte level comes from STC's reverse engineering (one author, labelled hypotheses for identity bytes).
- Not verified whether the Bridge forwards fader data into TCNet type 150 for every consumer, or only for licensed/authenticated ones.
- The minimum Bridge version for V10 mixer data was not found (the fetched manual is ver. 1.x, ©2021; the Bridge download page was not fetchable).
- DJM-V10-LF specifically: Resolume and the Bridge manual list it as supported; STC lists only "DJM-V10" (its name matcher would include -LF). No capture from a V10-LF was found.
- USB-MIDI alternative (does the DJM-V10 send channel-fader MIDI CCs over USB when MIDI is on?) was not covered here.

## 3. Other software routes: Resolume, ShowKontrol, SoundSwitch, rekordbox Lighting

### Takeaway
Resolume Arena's Pioneer/TCNet integration uses fader state (via Bridge or ShowKontrol) only to link layer visibility to the fader of the
player's mixer channel ("Link to fader"). It supports DJM-V10, DJM-V10-LF and DJM-900NXS2. No public source found shows Resolume exposing per-channel
fader *levels* as a parameter. STC is an open-source route that turns DJM fader data into OSC/MIDI/DMX. No reliable sources found for
SoundSwitch or rekordbox Lighting exposing fader levels.

### Cited Findings
- Resolume: Pioneer sync is Arena-only and needs "Pro DJ Link Bridge application" or ShowKontrol; supported models include DJM-V10, DJM-V10-LF, DJM-900NXS2;
  the toolbar "Shows the state of the fader on the mixer currently assigned to the player"; the Fader option "links or unlinks the video layer to the
  fader on the mixer" so video stays hidden until the audio is audible; enable "Pioneer DJ TCnet" via the View menu; run the Bridge on the same machine. — [Resolume support: Sync to Pioneer DJ players](https://resolume.com/support/en/sync-to-pioneer-dj-players)
- Resolume forum users reported, with a DJM-900NXS2 via Bridge, that the track name and time came through but "the mixer fader" did not; one reply blamed the Bridge on Windows 11. Unresolved. — [Resolume forum thread (via search snippet; page returned 403)](https://www.resolume.com/forum/viewtopic.php?p=88444)
- TCNet application codes registry includes "0ABC Resolume Software". — [TCNet spec V3.5.1B](https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf)
- STC's Mixer Map routes "DJM fader data to OSC, MIDI, or DMX". — [SuperTimecodeConverter README](https://github.com/fiverecords/SuperTimecodeConverter)
- A 2016 vvvv module note says DJM packets of length 82 carry, at bytes 78–81, whether the volume fader is > 0, and that the NIC must be in promiscuous mode (third-party, old, on/off only). — [vvvv Pioneer PRO DJ LINK module (search snippet)](https://beta.vvvv.org/contributions/modules/pioneer-pro-dj-link-rekordbox-only/index.html)
- CDJ_DJM_Emulator (GitHub) emulates a DJM providing "on-air, channel faders and fader start" for ShowKontrol and rekordbox consumers, but says ShowKontrol and the Bridge have not been tested against it. — [OllieCross/CDJ_DJM_Emulator (search snippet)](https://github.com/OllieCross/CDJ_DJM_Emulator)

### Inferences
- In Resolume, the fader appears as a gate (visible/hidden) tied to a layer; continuous per-channel levels come only via ShowKontrol mapping or a custom TCNet consumer reading type 150.
- For this project the cheapest experiment is to run the official Bridge on the PC and log TCNet traffic (Opt-IN on 60000, Time on 60001 with OnAir bytes 154–161) while moving the faders. If the OnAir bytes follow the fader continuously (0–255), that already gives per-deck fader levels without type 150.

### Gaps
- No primary documentation found for ShowKontrol's mixer-data features (showkontrol.com not fetched), SoundSwitch or rekordbox Lighting regarding fader levels.
- Resolume forum pages returned HTTP 403; only search snippets were available.
