# AlphaTheta PRO DJ LINK vulnerability response and encryption update (2026), CDJ-3000X / CDJ-3000, effect on third-party software

Research date: 2026-12-30. Fetch limits: support.alphatheta.com (Vulnerability Response Status page 53214453591216) and pioneer-support.zendesk.com returned HTTP 403. The pioneerdj.com CDJ-3000X software page redirects to support.alphatheta.com, which was also blocked. Their content is known only through secondary sources.

## Timeline, vulnerability, CVE, what is encrypted, which models

### Takeaway
The flaw was disclosed on 2026-08-08: someone with access to the PRO DJ LINK network could read files on a linked PC or Mac and on USB/SD media in CDJ/XDJ players. rekordbox was fixed on 2026-11-19. Player firmware followed on 2026-12-10 for the CDJ-3000X (1.83), the CDJ-3000 (3.64) and the RMX-IGNITE (1.09). The CDJ-3000 3.64 release was pulled on 2026-12-18. AlphaTheta says only that it is "encrypting PRO DJ LINK communications". No CVE or JVN ID and no technical details were found.

### Cited Findings
- **2026-08-08, first notice.** A flaw in the PRO DJ LINK function of rekordbox and "certain CDJ/XDJ models". A third party with unauthorised access to the PRO DJ LINK network could view data on a Windows PC or Mac, or on USB/SD cards in a connected CDJ/XDJ. Technical details are withheld until a fix is out, and there were no confirmed cases of damage. — [AlphaTheta notice 2026-08-08](https://alphatheta.com/en/information/important-notice-security-vulnerability-in-pro-dj-link/), [rekordbox.com 2026/08](https://rekordbox.com/en/2026/08/important-notice-security-vulnerability-in-pro-dj-link/)
- **Affected-model list, 2026-08-17 (from AlphaTheta's PDF as reproduced by a dealer):**
  - Affected: CDJ-3000X, CDJ-3000(-W), CDJ-2000NXS2, CDJ-1500X, CDJ-900NXS, XDJ-1000MK2, XDJ-700, XDJ-AZ, XDJ-XZ.
  - "Not affected, security update planned": XDJ-AN, OMNIS-DUO, OPUS-QUAD, XDJ-RX3, XDJ-RX2, XDJ-RR, RMX-IGNITE.
  - **"Not affected, no action required": DJM-A9, DJM-V10, DJM-V10-LF, DJM-V5, DJM-900NXS2, DJS-1000, TSP-16, Stagehand, PRO DJ LINK Bridge.**
  - rekordbox 7.2.17+ and 6.8.7+ were "partially fixed". — [recordcase.de, status 2026-08-17](https://www.recordcase.de/en/pro-dj-link-security-vulnerability-affected-cdj-xdj-and-immediate-measures)
- Digital DJ Tips (updated 2026-08-10) gives the same model list and says mixers are not affected. It does not mention NFS or a CVE. — [Digital DJ Tips](https://www.digitaldjtips.com/alphatheta-reveals-pro-dj-link-security-flaw/)
- **2026-11-19, first update.** Fixes for rekordbox 7 and 6 (Mac/Windows) and for iOS/Android; the page gives no version numbers. Other products were "in progress". — [AlphaTheta update 2026-11-19](https://alphatheta.com/en/information/important-notice-update-security-vulnerability-in-pro-dj-link/). A GitHub issue names rekordbox 7.3.0 as the patched build used in its lab plan. — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- **2026-12-10, second update.** Updates for the CDJ-3000X, CDJ-3000 and RMX-IGNITE, with "this vulnerability addressed by encrypting PRO DJ LINK communications". No update is planned for the CDJ-2000NXS2, CDJ-900NXS, XDJ-1000MK2 and XDJ-700 because of "hardware processing limitations". "All other affected models: coming soon". — [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/), [rekordbox.com 2026/12](https://rekordbox.com/en/2026/12/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- **2026-12-18 addendum.** CDJ-3000 Ver.3.64 was temporarily pulled after reports of tracks not loading in certain setups. Users who have not updated are told not to install it for now, and affected users should contact support. — same two pages
- **Status table as of 2026-12-23 (secondary):**

  | Device | Status |
  |---|---|
  | rekordbox | fixed since 11-19 |
  | CDJ-3000X | fixed with 1.83 |
  | RMX-IGNITE | fixed with 1.09 |
  | CDJ-3000 | fix withdrawn |
  | four old models | will not be fixed |
  | rest | pending |

  — [beatroom](https://beatroom.app/en/news/pro-dj-link-security)
- **CVE/JVN:** none found. The AlphaTheta notices list no CVE, and a search found no JVN entry. — [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- **Vulnerable component (community claim, not confirmed by AlphaTheta):** "the file server each CDJ starts at boot". beat-link uses this unencrypted server for metadata, waveforms and phrase analysis. — [nonspacial/beat-link-trigger-Nonspaced #17](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17). fantuz/prolink #17 calls it the "NFS vulnerability disclosed 2026-08-08". — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- **Firmware itself is now encrypted too.** Starting with CDJ-3000X v1.83, the update file wraps `images.tar.gz` in a signed and encrypted "ATCFW001" container: AES-256-GCM per 4 MiB chunk, key derived with HMAC-SHA256, ECDSA-P256 signature. v1.41 and earlier were plain gzip. The maintainer calls the key "a per-model secret". — [NTSR-Division/cdj3k-emu PR #61 (2026-12-11)](https://github.com/NTSR-Division/cdj3k-emu/pull/61)

### Inferences
- The disclosed risk is file access: NFS/file server and possibly dbserver. AlphaTheta's statement is broader ("PRO DJ LINK communications"), so it is not known whether discovery/keep-alive on 50000, beat on 50001 and status on 50002 are encrypted, or only the file-sharing and metadata channels. The fact that mixers and the Bridge were listed "not affected, no action required" suggests the problem lies in the file-serving devices, not in the broadcast status protocol.
- Because v1.83 firmware is encrypted, the community can no longer easily take firmware apart to reverse-engineer the new link encryption.

### Gaps
- The Vulnerability Response Status page (support.alphatheta.com/en-US/articles/53214453591216) could not be read (403), so the current per-model list and any versions it gives are unverified.
- No cipher, key exchange or scope details from AlphaTheta, and no public packet captures. fantuz/prolink #17 states "No public wire analysis exists yet" and asks for captures.

## CDJ-3000X firmware history, CDJ-3000 3.64 vs 3.22, DJM-V10

### Takeaway
On the CDJ-3000X the security update is **1.83** (December 2026), and it **cannot be downgraded**. **1.41 comes before it**: an ordinary release from around September/October 2026, with plain-gzip firmware and no encryption. For the CDJ-3000, 3.64 (2026-12-10) has the security update but was pulled on 2026-12-18. 3.22 (2026-01-15) is the last version still offered and has no security update. The DJM-V10 is "not affected, no action required".

### Cited Findings
- CDJ-3000X 1.83 is the PRO DJ LINK security update (December 2026) and "cannot be reverted to previous versions". — [savemygig firmware guide](https://www.savemygig.com/knowledge/pioneer-dj/firmware); [beatroom](https://beatroom.app/en/news/pro-dj-link-security); [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- CDJ-3000X 1.41 is an official release (CDJ3000Xv141.zip, about 149 MB). One driver index gives its publication date as 2026-09-29, but its own metadata conflicts, so the date is uncertain. — [touslesdrivers](https://www.touslesdrivers.com/index.php?v_page=23&v_code=87186). A community post says 1.40 introduced OTA updates and 1.41 followed. — [community.pioneerdj.com](https://community.pioneerdj.com/hc/en-us/community/posts/63094682111897-3000X-OTA-firmware-update-not-working)
- v1.40 and v1.41 use the old plain-gzip format, and v1.83 is the first ATCFW001 container. This is consistent with 1.41 being older than the security update. — [cdj3k-emu PR #61](https://github.com/NTSR-Division/cdj3k-emu/pull/61)
- No official CDJ-3000X change-history PDF for 1.83 was reachable: the guessed URL redirects, and the software page redirects to the blocked support.alphatheta.com. AlphaTheta's notices link the firmware but give no version number. — [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- **CDJ-3000:**
  - 3.22 (2026-01-15) is the last version not pulled. If a player is on 3.20 or 3.22, leave it there.
  - 3.64 (2026-12-10) is the security update. It was pulled on 2026-12-18 after tracks failed to load, and it cannot be downgraded. If a 3.64 unit loads tracks, stay on it.
  - 3.30 was withdrawn earlier because of playlist and OneLibrary problems.
  — [savemygig](https://www.savemygig.com/knowledge/pioneer-dj/firmware); [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/); [Pioneer DJ 3.22 news 2026-01-15](https://www.pioneerdj.com/en-us/news/2026/cdj-3000-firmware-update-322/)
- **DJM-V10:** listed "not affected, no action required". — [recordcase.de](https://www.recordcase.de/en/pro-dj-link-security-vulnerability-affected-cdj-xdj-and-immediate-measures). Firmware notes (1.16+ recommended, 1.12 fixed audio cut-out with CDJ-3000 over PRO DJ LINK) contain nothing about security. — [savemygig](https://www.savemygig.com/knowledge/pioneer-dj/firmware)

### Inferences
- A rig with CDJ-3000X on 1.41 and a CDJ-3000 on 3.22 has **no** encryption. Both are pre-patch, so PRO DJ LINK traffic should behave as it always has, and the encryption is not the cause of any problem on such a rig.
- A rig with the CDJ-3000X on 1.83 and the CDJ-3000 on 3.22 would be a mixed patched/unpatched setup: the 3000X units would show the "Unencrypted connection" screen for the CDJ-3000.

### Gaps
- Exact release date and changelog of CDJ-3000X 1.41 and 1.83, and whether any version between them exists. The official change history could not be read.

## The "Unencrypted connection" screen: behaviour, data flow, legacy setting

### Takeaway
Officially, a patched CDJ "may" show an "Unencrypted connection" confirmation screen when it sees a device without the update, and the user should check that the model name and player number shown are expected. For rekordbox, AlphaTheta documents what each choice does: OK means it works as before but unprotected; Cancel means **file sharing is disabled** and the prompt comes back at the next connection. No equivalent documentation was found for the CDJ, and no one has published whether status/beat packets keep flowing either way.

### Cited Findings
- CDJ: "if your CDJ detects a device on PRO DJ LINK that does not support this security update, an 'Unencrypted connection' confirmation screen may appear". The user should check the model name and player number. — [AlphaTheta second update](https://alphatheta.com/en/information/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- rekordbox: **OK** means "PRO DJ LINK works as before, but the connection isn't protected". **Cancel** means "file sharing over PRO DJ LINK is disabled", so tracks cannot be loaded from rekordbox, and the screen reappears at the next connection. An unrecognised name means: press Cancel and look for unexpected devices. — [AlphaTheta update 2026-11-19](https://alphatheta.com/en/information/important-notice-update-security-vulnerability-in-pro-dj-link/)
- Patched rekordbox "asks before sharing with unpatched devices". — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- A secondary article claims a mixed setup (patched CDJ-3000 plus unpatched XDJ-1000MK2) makes "the entire network default to an unencrypted state". It cites no source. — [AIDJSets 2026-12-11](https://aidjsets.com/blog/alphatheta-s-december-2026-firmware-fixes-critical-pro-dj-link-flaw)
- Beat Link Trigger announces itself twice (as a virtual player and as the PRO DJ LINK Bridge identity for DJM data), so both identities may trigger the screen. "Unknown: whether data still flows after the user confirms." Status, beat and extended status "might also be affected (unconfirmed)". — [nonspacial/beat-link-trigger-Nonspaced #17 (2026-12-10)](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17)

### Inferences
- By analogy with rekordbox, the CDJ prompt most likely gates **file sharing** (NFS/dbserver: metadata, waveforms, track loading). That would mean status on 50002 and beat on 50001 still flow. This is unconfirmed speculation.
- If an unconfirmed or cancelled prompt blocks dbserver/NFS for a virtual CDJ, the expected symptom is that status and beat still arrive but metadata and waveform queries fail. Third-party tools could then match tracks wrongly or not at all, and could keep showing old data for a deck.

### Gaps
- No source documents what the CDJ does if nobody confirms the prompt, or whether a persistent "allow unencrypted devices" setting exists. Neither appears in the notices read.
- No captures showing whether 50001/50002 broadcasts from a 1.83 player are still plaintext.

## Bridge, rekordbox, ShowKontrol, Resolume/TCNet, SoundSwitch; Bridge showing amber devices

### Takeaway
Only rekordbox got a documented compatibility/security update (2026-11-19). The PRO DJ LINK Bridge was listed in August as "not affected, no action required". No Bridge, ShowKontrol/TCNet, Resolume or SoundSwitch update for the encryption was found. No reports of the Bridge showing devices in amber or yellow were found. Deep Symmetry (beat-link) had published nothing as of mid-December.

### Cited Findings
- PRO DJ LINK Bridge: "Not affected, no action required" (status 2026-08-17). — [recordcase.de](https://www.recordcase.de/en/pro-dj-link-security-vulnerability-affected-cdj-xdj-and-immediate-measures)
- The December notices do not mention the Bridge, third-party devices, ShowKontrol, TCNet or lighting. — [rekordbox.com second update](https://rekordbox.com/en/2026/12/important-notice-second-update-on-our-response-to-the-pro-dj-link-vulnerability/)
- "Deep Symmetry has not published anything yet." The fork's decision is "do not update the four CDJ-3000X" and run the rig on a private network instead. Planned test: update one deck and capture keep-alives, status (0x0a), beats, precise position, dbserver/NFS and the prompt. — [nonspacial/beat-link-trigger-Nonspaced #17](https://github.com/nonspacial/beat-link-trigger-Nonspaced/issues/17)
- fantuz/prolink added detection that counts "undecodable datagrams" per source on 50000-50002, as a probe for encrypted traffic. Captures from 3.64/1.83 are still needed. — [fantuz/prolink #17](https://github.com/fantuz/prolink/issues/17)
- No search result mentioned TCNet or ShowKontrol traffic being encrypted, or a Bridge update. — searches of 2026-12-30, with no primary source found

### Inferences
- If the Bridge shows CDJs in amber, there is no documented link to the encryption update. Other causes, such as a player-number clash, a virtual CDJ using the same number, or an incomplete handshake, are at least as likely.

### Gaps
- No primary statements from TC Supply (ShowKontrol/TCNet), Resolume or SoundSwitch on compatibility with 1.83/3.64.
- No community.pioneerdj.com threads about the Bridge and encryption were found or readable.
