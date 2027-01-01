# How a virtual CDJ receives CDJ-3000 / CDJ-3000X status over Pro DJ Link (byte level)

Researched 2026-12-30. Primary sources: Deep Symmetry "DJ Link Ecosystem Analysis" (dysentery), the beat-link source, prolink-connect, python-prodj-link, and community issue trackers for the CDJ-3000X. Byte offsets are hex, counted from the start of the UDP payload.

## 1. Keep-alive / device announcement packet (type 0x06, length 0x36) and the startup claim sequence

### Takeaway
A virtual CDJ needs one thing: a 54-byte (0x36) keep-alive broadcast to UDP 50000 about every 1.5 s, carrying its real MAC and IP. The packet is CDJ-shaped: 0x21=02, 0x24=D, 0x25=01, 0x30=peer count, 0x34=01 (device type CDJ), and the last byte 0x35=**0x64** for CDJ-3000 compatibility. The beat-link template is the reference to copy. The claim sequence (0x0a, 0x00, 0x02, 0x04) is good practice but is not stated as a requirement. A wrong final byte can make CDJ-3000s on player 5 or 6 keep dropping off the network.

### Cited Findings
- **Common header.** `Qspt1WmJOL` is at 0x00–0x09 and the packet type at 0x0a. The device name is 20 bytes at 0x0c–0x1f. 0x20 is always 01, 0x21 gives the structure variant, 0x22–0x23 holds the length, and the payload starts at 0x24. All of these go to UDP 50000. — [dysentery: Startup](https://djl-analysis.deepsymmetry.org/djl-analysis/startup.html)
- **beat-link keep-alive template (verbatim bytes, 54 bytes):** — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
  ```
  0x00: 51 73 70 74 31 57 6d 4a 4f 4c 06 00 62 65 61 74   "Qspt1WmJOL", type 06, 00, name "beat-link..."
  0x10: 2d 6c 69 6e 6b 00 00 00 00 00 00 00 00 00 00 00
  0x20: 01 02 00 36 00 01 00 00 00 00 00 00 00 00 00 00   01, 0x21=02, len 0x0036, 0x24=D(00 until claimed), 0x25=01, 0x26..2b MAC, 0x2c..2f IP
  0x30: 02 00 00 00 01 64                                 0x30=02 (peer count), 0x34=01 (CDJ), 0x35=0x64
  ```
  Constants: `DEVICE_NAME_OFFSET = 0x0c`, `DEVICE_NAME_LENGTH = 0x14`, `DEVICE_NUMBER_OFFSET = 0x24`, `MAC_ADDRESS_OFFSET = 38` (0x26). The IP is copied to offset 44 (0x2c). beat-link writes only the MAC, the IP and D at run time. 0x25, 0x30 and 0x35 stay at the template values. — same source
- **Keep-alive field meanings.** 0x24 = D. 0x25 = 02 on a mixer. On a CDJ, 0x25 is 02 if it booted first and 01 if another device was already present, latched at startup. 0x26–0x2b = MAC, 0x2c–0x2f = IP. Then come the peer count, a byte that is 01 on a CDJ and 02 on a mixer, and the last byte. — [dysentery: Startup](https://djl-analysis.deepsymmetry.org/djl-analysis/startup.html)
  - Caveat: the AI summary of the page put the offsets one byte off. The beat-link template above and python-prodj-link agree on 0x30 = peer count, 0x34 = device type and 0x35 = last byte. Treat that as authoritative.
- **CDJ-3000 change in the keep-alive.** 0x21 stays 02. The last byte changes from 00 to 0x64. dysentery says "Having the wrong value there can even cause CDJ-3000s set to player 5 or 6 to repeatedly kick themselves off the network." — [dysentery: Startup](https://djl-analysis.deepsymmetry.org/djl-analysis/startup.html)
- **python-prodj-link agrees.** In its keep-alive (type_status 0x06, 54 bytes): `player_number` @36 (0x24), `u2` @37, `mac_addr` @38–43, `ip_addr` @44–47, `device_count` @48 (0x30, default 2, commented "2 for cdj-3000 compatibility"), `flags` @52 (0x34), and `u4` @53 (0x35, default 0x64, commented "0x64 for cdj-3000"). DeviceType `rekordbox = 3 # also used by cdj-3000`. — [python-prodj-link packets.py](https://raw.githubusercontent.com/flesniak/python-prodj-link/master/prodj/network/packets.py)
- **prolink-connect still uses the older layout.** Its packet is header, `06 00`, name, `01 02`, `00 36`, id, type, MAC, IP, `01 00 00 00`, type, `00`. That gives a peer count of 01 at 0x30, 0x34 = type, and **0x35 = 00, not 0x64**. Its default ID is `0x07` and it announces every 1500 ms. — [prolink-connect virtualcdj/index.ts](https://raw.githubusercontent.com/EvanPurkhiser/prolink-connect/main/src/virtualcdj/index.ts), [constants.ts](https://raw.githubusercontent.com/EvanPurkhiser/prolink-connect/main/src/constants.ts)
- **beat-link 7.3.0 changelog.** "We now send startup and keep-alive packets in a way that is compatible even with CDJ-3000s that are using player numbers 5 and 6". The paraphrased remainder says those players no longer show a warning dialog or drop off the network. — [beat-link CHANGELOG](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/CHANGELOG.md)
- **beat-link 8.0.0 changelog.** "We now know how to interpret the byte within device announcement packets that report the number of peer devices". — [beat-link CHANGELOG](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/CHANGELOG.md)
- **Startup claim sequence, all to UDP 50000.** — [dysentery: Startup](https://djl-analysis.deepsymmetry.org/djl-analysis/startup.html)
  - Type 0x0a, initial announcement: sent 3 times, about 300 ms apart.
  - Type 0x00, first-stage claim: 0x24 = N (01–03), 0x25 = 01 for a CDJ, MAC at 0x26–0x2b.
  - Type 0x02, second-stage claim: IP at 0x24–0x27, MAC at 0x28–0x2d, 0x2e = D, 0x2f = N, 0x30 = 0x30. 0x31 = 01 to auto-assign or 02 for a specific number.
  - Type 0x04, final claim: 0x24 = D, 0x25 = N.
  - Type 0x08, channel conflict: 0x24 = D, IP at 0x25–0x28. The device that holds the number sends it to the newcomer, which then gives up D.
  - CDJ-3000 variants: the hello packet has 0x21 = **04** and a payload of `01 40`. The claim packets (0x00, 0x02, 0x04) have 0x21 = **03**.
- **beat-link claim templates (verbatim headers).** — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
  - helloBytes: `... 4f 4c 0a 00 "beat-link" ... 01 04 00 26 01 40` (0x21 = 04, length 0x26, payload 01 40, the CDJ-3000 form).
  - claimStage1bytes: `... 0a=00 ... 01 03 00 2c 0d 01 ...` (0x24 = counter, MAC at 0x26).
  - claimStage2bytes: `... 0a=02 ... 01 03 00 32 ... 0x2e=D 0x2f=counter 0x31=auto-assign flag (1 if no number set, else 2)`.
  - claimStage3bytes: `... 0a=04 ... 01 03 00 26 0d 00` (0x24 = D, 0x25 = counter).
  - On success: `keepAliveBytes[DEVICE_NUMBER_OFFSET] = claimingNumber`.
- **Self-assignment in beat-link.** It waits until DeviceFinder has watched the network for 4000 ms and then picks an unused number. Unless standard numbers are requested, it starts at 7 "(to accommodate the CDJ-3000, which can use channels 5 and 6)" and goes up to 15. — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
- **Embedded Kuvo gateways.** CDJ-3000s announce virtual devices numbered **25** with the name **NXS-GW**, and the players fight over which one hosts the gateway. beat-link suppresses the log noise from this. — [beat-link CHANGELOG 8.0.0](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/CHANGELOG.md)
- **Keep-alive interval.** A mixer sends one about every 1.5 s and a CDJ about every 2 s (median 2.0026 s). — [dysentery: Startup](https://djl-analysis.deepsymmetry.org/djl-analysis/startup.html)

### Inferences
- A safe keep-alive to copy is the beat-link 54-byte template: 0x21=02, 0x25=01, 0x30=02 (or the real peer count), 0x34=01 and 0x35=0x64. Fill in the real MAC and IP of the interface that is on the DJ network. prolink-connect's 0x35=00 is the pre-CDJ-3000 form, and dysentery links that form to players 5 and 6 dropping off.
- The sources describe claiming only as the polite way to pick a number. None says status is withheld without it. dysentery's virtual-CDJ recipe mentions only keep-alives (see section 2).

### Gaps
- No source documents a device type 0x34 other than 01 (CDJ), 02 (mixer), 03 (rekordbox) and, per an issue, 05 (the ShowKontrol bridge, see section 4). It is not documented whether 0x25 must be 01 or 02 for a virtual device.
- No source documents device numbers 7+ in the claim flow.

## 2. Are status packets broadcast or unicast? What does a player need from us?

### Takeaway
CDJ status (type 0x0a on 50002) is **unicast to each device the player has seen announce itself**. Beat packets (0x28) on 50001 are broadcast. CDJ-3000 absolute-position packets (0x0b) on 50001 go "to all connected devices". Keep-alives are enough: a virtual CDJ on player number 7 receives status without sending status of its own. Sending our own status is needed only to become tempo master or sync (beat-link: players 1–4 only), and per prolink-connect to get metadata for some unanalysed mp3s. Device numbers 1–4, or 1–6 with CDJ-3000s, are needed only for dbserver metadata queries, not for status.

### Cited Findings
- **dysentery's virtual-CDJ recipe.** "bind a UDP server socket to port 50002 on the network interface on which you are receiving DJ-Link traffic, and start sending keep-alive packets to port 50000 on the broadcast address as if you were a CDJ". Then: "Copy the structure of a CDJ keep-alive packet, but use the actual MAC and IP addresses of the network interface". And: "You can use a value like `07` for D … so as not to conflict with any actual players". Finally: "As long as you are sending these packets roughly every 1.5 seconds, the other players and mixers will begin sending packets directly to the socket you have opened on port 50002." — [dysentery: Detailed Device Status (vcdj)](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **Player numbers and metadata.** "use of a non-standard player number (outside the range 1–4, or 1–6 for CDJ-3000s) will interfere with your ability to perform metadata requests using dbserver queries". So numbers 7+ affect metadata, not status. — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **The same limit in prolink-connect.** `DEFAULT_VCDJ_ID = 0x07`, with the comment "This particular ID is out of the 1-6 range, thus will not be able to request metadata via the remotedb for CDJs." — [prolink-connect constants.ts](https://raw.githubusercontent.com/EvanPurkhiser/prolink-connect/main/src/constants.ts)
- **Status rate.** "Each device seems to send status packets roughly every 200 milliseconds." — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **beat-link sends status by unicast.** It loops over `DeviceFinder.getCurrentDevices()` and sends to each address on `UPDATE_PORT` (50002). The default interval is 200 ms. Sending status is optional: "if you want to be able to take over the tempo master role, and control the tempo and beat alignment of other players, you will need to turn on this feature". It also requires a standard number: "Can only send status when using a standard player number, 1 through 4." — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
- **When prolink-connect sends status.** It sends a mostly empty status packet, "which *seems* to be required for the CDJ to send metadata about some unanalyzed mp3 files". Bytes 0x68 and 0x75 "MUST be 1" for the mp3 metadata. "Byte 0xb6 MUST be 1 in order for the CDJ to not think that our device is 'running an older firmware'". — [prolink-connect virtualcdj/index.ts](https://raw.githubusercontent.com/EvanPurkhiser/prolink-connect/main/src/virtualcdj/index.ts)
- **Filtering on receive.** beat-link ignores packets from its own local address and accepts CDJ status if `length >= CdjStatus.MINIMUM_PACKET_SIZE`. — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
- **Port 50001 traffic.** dysentery says "The devices seem to broadcast two different kinds of packets to this port". Beat packets (type 0x28) are 0x60 (96) bytes. They carry D at 0x21, next beat / 2nd beat / next bar / 4th beat / 2nd bar / 8th beat at 0x24–0x3b, pitch at 0x54–0x57, BPM×100 at 0x5a–0x5b, beat-in-bar at 0x5c, and a copy of D at 0x5f. A CDJ sends them only while playing a rekordbox-analysed track. — [dysentery: Beats](https://djl-analysis.deepsymmetry.org/djl-analysis/beats.html)
- **CDJ-3000 absolute-position packet (type 0x0b on 50001).** It is "sent to all connected devices on port 50001 every 30 milliseconds", only while a track is loaded, including when stopped. It carries TrackLength (s), Playhead (ms), Pitch (×100, signed) and BPM (×10, `ffffffff` when unknown). — [dysentery: Beats](https://djl-analysis.deepsymmetry.org/djl-analysis/beats.html)

### Inferences
- "To all connected devices" and "directly to the socket" mean the player sends a unicast copy to each IP in its device table. That table is built from keep-alives. If the IP and MAC in our keep-alive are wrong, the CDJ sends to the wrong address. Examples: a different NIC's address, a link-local address, or 0.0.0.0.
- The PRO DJ LINK Bridge or rekordbox on the same PC already binds 50002, so the second binder may not get the unicast. The project's own error message already warns about this. On Windows, a UDP socket that earlier sent to a closed port can get `WSAECONNRESET` on a later `recvfrom` (ICMP Port Unreachable). Log that error rather than treating it as fatal. — [Microsoft recvfrom](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-recvfrom)

### Gaps
- No primary source states outright that CDJs never broadcast 0x0a status. The unicast conclusion rests on dysentery's wording and on beat-link's own sending code.
- No source tests whether a CDJ-3000X filters status by our device type (0x34) or number (7+). Community captures of CDJ-3000X with a virtual player 7 do show status arriving (section 3).

## 3. CDJ-3000 status packet layout, and what the CDJ-3000X sends differently

### Takeaway
CDJ-3000 status packets (0x0a) are **0x200 = 512 bytes**. The **CDJ-3000X sends 0x0a status packets of 1152 bytes**, with 64-byte cue and loop records past 0x1b0. It also sends a 44-byte type-0x80 "join handshake" on 50002 when a device joins. Any receiver with a buffer under 1152 bytes truncates CDJ-3000X status. On Windows, `recvfrom` then **returns an error (WSAEMSGSIZE)** instead of the bytes, so a naive Rust loop can treat the packet as an error and drop it.

### Cited Findings
- **CDJ status header.** "As always the byte after the name has the value 01". The subtype at 0x20 is **03** for CDJ status (00 for mixer). D is at 0x21, lenr at 0x22–0x23, and D again at 0x24: "The Device Number in D (bytes 21 and 24) is the Player Number as displayed on the CDJ itself." The activity flag is at 0x27. — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **Status lengths by model.** "Nexus players have a length of d4 bytes". "Older players send d0-byte packets". "Newer firmware and Nexus 2 players send packets that are 11c or 124 bytes long". "XDJ-1000 send packets that are 11b bytes long". "CDJ-3000 devices send packets that are 200 bytes long". All of these are hex, so 0x200 = 512. — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **CDJ-3000 counters and media byte.** The packet counter "is fixed at 00 00 00 00". Counters "are instead seen incrementing in packets sent over UDP port 50004". Byte 0xb7 (Mp) reports local media presence on the CDJ-3000. — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- **python-prodj-link markers.** `is_nexus` is "0x1f for cdj-3000 and xdj-xz". A CDJ-3000 branch adds key, keyshift and loop start/end. Note: its `remaining_bytes == 0x438` test for the CDJ-3000 conflicts with the 0x200 length, and its header offsets differ by one from dysentery's. — [python-prodj-link packets.py](https://raw.githubusercontent.com/flesniak/python-prodj-link/master/prodj/network/packets.py)
- **CDJ-3000X status length.** "The CDJ-3000X's 1152-byte status packet carries 64-byte cue slots". These lie beyond beat-link's 512-byte read limit. The issue lists:
  - 0x170: the last cue.
  - 0x1b0: the active loop.
  - 0x1f0 + 0x40·n: hot cues A–H. Within each slot, +1..3 is the RGB colour, +8..11 the start in µs, and +0x10..0x13 the loop end in µs.
  - 0x158: master tempo. 0x168–0x16b: key shift (signed cents). 0x113 bit 0x10: jog touch.
  - Play state, pitch and track load stay at the CDJ-3000 offsets (0x28–0x2f track load; 0x7b/0x8b/0x9d play state; 0x8d–0x8f and 0x98–0x9b pitch).
  The fork "raises VirtualCdj's receive buffer to 2048 bytes so the full packet is no longer cut off". — [beat-link-trigger-Nonspaced issue #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14). This is a community fork, not Deep Symmetry, and the firmware version is not stated.
- **CDJ-3000X type 0x80 on 50002.** It is 44 bytes: "each deck sends 14, 0.25 s apart, right after a new device joins, addressed to it with its player number". The issue calls it "A join handshake; nothing a show needs". — [issue #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14)
- **DJM-A9 packets in the same setup.**
  - 0x39 (248 bytes): unicast to 50002, about 11 a second, but only after the virtual device announced as 0xF9 with count byte 4.
  - 0x58 (level meters, 524 bytes): sent after a 0x57 request.
  - The ShowKontrol bridge keep-alive is 54 bytes, named `TCS-SHOWKONTROL`, with 0x34 = 0x05.
  - Beat-link's status socket drops 0x39 as unknown.
  — [issue #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14)
- **Other search results.** An emulator project lists the CDJ-3000X status packet as 512 bytes, which conflicts with 1152. Its comparison against real CDJ-3000X hardware is still listed as pending. — [CDJ_DJM_Emulator](https://github.com/OllieCross/CDJ_DJM_Emulator), per search summary only. Another fork describes itself only as "Experimental CDJ-3000X streaming support for Beat Link; hardware validation in progress". — [imlach/beat-link](https://github.com/imlach/beat-link)
- **Truncation on Windows.** "If the datagram or message is larger than the buffer specified, the buffer is filled with the first part of the datagram, and recvfrom generates the error WSAEMSGSIZE. For unreliable protocols (for example, UDP) the excess data is lost." — [Microsoft recvfrom](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-recvfrom). Rust's std only says "excess bytes may be discarded" and defers to platform behaviour. — [Rust UdpSocket](https://doc.rust-lang.org/std/net/struct.UdpSocket.html)

### Inferences
- **Mixed CDJ-3000 / CDJ-3000X setup.** Expect 512-byte status from the CDJ-3000 and 1152-byte status from the CDJ-3000X. A parser that requires an exact length, or a buffer under 1152 bytes, would accept one model and drop the other. On Windows the truncated read comes back as `Err` (WSAEMSGSIZE), not `Ok(n)`.
- **The project's buffers.** `crates/deck-link/src/prolink/direct.rs` uses a 2048-byte buffer for 50002 (enough) and 1024 bytes for the other socket (50001: beats are 96 bytes). A third 2048-byte buffer is in `mod.rs`.
- **Possible cause of the "Deck 3 appears as Deck 4" symptom.** The project has seen this symptom. Not verified against the code, but candidates are:
  - Reading the player number from a byte other than 0x21/0x24 (header) in a longer CDJ-3000X packet.
  - Confusing D with the track-source player at 0x28 (the "loaded player number", which names the player whose media the track came from).
  - The 0x80 handshake being "addressed to it with its player number", so its number field is the receiver's number, not the sender's. If 0x80 packets are parsed as status, our own number could be misattributed.
  - Keying decks by sender IP: the Kuvo NXS-GW virtual device (#25) shares a player's IP.
  This is speculation to guide the diagnostic logging.

### Gaps
- No primary-source (Deep Symmetry) documentation of the CDJ-3000X exists yet. The 1152-byte figure comes from one community issue. There is no confirmation of whether 0x0b position packets or 0x28 beat packets change size on the CDJ-3000X.
- **Encryption.** AlphaTheta is "encrypting PRO DJ LINK communications". This is fixed in CDJ-3000X firmware 1.83. CDJ-3000 firmware 3.64 was published 2026-12-10 and withdrawn 2026-12-18. An updated player shows "Unencrypted connection" when it meets a device without the fix. — [beatroom](https://beatroom.app/en/news/pro-dj-link-security), [issue #17](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17). No source says whether UDP status, beat or position packets, or only the dbserver and NFS file server, are encrypted. Issue #17 says "Nobody knows yet whether data still flows after confirming." **Check the CDJ-3000X firmware version (1.83+?) on the user's players.** An encrypted link could explain missing or garbled data from updated decks.

## 4. Do CDJs send status only to "players", or to every announced device?

### Takeaway
Players send status to any device that keep-alives as a CDJ (0x34=01), including device number 7. The beat-link, prolink-connect and dysentery recipes all rely on this. Some *mixers* (DJM-A9) are pickier: they send their extra 0x39 / 0x58 data only to a device announcing a specific identity. No source shows a CDJ-3000X requiring a number from 1 to 6 for status.

### Cited Findings
- dysentery's recipe uses D = 07 and says players and mixers "will begin sending packets directly". — [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- prolink-connect defaults to device 0x07, and beat-link self-assigns from 7 to 15 by default. — [prolink-connect constants.ts](https://raw.githubusercontent.com/EvanPurkhiser/prolink-connect/main/src/constants.ts), [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java)
- CDJ-3000X captures with BLT "online as player 7 on the same IP" showed the status and 0x80 packets arriving. The A9 sent 0x39 only once a device announced as 0xF9 with count byte 4. — [issue #14](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/14)
- Only some features require a standard number:
  - Sending status / tempo master: 1–4.
  - Fader-start: 1–4.
  - On-air extended: 1–6.
  - dbserver metadata: 1–4, or 1–6 with CDJ-3000s.
  — [beat-link VirtualCdj.java](https://raw.githubusercontent.com/Deep-Symmetry/beat-link/main/src/main/java/org/deepsymmetry/beatlink/VirtualCdj.java), [dysentery vcdj](https://djl-analysis.deepsymmetry.org/djl-analysis/vcdj.html)
- AlphaTheta: with only CDJ-3000X and CDJ-3000 units, up to 6 players can be linked. Mixed with other models, the limit is 4. — [AlphaTheta Help Center](https://support.alphatheta.com/en-US/articles/48489516530329?product=48245720355353), per search summary

### Inferences
- **Player number 6.** The user's memory notes the app runs as player 6 for NFS waveforms. With four real players (numbers 1–4), 6 is free. If a CDJ-3000(X) is set to 5 or 6, or auto-assigns into that range, it will defend the number with a 0x08 conflict packet. Our app must then yield, or the player may drop off. Using 6 also means our keep-alive must carry 0x35 = 0x64 to keep the players on 5 and 6 stable.

### Gaps
- No source tests whether a CDJ-3000X stops sending status to a device that keeps announcing after a defended (0x08) conflict.
