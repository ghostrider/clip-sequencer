# Pro DJ Link: does a DJM (V10 / V10-LF, 900NXS2, A9) send channel fader levels, and how can third-party software get them?

Research date: 2026-12-31. Offsets are hex unless marked "dec". The common header for all packets below is the 10-byte magic `51 73 70 74 31 57 6d 4a 4f 4c` ("Qspt1WmJOL") at 0x00-0x09, type byte at 0x0a, device name at 0x0b-0x1e (port 50001/50002 packets) or 0x0c-0x1f (port 50000 keep-alives).

## Q1: What do the documented "public" DJM packets (0x29 mixer status, 0x03 channels on air, fader start) contain? Any fader levels?

### Takeaway
No. The packets that any virtual CDJ receives (0x29 mixer status on 50002, 0x03 channels-on-air broadcast on 50001) carry only tempo/master data and one on/off flag per channel. Neither has fader position, level, crossfader or EQ. The on-air flag is the mixer's combined result of fader, crossfader, trim, input switch and master level.

### Cited Findings
- **0x29 Mixer Status (port 50002):** 38 bytes per the dysentery prose (beat-link requires at least 0x38 = 56 bytes; STC's notes also say 56 bytes). Fields: subtype at 0x20 (`00`, or `01` from rekordbox where 0x22-0x23 is the whole-packet length `lenp`); device number D at 0x21 and 0x24; `lenr` at 0x22-0x23; flags F at 0x27 (`f0` = tempo master, `d0` = not); pitch at 0x28-0x2b (always +0%); a second pitch-like field at 0x30-0x33; BPM at 0x2e-0x2f (x100, valid only with a rekordbox-analysed track playing); master handoff at 0x36; beat-within-bar at 0x37 (not synced, not useful). Nothing about faders. — [dysentery vcdj (Mixer Status Packets)](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html); [beat-link MixerStatus.java](https://github.com/Deep-Symmetry/beat-link/blob/main/src/main/java/org/deepsymmetry/beatlink/MixerStatus.java)
- beat-link `MixerStatus` reads only 0x20, 0x22, 0x27 (master/sync flags), 0x28 (pitch), 0x2e (BPM), 0x36 (handoff), 0x37 (beat in bar). It has no fader, level or crossfader API. — [beat-link MixerStatus.java](https://github.com/Deep-Symmetry/beat-link/blob/main/src/main/java/org/deepsymmetry/beatlink/MixerStatus.java)
- STC replayed a capture and states "There are NO per-channel on-air flags in it", so it only counts 0x29 packets. — [SuperTimecodeConverter ProDJLinkInput.h, handleDJMStatusPacket](https://github.com/fiverecords/SuperTimecodeConverter/blob/main/ProDJLinkInput.h)
- **0x03 Channels On Air (port 50001, broadcast by the DJM):** 4-channel form has subtype `00`, `lenr` = 0x0009, then `F1 F2 F3 F4` followed by five `00`. 6-channel form (DJM-V10) has subtype `03` and `lenr` = 0x0011, then `F1..F4`, five `00`, `F5 F6`, `00 30`, and five `00`. Each Fn is `00` (off air) or `01` (on air). A channel goes off air when "the cross fader, channel fader, trim, filters, or input source switch" silence it, or the master level does. — [dysentery Mixer Integration](https://djl-analysis.deepsymmetry.org/djl-analysis/mixer_integration.html)
- The dysentery page's 6-channel hex example appears to be 18 bytes long, while it states `lenr` = 0x11 (17). A tool's summary of the page flagged this; it is a possible inconsistency in the documentation. — [dysentery Mixer Integration](https://djl-analysis.deepsymmetry.org/djl-analysis/mixer_integration.html)
- **Fader Start (port 50001, subtype 00, `lenr` 0x0004, `C1..C4`):** `00` start, `01` stop and return to cue, `02` no change. This is a transport command and carries no level. The XDJ-XZ and CDJ-3000 do not support it. — [dysentery Mixer Integration](https://djl-analysis.deepsymmetry.org/djl-analysis/mixer_integration.html)
- To receive 0x29 and CDJ status at all, a device acts as a virtual CDJ: it binds UDP 50002 and broadcasts a CDJ-style keep-alive to 50000 about every 1.5 s. Devices then send status to it directly, roughly every 200 ms. — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- Third-party projects that act only as a virtual CDJ say the same. LJ-Link: "From the mixer, Pro DJ Link only tells us which channels are on air. Fader positions and EQ knobs are not transmitted by any DJM." DjManager #604 reports from a byte-change probe that faders, volume and EQ are not sent. — [LJ-Link README](https://github.com/skyplayser/LJ-Link); [DjManager issue #604](https://github.com/Radexito/DjManager/issues/604)

### Inferences
- Byte offsets for the 0x03 flags, derived from the standard 50001 header (name to 0x1e, 0x1f = `01`, subtype 0x20, D 0x21, lenr 0x22-0x23): F1-F4 at 0x24-0x27, and on the 6-channel form F5/F6 at 0x2d/0x2e. This is derived, not quoted. Check it against a capture.
- On a DJM-V10-LF (no crossfader), the on-air flag goes to 0 when a fader is closed. That makes it a 1-bit "fader > 0" signal, not a volume.

### Gaps
- No primary source says why dysentery's 0x29 length (38) differs from beat-link's minimum (56). It may depend on the model or firmware.

## Q2: Is there a richer mixer stream, and what must a device announce to get it? (Bridge / Stagehand)

### Takeaway
Yes, confirmed by two independent sources. A DJM (A9 confirmed by both; 900NXS2 and V10 per STC) unicasts a full mixer-state packet, type **0x39**, to a peer it accepts as the **PRO DJ LINK Bridge** or **Stagehand**. The packet holds per-channel fader (0-255), trim, EQ, crossfader, master and more. After a **0x57** subscribe it also streams **0x58** VU meters. A plain virtual CDJ gets neither.

### Cited Findings
- **dysentery "Stagehand" page (DJM-A9 only):** Stagehand broadcasts a 54-byte keep-alive on 50000 about every 2 s. It has `03` at 0x21, a random runtime device number at 0x24 (observed 141-211), device type `05` at 0x34 and model code `20` at 0x35. The DJM-A9 uses `31` at 0x35, the CDJ-3000 `64`. To Stagehand, the A9 sends:
  - on 50000: type `06 02` (100 B, about 0.5/s)
  - on 50001: `6a` (53 B, about 3.4/s beat heartbeat) and **`58` (584 B, about 30/s, VU stream)**
  - on 50002: **`39` (266 B, about 4/s, mixer state)** and `3b` (40 B, heartbeat)

  — [dysentery Stagehand](https://djl-analysis.deepsymmetry.org/djl-analysis/stagehand.html)
- **0x39 layout per dysentery (A9):** 4 channel blocks of 24 bytes at dec 36/60/84/108 (0x24/0x3c/0x54/0x6c). Within a block: +00 input source (hypothesis), +01 trim (`80` unity), +03 EQ HI, +04 EQ MID, +05 centre-detented unknown, +06 EQ LOW, +07 Color FX, **+0b channel fader `00` (down) to `ff` (max), linear**, +0c crossfader assign (`00` THRU, `01` A, `02` B). The crossfader is at 0xb4 (`00` full A, `ff` full B). Channel offsets were checked by single-control diffs: CH1 fader at dec 47 (0x2f) predicted CH2 at dec 71 (0x47), and the prediction matched. VU contents, input source and the master/FX region are tentative. Only the A9 was analysed; the page asks for a DJM-V10 capture. — [dysentery Stagehand](https://djl-analysis.deepsymmetry.org/djl-analysis/stagehand.html)
- **SuperTimecodeConverter (STC, MIT, C++/JUCE)** reads the same data natively. Its README says STC "announces itself on the network the way a Pioneer PRO DJ LINK Bridge does", which "is what unlocks the DJM mixer data that a plain Virtual CDJ cannot see". It lists DJM-900NXS2, DJM-A9 and DJM-V10 as tested: 58, 71 and 123 parameters, VU with 15 segments per channel, 6-channel layout on the V10. — [SuperTimecodeConverter README](https://github.com/fiverecords/SuperTimecodeConverter)
- **STC 0x39 offset map** (code comment says "confirmed from DJM-900NXS2, DJM-A9, and DJM-V10 packet captures"; V10 and 900NXS2 0x39 are **248 bytes**):
  - Per-channel blocks, stride 0x18, at CH1 0x024, CH2 0x03c, CH3 0x054, CH4 0x06c, **CH5 0x084, CH6 0x09c** (V10). Within a block: +0 input source (V10 codes: 0 USB A, 1 USB B, 2 DIGITAL, 3 LINE, 4 PHONO, 5 BUILT-IN, 6 EXT1, 7 EXT2, 8 MULTI I/O, 9 COMBO), +1 trim (128 unity), +2 compressor (V10), +3 EQ Hi, +4 EQ Mid / Hi-Mid, +5 EQ Lo-Mid (V10), +6 EQ Low, +7 Color/FX, +8 Send (V10), +9 CUE, +10 CUE B, **+11 (0x0b) channel fader 0 = closed, 255 = open**, +12 XF assign.
  - So the absolute fader bytes on the V10 are **0x2f, 0x47, 0x5f, 0x77, 0x8f, 0xa7**.
  - Globals: 0x0b4 crossfader, 0x0b5 fader curve, 0x0b6 XF curve, **0x0b7 master fader**, 0x0b9/0x0ba master CUE A/B, 0x0bb-0x0be isolator (V10), 0x0bf booth, 0x0c0-0x0c1 booth EQ, 0x0c4/0x0c5 HP cue link, 0x0c6-0x0cc Beat FX (freq, select, assign, level, on), 0x0ce Multi I/O select, 0x0cf Multi I/O level, 0x0d6-0x0d7 mic EQ, 0x0d8-0x0da filter LPF/HPF/reso (V10), 0x0db-0x0dd send select / Ext1 / Ext2, 0x0de-0x0e2 Master Mix (V10), 0x0e3-0x0e7 HP A/B mixing and level.
  - STC says these globals sit at the same offsets on 4- and 6-channel DJMs (capture "V10__nuevo_crossfader.pcapng").

  — [STC ProDJLinkInput.h handleMixerPacket](https://github.com/fiverecords/SuperTimecodeConverter/blob/main/ProDJLinkInput.h)
- **STC 0x58 VU map:** 524 B (V10/900NXS2 per STC; dysentery measured 584 B on the A9). Blocks of 15 big-endian u16 segment peaks (0 = silence, 32767 = clip, +15 dB), stride 0x3c. CH1 0x02c, CH2 0x068, CH3 0x0a4, CH4 0x0e0, Master L 0x11c, Master R 0x158. **V10 only: CH5 0x194, CH6 0x1d0**, appended after master (capture "Vumetro_5.pcapng"). — [STC ProDJLinkInput.h handleVuMeterPacket](https://github.com/fiverecords/SuperTimecodeConverter/blob/main/ProDJLinkInput.h)
- **How STC unlocks the stream** (from its source, modelled on captures of the real Bridge):
  - **Keep-alive:** a 54-byte broadcast to 50000 with type 0x0a = `06`, name "TCS-SHOWKONTROL" at 0x0c, 0x20 = `01`, 0x21 = `01`, 0x23 = `36`, device number at 0x24, MAC at 0x26-0x2b, IP at 0x2c-0x2f, a "count" byte at 0x30, **0x34 = `05`, 0x35 = `20`**. Three captures of real Bridges show (0x24, 0x30) = (F9, 04), (C0, 03) and (E4, 05). The 0x30 byte appears to equal the number of devices including the bridge.
  - **0x39 trigger:** an accepted keep-alive alone triggers 0x39. In the reference capture the A9's first 0x39 arrived 96 ms after the Bridge's first keep-alive, before any subscribe. STC handles 0x39 on both 50001 and 50002; its comment says "fader (0x39->50002)".
  - **0x58 trigger:** VU needs a **0x57 subscribe**. This is 40 bytes, unicast to the DJM's port 50001 from **source port 50006**: 0x0a = `57`, name at 0x0b, 0x1f = `01`, 0x20 = `00`, **0x21 = `98`** (other values such as 0x87 or 0xFE got total silence), 0x22-0x23 = `00 04`, 0x24 = `01` (subscribe). It is repeated every 1.0 s. The first 0x58 arrived 10 ms after the first 0x57.
  - **Pitfalls in STC's notes:** "the DJM judges the FIRST keepalive it sees" and does not re-evaluate, so a mixer that has refused an identity may need a power-cycle. If the DJM sees two identities from the same IP/MAC (for example a CDJ-style keep-alive as player 5 plus the bridge keep-alive), "it detects conflicting identities and refuses faders". STC therefore sends no join/hello packets, only the 54 B broadcast.

  — [STC ProDJLinkInput.h sendBridgeKeepalive / sendBridgeSubscribe / run](https://github.com/fiverecords/SuperTimecodeConverter/blob/main/ProDJLinkInput.h)
- **An independent field report agrees:** beat-link-trigger-Nonspaced issue #14 (2026-12-09/10). The DJM-A9 first showed only keep-alives and on-air flags, "No fader, knob or button values reach a non-rekordbox device over Pro DJ Link". The author then found the A9 streams full mixer state to the PRO DJ LINK Bridge. A device sending the bridge keep-alive (device 0xF9, count 4) gets 0x39 unicast, decoded to faders, EQ, crossfader and Beat FX. 0x58 meters followed. — [beat-link-trigger-Nonspaced #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14)
- artnet-lightshow PR #49 notes the mixer "only reports them [fader levels] to a device posing as Stagehand", and chose not to do that. — [LightD31/artnet-lightshow PR #49](https://github.com/LightD31/artnet-lightshow/pull/49)
- **Stagehand** is AlphaTheta's free iPad "PRO DJ LINK Manager" app, launched in 2023. It remotely views "nearly everything happening on the DJM-A9", for example excessive trim or master levels. It officially lists only the DJM-A9 and CDJ-3000/3000X. — [Pioneer DJ Stagehand news, 2023-02-28](https://www.pioneerdj.com/en/news/2023/stagehand-front-of-house-app); [App Store](https://apps.apple.com/us/app/id1607782551)
- An older vvvv forum post (2018) says a DJM sends 82-byte packets where "bytes 78-81" show "if the volume fader is > 0", and that promiscuous mode is needed to "get all the packets". It is unverified and does not name a model or packet type. It is probably a sniffed unicast packet, perhaps the on-air or fader-start packet. — [vvvv contribution page](https://beta.vvvv.org/contributions/modules/pioneer-pro-dj-link-rekordbox-only/index.html)

### Inferences
- For a DJM-V10-LF, the most direct route to per-channel volume is to announce as a Bridge-type peer (0x34 = `05`, 0x35 = `20`) and read 0x39 bytes 0x2f/0x47/0x5f/0x77/0x8f/0xa7, plus 0x0b7 for the master. The V10-LF has no crossfader, so 0xb4 and the XF-assign bytes are presumably constant or meaningless. That is unverified: no source covers the LF variant's 0x39.
- The 0x39 fader byte is the **fader position**, not the post-curve gain. Effective channel volume would need the fader-curve byte (0x0b5) and possibly trim. For audible level, use 0x58 VU, which is post-everything per channel. That is my inference from STC's capture note that CH5's VU "has highest peak (pre-master)". The note is ambiguous about pre- or post-fader.
- **Conflict with the real Bridge (this project):** the user's setup runs the PRO DJ LINK Bridge on the same PC (per project memory). If the Bridge is already running, the DJM already unicasts 0x39 and 0x58 to that PC's IP, but to the Bridge's sockets. Two ways in follow, both speculative:
  - (a) Read the packets with a packet-capture driver (Npcap/WinPcap), which needs no announcement at all.
  - (b) Run without the Bridge and announce ourselves as one.

  Announcing a second bridge from the same IP risks the "conflicting identities" refusal STC describes. Also, the app's existing "Pro DJ Link direct" mode announces as a CDJ-style player, which STC says makes the DJM refuse faders when combined with a bridge keep-alive from the same IP/MAC.
- Announcing as "TCS-SHOWKONTROL" / Bridge is an undocumented imitation of an AlphaTheta product's identity. It may stop working with firmware updates, and the identity bytes (0x24/0x30) are fragile and set by trial.

### Gaps
- No official AlphaTheta documentation of 0x39, 0x57 or 0x58 exists that I found. All layouts are reverse-engineered: dysentery (A9, partly tentative) and STC (claims V10 confirmation from its own captures; the raw pcaps are not public).
- Discrepancies to resolve with a capture: 0x39 is 248 B (STC, V10/900NXS2) vs 266 B (dysentery, A9); 0x58 is 524 B vs 584 B; 0x39 arrives on port 50002 (dysentery) vs both 50001 and 50002 (STC).
- It is not verified whether the DJM-V10-LF (as opposed to the V10) behaves identically.
- Whether the DJM sends 0x39 to a second bridge-type peer while the real Bridge is also connected is unknown.
- Beat-link / Deep Symmetry has not (as far as found) added a 0x39 API. I did not search the Deep Symmetry Zulip directly; the search engine returned nothing from it.

## Q3: rekordbox Lighting, SoundSwitch, and non-network alternatives (MIDI over USB)

### Takeaway
rekordbox's PRO DJ LINK Lighting documents only playback, phrase and on-air inputs, not fader levels. Beat Link Trigger's own "Extended On-Air for DJM-V10 / V10-LF" integration gets fader positions via **MIDI over USB**, not the network. That suggests Deep Symmetry's tooling, at least as documented, has no network fader source.

### Cited Findings
- rekordbox 7 LIGHTING mode: turning on "Use PRO DJ LINK Lighting" adds a PRO DJ LINK LIGHTING tab. Its scenes are driven by playback status, phrase analysis and player on-air status. — [rekordbox 7.0.7 Lighting Operation Guide (PDF)](https://cdn.rekordbox.com/files/20241216130922/rekordbox7.0.7_lighting_operation_guide_EN.pdf)
- A secondary article claims SoundSwitch's rekordbox integration is "fader-aware" and lists the DJM-V10, V10-LF and A9 "via PRO DJ LINK Bridge". The mechanism is not verified. — [thedjrevolution.com](https://www.thedjrevolution.com/rekordbox-soundswitch-support/)
- **Beat Link Trigger "Extended On-Air for DJM-V10":**
  - Connect USB from the mixer to the BLT computer and press the mixer's MIDI **On** button below the USB/MIDI ports.
  - BLT tracks the input selectors, trim, channel faders, crossfader assign, crossfader and master via MIDI. It then sends channels-on-air packets to the network and MIDI to a lighting desk.
  - Every control must be moved once for BLT to learn its position.
  - There is an explicit **DJM-V10-LF** option: "This mixer has longer channel faders, and no cross-fader".

  — [BLT guide: Extended On-Air for DJM-V10](https://blt-guide.deepsymmetry.org/beat-link-trigger/next/Integration_ExtendedOnAirV10.html)
- On the A9, with MIDI on, "every control sends MIDI on channel 1": knobs and faders as CC, buttons as notes, 71 controls in total. The CC map was not finished. — [beat-link-trigger-Nonspaced #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14)

### Inferences
- MIDI over USB is a sanctioned, firmware-stable fallback, and `midir` is already in this project's stack. Its limits: it needs a USB cable from the DJM-V10-LF to the PC, the DJM's MIDI must be switched on, and the initial positions are unknown until each fader moves.

### Gaps
- I found no published DJM-V10 / V10-LF MIDI message list (CC numbers per channel fader). It must be captured from the device or found in the full manual on AlphaTheta support.
- SoundSwitch's actual data path for "fader-aware" was not confirmed.
