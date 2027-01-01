# Known CDJ-3000X compatibility problems with third-party Pro DJ Link software (as of 2026-12-30)

## 1. GitHub / Zulip reports (beat-link, BLT, dysentery, crate-digger, prolink forks) mentioning CDJ-3000X / encryption

### Takeaway
The only CDJ-3000X-specific reports found are about the December 2026 "encrypted PRO DJ LINK" security firmware. Deep Symmetry has made no detailed public analysis. Its maintainer redirected users to a Zulip topic and said (2026-12-19) that AlphaTheta had withdrawn the firmware. No public wire capture shows which packets (status, beat, NFS, dbserver) are encrypted after the update.

### Cited Findings
- beat-link issue #107, "New Update CDJ-3000 and X: Secure/Cypher Pro Dj Link connections", opened 2026-12-19 by dannysateler. The author asks whether beat-link keeps working after the CDJ-3000/3000X update and has not updated because the firmware cannot be downgraded. — [GitHub beat-link #107](https://github.com/Deep-Symmetry/beat-link/issues/107)
- In the same issue, maintainer `brunchboy` (Deep Symmetry org member; James Elliott's GitHub handle, though the page does not show the name) replied on 2026-12-19. He pointed to the beat-link-trigger Zulip topic on "CDJ-3000 firmware with PRO DJ LINK encryption" and said: "Alpha Theta has withdrawn this firmware for now because it is causing problems even with just CDJs." The issue reports no observed packet behaviour and no workaround. — [GitHub beat-link #107](https://github.com/Deep-Symmetry/beat-link/issues/107)
- fantuz/prolink issue #17, opened 2026-12-11, is titled "Encrypted PRO DJ LINK (CDJ-3000 fw 3.64 / CDJ-3000X fw 1.83): detect, capture, document". It states that AlphaTheta began encrypting PRO DJ LINK on 2026-12-10 with CDJ-3000 fw 3.64, CDJ-3000X fw 1.83 and RMX-IGNITE, and that "no public wire analysis exists yet". — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- In that project's workaround, discovery counts undecodable datagrams on UDP 50000–50002 per source (size, and whether the Pro DJ Link magic header is present). It warns once per source that the peer "may be running encrypted firmware" instead of failing silently. No captures from 3.64/1.83 had been posted. — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- nonspacial/beat-link-trigger-Nonspaced issue #17, opened 2026-12-10, has 4× CDJ-3000X:
  - It says beat-link reads track metadata, waveforms and phrase analysis from the CDJ's file server without encryption, and that server is where the vulnerability is.
  - It suspects that status, beats and extended status "may also be affected", but has not confirmed it.
  - BLT announces itself twice (as a player and as the PRO DJ LINK Bridge, to get DJM data), so both identities may trigger the "Unencrypted connection" screen.
  - It is unknown whether data still flows after the DJ confirms the screen.
  - Their decision: do not update the CDJ-3000X; keep a private network.
  - Their plan: update one deck first and capture keep-alive, status (0x0a), beat, precise position and dbserver/NFS traffic before and after.

  — [nonspacial BLT fork #17](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17)
- That issue's author wrote on 2026-12-10 that "Deep Symmetry has said nothing public yet". — [nonspacial BLT fork #17](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17)
- The Beat Link Trigger README says it works with Nexus and later DJ-Link hardware and does not name the CDJ-3000X. It also warns against running BLT on the same machine as rekordbox, because they compete for ports. — [BLT GitHub](https://github.com/brunchboy/beat-link-trigger)

### Inferences
- If a CDJ-3000X is on fw 1.83 or later, encryption is the leading suspect for "seen on the network but no status/beat data", or for data that cannot be parsed. Logging undecodable datagrams per source and port (as fantuz/prolink does) would confirm or rule it out.
- The withdrawal statement in beat-link #107 most likely refers to CDJ-3000 3.64, which AlphaTheta says it pulled. AlphaTheta says the CDJ-3000X firmware stayed available, so CDJ-3000X units may well be on the encrypted firmware.

### Gaps
- I could not read the Deep Symmetry Zulip topic, because the public archive is not indexed and did not come up in search. Elliott's detailed statements there are unknown.
- I found no confirmed report showing which packet types fw 1.83 encrypts: discovery/keep-alive (50000), beat (50001), status (50002), dbserver, or NFS.
- I found no official CDJ-3000X 1.83 release note. The version number comes only from the fantuz issue.
- I found no beat-link, crate-digger or dysentery issue on other CDJ-3000X differences (OneLibrary, Wi-Fi) before the encryption update.

## 2. PRO DJ LINK Bridge: meaning of an amber/yellow device; CDJ-3000X + Bridge issues

### Takeaway
I found no source that says what an amber/yellow device means in PRO DJ LINK Bridge. AlphaTheta lists the Bridge as not affected by the vulnerability, but none of the notices say whether the Bridge supports encrypted links.

### Cited Findings
- The Bridge has the PRO DJ LINK MODE options AUTO, SERVER and CLIENT; AUTO is recommended. (This is from search snippets of manual v1.2; the PDF link now redirects to support.pioneerdj.com.) — [Bridge manual v1.2](https://www.pioneerdj.com/-/media/pioneerdj/downloads/pro-dj-link-bridge/pro-dj-link-bridge_manual_v12_en.pdf)
- DJM mixers, Stagehand and PRO DJ LINK Bridge are listed as not affected by the August 2026 vulnerability. — [EDMTunes 2026-08-10](https://www.edmtunes.com/2026/08/security-vulnerability-found-in-rekordbox-cdjs-and-xdjs/)
- The CDJ-3000 gained PRO DJ LINK Bridge compatibility in firmware 1.10 (2021). — [Pioneer news 2021](https://www.pioneerdj.com/ru/news/2021/cdj-3000-firmware-ver-110-update/)

### Inferences (guesses, unconfirmed)
- Amber/yellow probably means "detected but not fully linked/supported". With a CDJ-3000X on encrypted firmware, that would fit a Bridge that sees the keep-alive but cannot read the status. This is a guess with no source behind it.
- "Not affected" means the Bridge has no NFS server of its own to exploit. It does not mean the Bridge can talk to encrypted players.

### Gaps
- I could not get the Bridge manual text about indicator colours (the PDF redirects). I found no forum report of a CDJ-3000X showing amber in the Bridge.
- I found no Bridge update for encrypted PRO DJ LINK.

## 3. Mixed networks (CDJ-3000X + CDJ-3000 + DJM-V10): player numbers, V10 channels 5/6, link problems

### Takeaway
The channel 5/6 limitation is a user report about older players. Encryption adds a second mixed-network problem: a patched CDJ shows an "Unencrypted connection" prompt for every unpatched peer, and that includes software that pretends to be a player.

### Cited Findings
- A Pioneer community user reports that the DJM-V10 can use channels 5/6 only when all players are CDJ-3000s. That user also says:
  - Players 5/6 were added "in a way which is totally incompatible with the existing Pro DJ Link protocol".
  - A CDJ-3000 set to 5 or 6 errors as soon as a CDJ-2000NXS2 joins.
  - The workaround is to keep the NXS2s off the network or on a second network.

  The thread could not be fetched (403), so this comes from a search snippet; treat it as unverified. — [Pioneer community post](https://community.pioneerdj.com/hc/en-us/community/posts/22979912723609/comments/22983948033305)
- After the update, a CDJ that detects a PRO DJ LINK device without the security update may show an "Unencrypted connection" confirmation screen. AlphaTheta says to confirm that the model name and player number on that screen match the connected device. — [AlphaTheta second update, 2026-12-10/18](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- In a CDJ-3000X + XDJ-AZ case, Pioneer's guidance was to set PRO DJ LINK Mode = On in UTILITY and player number to AUTO, 3 or 4. (Search snippet only.) — [Pioneer community](https://community.pioneerdj.com/hc/en-us/community/posts/55585081398809/comments/55663689330713)
- A CDJ-3000X user with an XDJ-1000MK2 reported an intermittent E-8309 "Link Access Error", with sync failing to the XDJ. — [Pioneer community E-8309](https://community.pioneerdj.com/hc/en-us/community/posts/57728499479193/comments/57731571057561)
- A user with 4× CDJ-3000X had Link Cue problems. The user's fix: unmount and remove the USB, restart the CDJ, and reinsert the USB once the network is back up. — [Pioneer community, link cue](https://community.pioneerdj.com/hc/en-us/community/posts/52472797884441/comments/52515076479769)
- The CDJ-3000X reads only OneLibrary exports, so Device Library content can show on a CDJ-3000 but not on a 3000X. — search result summary of Pioneer support text (no direct URL captured; see [CDJ-3000X addendum](https://docs.pioneerdj.com/manuals/CDJ_3000X_DRH1826A_addendum/))
- BLT network troubleshooting: put all gear on one switch, and do not connect that switch to other switches or routers. — [BLT wiki](https://github.com/Deep-Symmetry/beat-link-trigger/wiki/Troubleshooting-Network-Problems)

### Inferences
- In a rig with 3× CDJ-3000X and 1× CDJ-3000, the firmware may differ between units: one or more 3000X on 1.83 (encrypted), and the CDJ-3000 on 3.64, which was pulled, or older. Units on different firmware could show different link behaviour for each deck. That fits "one deck missing or misbehaving".
- Software that joins as a virtual player (for example player 5/6 or 7+) may itself trigger the "Unencrypted connection" prompt on patched decks.

### Gaps
- I found no reliable source on the CDJ-3000X player-number range, or on how the 3000X behaves as player 5/6 with a V10.

## 4. CDJ-3000X Utility settings affecting Pro DJ Link data to computers

### Takeaway
I found only these: PRO DJ LINK Mode On/Off, the player number, and Wi-Fi vs LAN export mode. Per AlphaTheta, the "Unencrypted connection" prompt needs action on the deck itself. I found no documented "lighting mode" or a setting to switch encryption off.

### Cited Findings
- UTILITY → [PRO DJ LINK Mode] On; player number AUTO, 3 or 4 (XDJ-AZ context). — [Pioneer community](https://community.pioneerdj.com/hc/en-us/community/posts/55585081398809/comments/55663689330713)
- The CDJ-3000X supports Pro DJ Link export mode over its built-in Wi-Fi or over wired LAN. The thread exists but returned 403. — [Pioneer community Wi-Fi vs LAN](https://community.pioneerdj.com/hc/en-us/community/posts/54626810221081-CDJ-3000X-Pro-DJ-Link-Export-Mode-via-Built-in-Wi-Fi-vs-Wired-LAN)
- AlphaTheta's mitigation is to limit the PRO DJ LINK network to booth gear and the DJ's own devices, or to disable PRO DJ LINK when the media holds sensitive tracks. — [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)

### Inferences
- Practical checks:
  - Read each deck's firmware version under UTILITY.
  - Watch each CDJ screen for an "Unencrypted connection" prompt when the PC software joins, and confirm it.
  - Use wired LAN rather than Wi-Fi for the deck that does not report.

### Gaps
- I found no official documentation of an "allow unencrypted" setting, or of whether the confirmation is remembered across reboots.

## 5. Deep Symmetry / James Elliott statement on CDJ-3000X support, late 2026

### Takeaway
The only public statement found is brunchboy's of 2026-12-19, quoted in section 1. A fork author said on 2026-12-10 that Deep Symmetry had said nothing public yet.

### Cited Findings
- 2026-12-19, brunchboy in beat-link #107 (the "Alpha Theta has withdrawn this firmware" comment; full quote in section 1). — [beat-link #107](https://github.com/Deep-Symmetry/beat-link/issues/107)

### Gaps
- I could not access the Zulip discussion, so the support roadmap is unknown.

## Timeline (AlphaTheta official)
| Date | Event |
|---|---|
| 2026-08-08 | AlphaTheta discloses the PRO DJ LINK vulnerability. Affected: CDJ-3000/3000X, NXS2, XDJs, rekordbox 6/7. Not affected: DJM mixers and the Bridge. Sources: [AlphaTheta](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/), [EDMTunes](https://www.edmtunes.com/2026/08/security-vulnerability-found-in-rekordbox-cdjs-and-xdjs/) |
| 2026-11-19 | rekordbox update notice. Source: [rekordbox](https://rekordbox.com/en/2026/11/important-notice-update-security-vulnerability-in-pro-dj-link/) |
| 2026-12-10 | AlphaTheta releases encrypting firmware for CDJ-3000 (3.64), CDJ-3000X and RMX-IGNITE. CDJ-3000X 1.83 is named only by [fantuz #17](https://github.com/fantuz/prolink/issues/17). It cannot be downgraded, and there will be no fix for NXS2, 900NXS, XDJ-1000MK2 or XDJ-700. Source: [AlphaTheta](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/) |
| 2026-12-18 | AlphaTheta pulls CDJ-3000 3.64 after tracks failed to load in some setups. CDJ-3000X and RMX-IGNITE firmware stays available. Source: [AlphaTheta](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/) |
