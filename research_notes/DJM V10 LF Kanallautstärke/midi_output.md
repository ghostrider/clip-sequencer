# DJM-V10-LF / DJM-V10: MIDI (and HID) output for reading channel fader levels on a Windows PC

Research date: 2026-12-31. Primary source: the official DJM-V10-LF Instruction Manual (English). I read the full text from a retailer-hosted copy of Pioneer's PDF ([Adorama PDF](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf); the title page reads "Instruction Manual / DJ Mixer / DJM-V10-LF"). I could not get Pioneer's own "List of MIDI messages" PDF: the old pioneerdj.com `/-/media/...` download paths now redirect to the support home page, and support.alphatheta.com returns HTTP 403 to automated fetches. The CC map below comes from a community source (Deep Symmetry's Beat Link Trigger), not from Pioneer.

## 1. MIDI message map: channel fader CC numbers, MIDI channel, resolution

### Takeaway
Community-sourced map (Beat Link Trigger's DJM-V10 show file, which supports the V10-LF): the channel faders send **7-bit Control Change** messages. CH1-CH4 use **CC 0x11-0x14 (17-20)**, CH5 uses **CC 0x6D (109)** and CH6 uses **CC 0x6E (110)**. Trim, master and the input selectors are mapped too. The MIDI channel is set on the mixer (MY SETTINGS → MIDI → CH, 1-16, default 1). I found no official Pioneer table to confirm these numbers, so record a capture to check them.

### Cited Findings
- The manual does not print the MIDI message table. It says "For details on the unit's MIDI messages, visit the URL below. pioneerdj.com/support/" (manual p.65) — [DJM-V10-LF Instruction Manual](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- A search result describes Pioneer's DJM-V10 instruction-manual help page as offering a separate download, "DJM-V10 addendum MID Message EN (1245 kB), 04/Feb/2020". I could not fetch that page (403 at support.alphatheta.com), so this is unverified — [AlphaTheta help: How to use the DJM-V10 (Instruction manual)](https://support.pioneerdj.com/hc/en-us/articles/4404659749145-How-to-use-the-Pioneer-DJ-DJM-V10-DJ-Mixer-Instruction-manual)
- A search snippet of Pioneer's FAQ "Are MIDI connections and signal transmission available?" says the MIDI message list is linked there and that the DJM-V10 does not accept MIDI input. I could not open it (403) — [AlphaTheta FAQ 4408487552153](https://support.pioneerdj.com/hc/en-us/articles/4408487552153-Are-MIDI-connections-and-signal-transmission-available)
- Community CC map. Beat Link Trigger's "Extended On-Air for DJM-V10" show file (`ExtendedOnAirV10.bls` → `contents.edn`, `eoa-midi-map`) decodes these messages from the mixer — [BLT show file on GitHub](https://github.com/Deep-Symmetry/beat-link-trigger/blob/main/doc/modules/ROOT/attachments/ExtendedOnAirV10.bls); [BLT guide page](https://blt-guide.deepsymmetry.org/beat-link-trigger/next/Integration_ExtendedOnAirV10.html)
  - **Channel faders (Control Change):** CH1 `0x11` (17), CH2 `0x12` (18), CH3 `0x13` (19), CH4 `0x14` (20), CH5 `0x6D` (109), CH6 `0x6E` (110)
  - **Trim knobs (CC):** CH1 `0x01`, CH2 `0x06`, CH3 `0x0C`, CH4 `0x50`, CH5 `0x60`, CH6 `0x77`
  - **Master level (CC):** `0x18` (24)
  - **Crossfader (CC):** `0x0B` (11), **DJM-V10 only**
  - **Crossfader assign A/THRU/B (CC):** CH1 `0x41`, CH2 `0x42`, CH3 `0x43`, CH4 `0x44`, CH5 `0x54`, CH6 `0x58`, **DJM-V10 only**
  - **Input selector position:** Note On messages. For example, CH1 uses notes `0x35`, `0x42`, `0x32`, `0x33`, `0x34`, `0x51`, `0x52`, `0x53` for its sources; CH2 uses `0x39`, `0x44`, `0x36`, `0x37`, `0x54`, `0x55`, `0x56`, and so on. The same number can mean an input selector as a Note and a different control as a CC.
  - **No EQ / ISO / filter / Color FX entries** in this map. The show only tracks what it needs to know whether a channel is audible.
- **Resolution: 7-bit.** The show reads the value byte directly and scales it as `(/ fader-position 127.0)` for faders, trim and master. It treats `63` as the crossfader centre — [BLT show file](https://github.com/Deep-Symmetry/beat-link-trigger/blob/main/doc/modules/ROOT/attachments/ExtendedOnAirV10.bls)
- **MIDI channel.** "Set the MIDI channel for outputting MIDI in [MIDI] in [MY SETTINGS] (page 74)." MY SETTINGS → MIDI → **CH**: "Sets the MIDI channel. Setting values: 1* to 16" (default 1). **BUTTON TYPE**: "Sets the MIDI signal transmission method. Setting values: TOGGLE*, TRIGGER" — [Manual pp.65, 74](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- The BLT handler looks messages up by command type and number only (`get-in eoa-midi-map [(:command msg) (:note msg)]`) and ignores the MIDI channel. So the show does not tell us which channel the numbers above were captured on, most likely the default channel 1 — [BLT show file](https://github.com/Deep-Symmetry/beat-link-trigger/blob/main/doc/modules/ROOT/attachments/ExtendedOnAirV10.bls)

### Inferences
- With the defaults, CH1's fader would arrive as `B0 11 vv` (CC 17 on MIDI channel 1), where vv is 0-127. This follows from the community map plus the manual's default, not from Pioneer's own list.
- The fader CC carries the **physical fader position**, not a level in dB. The CH FADER CURVE setting (p.30) and the LF's extra curve preset decide how position becomes level, and that conversion happens inside the mixer. To get perceived loudness, apply the curve yourself, or combine fader position with trim and master the way BLT does (it multiplies trim × fader × master scales).
- 7-bit resolution (128 steps) is plenty for visuals.

### Gaps
- I could not retrieve Pioneer's official "List of MIDI messages" for the DJM-V10 or V10-LF to confirm the CC numbers, the MIDI channel per section, or whether some controls send 14-bit (MSB/LSB) pairs. BLT's map only uses one byte, so nothing suggests 14-bit, but that is not proven.
- No source says whether the **DJM-V10-LF** uses exactly the same CC numbers for its channel faders as the DJM-V10. BLT has a "DJM-V10-LF" mode, but it only hides the crossfader UI and keeps the same map. It is very likely the same, but unverified. **A capture while moving the faders (the planned recording) would settle this.**
- Unknown whether the mixer sends a snapshot of all control positions when MIDI ON is pressed. BLT's guide says you "will need to initially move" each fader before BLT knows its position. That suggests **no state dump**: values only arrive when a control moves.

## 2. When the mixer sends MIDI: MIDI ON, MIDI OUT DIN vs USB, settings

### Takeaway
Control messages, including the faders, go out only while the **[MIDI ON]** button (USB/MIDI section, next to the USB A/B ports) is lit. MIDI clock and Start/Stop are sent regardless. The manual describes the same "MIDI ON → sending of MIDI messages starts" step for both the USB path and the 5-pin DIN MIDI OUT.

### Cited Findings
- USB/MIDI section: "3. MIDI ON button — Turns on and off MIDI. The button lights up when it is turned on." "4. MIDI START/STOP (WAKE UP) button — Sends the MIDI start/stop messages." — [Manual p.65](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- Controlling MIDI software over USB: "Connect a PC/Mac to the [A, B] (USB) port … Launch the MIDI software … Press the [MIDI ON] button to turn on MIDI. The sending of MIDI messages starts. Press the [MIDI ON] button again to turn off MIDI and stop sending MIDI messages. The MIDI timing clock (BPM) is sent even when the [MIDI ON] button is switched off." — [Manual p.66](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- External sequencer: connect [MIDI OUT] to the sequencer's MIDI IN. Step 4 is again "Press the [MIDI ON] button to turn on MIDI. The sending of MIDI messages starts." The clock follows the BPM of the BEAT FX channel (AUTO/QUANTIZE), 40-250 BPM — [Manual p.67](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- MIDI OUT terminal: "5P DIN … 1 set". USB: Type A × 1, Type B × 2. LINK: LAN (100BASE-TX) × 1 — [Manual, Specifications p.81](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- Troubleshooting: "You cannot control a MIDI device with the unit. → Press the [MIDI ON] button to turn on MIDI. Assign this unit's MIDI messages to the software." — [Manual p.86](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- BLT's setup: "connect a USB cable from the mixer to the computer on which BLT is running, and turn on MIDI by activating the [On] button below the USB/MIDI ports." — [BLT guide](https://blt-guide.deepsymmetry.org/beat-link-trigger/next/Integration_ExtendedOnAirV10.html)
- A CDM article describes the V10's DIN output as MIDI clock for syncing external gear, with MIDI enabled via the MIDI ON toggle. It does not say whether fader CCs also come out of the DIN port — [CDM: Pioneer V10 MIDI](https://cdm.link/pioneer-v10-midi/)

### Inferences
- The manual uses the same MIDI ON wording for the DIN workflow, so control-change messages probably also appear on the 5-pin MIDI OUT. With a USB-MIDI interface on the DIN port, the PC could then read faders without the Pioneer driver. **Speculation: no source confirms that fader CCs come out of the DIN port.** Test this.
- MIDI ON is a front-panel toggle. Someone at the venue has to switch it on, and whether it survives a power cycle is unknown.
- Leave BUTTON TYPE at the default TOGGLE. It only affects buttons, not faders.

### Gaps
- No confirmation that the DIN MIDI OUT carries control messages and not just clock and Start/Stop.
- Whether the MIDI ON state is remembered across power cycles is unknown.

## 3. Windows driver, USB MIDI port name, multi-app use, HID

### Takeaway
The manual states a driver requirement only for **audio**. It says a PC without the driver "may" have errors, and its troubleshooting tells you to install the driver when the PC doesn't recognise the unit. A mixer controlled by rekordbox will already have the DJM-V10 driver. The USB MIDI port name is not documented. BLT opens the port by matching the substring **"V10"**. Classic Windows MIDI ports are single-client, but **Windows MIDI Services** (rolled out 2025-26) makes every MIDI 1.0 port multi-client. The manual also mentions a separate **HID** output path, used by DJ software.

### Cited Findings
- "To input or output your PC/Mac's audio to/from the unit, install the dedicated audio driver software on your computer. Setting Utility will also be installed with the audio driver software." "If a PC/Mac without the audio driver software installed is connected to the unit, errors may occur on the PC/Mac." "Operation is not guaranteed when multiple units are connected to a PC/Mac." — [Manual p.13](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- USB indicator: "Lights up when a PC/Mac is connected, and blinks when a PC/Mac is connected without the dedicated audio driver software installed." — [Manual p.65](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- Troubleshooting: "The unit is not recognized by the connected PC/Mac. The USB indicator is turned off or blinking. → Install the dedicated audio driver software on the PC/Mac." — [Manual p.86](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- After installing the driver, the utility on Windows appears as "[Pioneer] > [DJM-V10 Setting Utility]" (the same name is used for the LF) — [Manual p.14ff](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- Pioneer news item: "DJM-V10 / DJM-V10-LF driver update ver 1.020" (June 2021), one shared driver for both models — [Pioneer DJ news](https://www.pioneerdj.com/en-au/news/2021/djm-v10-djm-v10-lf-driver-update-ver-1020/)
- **HID**: "Set the MIDI channel for outputting MIDI in [MIDI] in [MY SETTINGS]. **You do not need to make the setting to output via HID.**" The mixer therefore also has an HID output path, presumably what rekordbox/DJ software use. — [Manual p.65](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- USB audio routing: in the Setting Utility's "Mixer Audio Output" list, "CROSSFADER A / CROSSFADER B" are marked "3 Not available for this unit" on the LF — [Manual p.19](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- **Port name**: BLT opens the mixer with `(let [mixer-device-name "V10"] … (midi/midi-in mixer-device-name))`, a substring/regex match. Its error text tells users to "verify the device name that is showing up" and edit it if needed. So the port name contains "V10" on at least the author's or users' systems, but the exact string is not documented — [BLT show file](https://github.com/Deep-Symmetry/beat-link-trigger/blob/main/doc/modules/ROOT/attachments/ExtendedOnAirV10.bls)
- One user reports that the DJM-V10's **ASIO audio** driver is exclusive: only Traktor or Ableton can use it at a time. That is about audio, not MIDI — [Pioneer DJ community: DJM V10 Traktor + Ableton in windows](https://community.pioneerdj.com/hc/en-us/community/posts/22978694641433-DJM-V10-Traktor-Ableton-in-windows)
- Classic Windows MIDI (WinMM/MME): the generic class-compliant USB MIDI driver lets only one application open a port at a time — [Tobias Erichsen, USB MIDI driver](https://www.tobias-erichsen.de/software/usbmididriver.html)
- Windows MIDI Services: Microsoft says every MIDI 1.0 port and MIDI 2.0 endpoint is multi-client, whatever the driver or API, and that the service handles multi-client use for ports from any existing driver. Legacy mode does not support multi-client — [Microsoft devblog: Windows MIDI Services and the 10 MIDI driver limit (Nov 2025)](https://devblogs.microsoft.com/windows-music-dev/windows-midi-services-and-the-10-midi-driver-limit); [Microsoft devblog: rollout known issues (Feb 2026)](https://devblogs.microsoft.com/windows-music-dev/windows-midi-services-rollout-known-issues-and-workarounds); [Windows MIDI Services KB: API mode](https://microsoft.github.io/MIDI/kb/how-to-change-api-mode/)

### Inferences
- If rekordbox (or another DJ app) on the same PC already has the DJM's MIDI port open, a second app on classic WinMM may fail to open it, or the open may succeed and the other app lose access. With Windows MIDI Services active (Windows 11 24H2+ with the rollout), several apps can share it. Check which mode the venue PC runs.
- rekordbox probably talks to the mixer over **HID**, not the MIDI port (per the manual's HID remark). If so, it would not compete for the MIDI port. This is unverified.
- Using the mixer's USB connection for MIDI alone does not require routing audio through the PC. Plugging a PC into a USB B port does, however, make the mixer a USB audio device for that PC. If another computer (a DJ's laptop) is meant to use that USB port, use the second B port (the mixer has A and B).
- `midir` on Windows enumerates WinMM ports. The app should match the port name by substring (for example "V10" or "DJM") rather than an exact string, as BLT does.

### Gaps
- The exact Windows MIDI port name for the DJM-V10-LF (for example "DJM-V10-LF", "DJM-V10" or "2- DJM-V10") is not documented anywhere I found.
- Unknown whether the mixer's USB MIDI works with Windows' class driver alone (USB Audio/MIDI class compliant) or needs the Pioneer driver for MIDI. The manual only ties the driver to audio and to the USB indicator.
- No documentation of the HID report format.

## 4. Fader data over LAN (Pro DJ Link)

### Takeaway
No source says MIDI is sent over the LAN. Pioneer does say the DJM-V10-LF supports the **"extended PRO DJ LINK ShowKontrol protocol"**, which gives "actual fader and knob positions" to software such as ShowKontrol and PRO DJ LINK BRIDGE. That is a proprietary network path, not MIDI.

### Cited Findings
- "The DJM-V10-LF supports the extended PRO DJ LINK ShowKontrol protocol", giving access to live mixer data such as "actual fader and knob positions" to help align sound and visuals. "Some of the DJM-V10-LF settings can be remotely configured via ShowKontrol software." PRO DJ LINK BRIDGE is listed as supported software — [Pioneer DJ news: DJM-V10-LF launch (Nov 2020)](https://www.pioneerdj.com/en-us/news/2020/djm-v10-lf-6-channel-professional-dj-mixer-with-long-faders/)
- Beat Link Trigger uses **USB MIDI**, not the network, to track V10 fader, trim and input-selector state. Its guide says it needs "MIDI messages from the mixer to determine a richer notion of which channels are on the air". This suggests the standard broadcast Pro DJ Link traffic that BLT sees does not carry fader positions — [BLT guide](https://blt-guide.deepsymmetry.org/beat-link-trigger/next/Integration_ExtendedOnAirV10.html)
- dysentery (Deep Symmetry's protocol analysis) documents that a **DJM-A9** unicasts per-channel fader, EQ, trim and crossfader state (~38 packets/s) to Pioneer's Stagehand iPad app once the app joins with a new device type. The analysis needed an ARP-spoof MITM because the traffic is unicast. That analysis is A9 only, and the V10 is unverified — [dysentery: The Stagehand iPad App](https://github.com/Deep-Symmetry/dysentery/blob/main/doc/modules/ROOT/pages/stagehand.adoc)

### Inferences
- The network route (ShowKontrol-style or Stagehand-style unicast mixer state) probably exists for the V10/V10-LF. The protocol is undocumented, needs a special client handshake and is not passively sniffable, so reverse engineering it would take real effort. For this project, USB MIDI (or DIN MIDI) is the lowest-risk path.

### Gaps
- No public documentation of the "extended PRO DJ LINK ShowKontrol protocol" packets for the V10/V10-LF.
- Not known whether a DJM-V10(-LF) streams mixer state to Stagehand the way the A9 does.

## 5. Real-world use for visuals and lighting; V10 vs V10-LF differences

### Takeaway
The only concrete public example I found of reading V10 faders over MIDI is Beat Link Trigger's "Extended On-Air for DJM-V10" (lighting and stream highlighting). It explicitly supports the DJM-V10-LF. I found no Resolume or TouchDesigner thread specific to the V10. The LF differences relevant here are: no crossfader (so no crossfader or crossfader-assign CCs), 60 mm faders, and an extra fader curve.

### Cited Findings
- BLT's Extended On-Air for DJM-V10 drives a lighting controller via MIDI or OSC from mixer state. Its gear menu has Mixer → DJM-V10 / DJM-V10-LF: "This mixer has longer channel faders, and no cross-fader, so it has no crossfader assignment switches either." — [BLT guide](https://blt-guide.deepsymmetry.org/beat-link-trigger/next/Integration_ExtendedOnAirV10.html)
- In LF mode the show pins the crossfader value to 63 (centre) and hides the crossfader UI, while keeping the same CC map for the channel faders — [BLT show file](https://github.com/Deep-Symmetry/beat-link-trigger/blob/main/doc/modules/ROOT/attachments/ExtendedOnAirV10.bls)
- Pioneer: "The crossfader from the DJM-V10 has been removed." "Brand-new 60 mm shaft slide faders have replaced the 45 mm ones on the channels." "A brand-new fader curve setting has been added." All other features and specifications match the DJM-V10 — [Pioneer DJ news: DJM-V10-LF](https://www.pioneerdj.com/en-us/news/2020/djm-v10-lf-6-channel-professional-dj-mixer-with-long-faders/)
- Pioneer lists "full assignable MIDI controls" as a DJM-V10 feature — [Pioneer DJM-V10 specifications](https://www.pioneerdj.com/en/product/mixer/djm-v10/black/specifications/)
- The channel fader "Adjusts the volume for the channel output sound according to the channel fader curve specified via [CH FADER CURVE] (page 30)" — [Manual p.27](https://www.adorama.com/col/productManuals/PIDJMV10LF.pdf)
- A Resolume-related example for another brand: Engine DJ users route mixer fader positions as MIDI over the network to Resolume Arena (SC5000 with a non-Denon mixer) — [Engine DJ community how-to](https://community.enginedj.com/t/how-to-sc5000s-non-denon-mixer-midi-over-network-to-resolume-arena-with-fader-positions/48814)

### Inferences
- For a DJM-V10-LF, the app should expect only six fader CCs (plus trim and master), and treat a missing crossfader as "full level".
- Because the LF has its own fader curve, a linear 0-127 → 0-1 mapping of fader position may not match audible level exactly. For visual intensity that is usually acceptable.

### Gaps
- No Resolume, TouchDesigner or Reddit report found that confirms V10-LF fader MIDI working in practice. BLT is the only documented user.
- No official confirmation that the LF's channel-fader CCs equal the V10's.

## Recommended verification (proposal, not research)
- At the venue, on the mixer: MY SETTINGS → MIDI → CH (note the value, default 1). Press [MIDI ON] (it lights up).
- Connect the PC to USB B (A or B). Check whether the DJM driver is installed (the USB LED is steady, not blinking). List MIDI ports (`--list-midi-ports`) and look for a name containing "V10" or "DJM".
- Record raw MIDI while moving each fader CH1-6 fully, then trim, then master. Expected: `Bn 11/12/13/14/6D/6E vv`, where n is the MIDI channel minus 1.
- Optionally repeat with a USB-MIDI interface on the 5-pin MIDI OUT to see whether CCs also come out there (this would avoid the Pioneer USB path entirely).
