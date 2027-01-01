//! Pro DJ Link (`docs/prodjlink-notes.md`). Two uses: with TCNet, only for what the Bridge withholds (the beat grid
//! and waveforms of a loaded track); as its own source ([`direct`]), for everything, without the Bridge.
//! The players' file servers only answer devices that announce themselves, so while a track is fetched (and a
//! minute after; all the time for the direct source) we send keep-alives as player [`player()`] (a setting, 6 by
//! default). The track is looked up by its
//! rekordbox ID in the `export.pdb` on the players' USB/SD media; its analysis files (`ANLZ0000.*`) beside it hold
//! the beat grid and the waveforms. Beat Link's crate-digger reads the media the same way.

pub mod anlz;
pub mod bridge;
pub mod diag;
pub mod direct;
mod nfs;
pub mod packets;
pub mod pdb;

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio_util::sync::CancellationToken;

use crate::net;

/// Our player number on the network unless set otherwise: it must be free (CDJ-3000 networks use 1..6).
pub const DEFAULT_PLAYER: u8 = 6;
static PLAYER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(DEFAULT_PLAYER);

/// Highest number we announce as. Real players use 1..6; software often 7..15 (Beat Link takes 7), which never
/// collides with a player. Whether the players' file servers answer above 6 is not checked yet.
pub const MAX_PLAYER: u8 = 15;

/// The player number we announce as (1..15).
pub fn player() -> u8 {
    PLAYER.load(Ordering::Relaxed)
}

/// Bytes 0x21 and 0x35 of our keep-alive, `(0x21, 0x35)`, packed as `0x21 << 8 | 0x35`. Default: Beat Link's
/// (02, 64). Tested at the venue on 2026-12-31 (djm-probe): with it, three CDJ-3000X (fw 1.41) and a CDJ-3000
/// (fw 3.22) all sent us their status, as player 6 and as 7; with the CDJ-3000X's own layout (03, e4) only the
/// CDJ-3000 did. The others stay selectable for diagnostics.
static LAYOUT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0x0264);

/// The keep-alive layouts to try, by name: (name, 0x21, 0x35).
pub const LAYOUTS: [(&str, u8, u8); 4] = [
    ("3000x", 0x03, 0xe4),
    ("beatlink", 0x02, 0x64),
    ("03-64", 0x03, 0x64),
    ("02-e4", 0x02, 0xe4),
];

/// The keep-alive layout in use (its name in [`LAYOUTS`]).
pub fn layout() -> &'static str {
    let v = LAYOUT.load(Ordering::Relaxed);
    LAYOUTS
        .iter()
        .find(|(_, a, b)| (u16::from(*a) << 8 | u16::from(*b)) == v)
        .map_or("3000x", |l| l.0)
}

/// Chooses the keep-alive layout by name; false if unknown. The next keep-alive uses it.
pub fn set_layout(name: &str) -> bool {
    let Some(&(_, a, b)) = LAYOUTS.iter().find(|l| l.0 == name) else {
        return false;
    };
    LAYOUT.store(u16::from(a) << 8 | u16::from(b), Ordering::Relaxed);
    log::info!("Pro DJ Link: keep-alive layout {name} (byte 0x21 = {a:02x}, 0x35 = {b:02x})");
    true
}

/// The direct source announces as the PRO DJ LINK Bridge (default), not as player [`player()`]: then the DJM sends
/// us its channel faders too (`bridge`). Fetching for TCNet always announces as a player (the real Bridge runs
/// there).
static AS_BRIDGE: AtomicBool = AtomicBool::new(true);

/// Whether the direct source announces as the Bridge.
pub fn as_bridge() -> bool {
    AS_BRIDGE.load(Ordering::Relaxed)
}

/// Announce the direct source as the Bridge (`true`) or as player [`player()`].
pub fn set_as_bridge(on: bool) {
    AS_BRIDGE.store(on, Ordering::Relaxed);
}

/// Sets the player number (clamped to 1..15); the next keep-alive uses it.
pub fn set_player(n: u8) {
    PLAYER.store(n.clamp(1, MAX_PLAYER), Ordering::Relaxed);
}
const PORT: u16 = 50000;
const MAGIC: &[u8; 10] = b"Qspt1WmJOL";
const KEEP_ALIVE: u8 = 0x06;
const CONFLICT: u8 = 0x08;
const KEEP_ALIVE_LEN: usize = 0x36;
const NAME: &str = "SEQ-DECKS";
const EVERY: Duration = Duration::from_millis(1500);
/// How long we stay announced after the last fetch.
const LINGER: Duration = Duration::from_secs(60);
/// The players answer once they have seen our keep-alives for a moment.
const SETTLE: Duration = Duration::from_millis(2500);
/// A media's track list is read again after this, or at once if a track is missing from an older copy.
const PDB_AGE: Duration = Duration::from_secs(600);
const PDB_RECHECK: Duration = Duration::from_secs(20);
/// Media slots on a player's file server: USB, SD.
const SLOTS: [(&str, &str); 2] = [("/C/", "USB"), ("/B/", "SD")];

/// The file server export and name of a status packet's slot (3 USB, 2 SD); None for others (CD, streaming, …).
pub fn slot_path(slot: u8) -> Option<(&'static str, &'static str)> {
    match slot {
        3 => Some(SLOTS[0]),
        2 => Some(SLOTS[1]),
        _ => None,
    }
}

/// A device seen in keep-alives.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub number: u8,
    pub name: String,
    pub ip: Ipv4Addr,
    /// A player (not a mixer or software).
    pub player: bool,
}

/// A keep-alive's device (type 0x06, 54 bytes): name 0x0c, number 0x24, IP 0x2c, kind 0x34 (1 player, 2/3 mixer).
pub fn parse_keep_alive(b: &[u8]) -> Option<Device> {
    if b.len() < KEEP_ALIVE_LEN || &b[..10] != MAGIC || b[0x0a] != KEEP_ALIVE {
        return None;
    }
    let name = b[0x0c..0x20]
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect();
    Some(Device {
        number: b[0x24],
        name,
        ip: Ipv4Addr::new(b[0x2c], b[0x2d], b[0x2e], b[0x2f]),
        player: b[0x34] == 1,
    })
}

/// Our keep-alive, in the layout the CDJ-3000(X) players send (seen on the network): 0x21 = 3, 0x34 = 1 (player),
/// 0x35 = 0xe4. The docs warn that numbers 5 and 6 on a CDJ-3000 network need the CDJ-3000 variant.
pub fn keep_alive(number: u8, mac: [u8; 6], ip: Ipv4Addr, peers: u8) -> Vec<u8> {
    let mut b = vec![0u8; KEEP_ALIVE_LEN];
    b[..10].copy_from_slice(MAGIC);
    b[0x0a] = KEEP_ALIVE;
    b[0x0c..0x0c + NAME.len()].copy_from_slice(NAME.as_bytes());
    let layout = LAYOUT.load(Ordering::Relaxed);
    b[0x20] = 0x01;
    b[0x21] = (layout >> 8) as u8;
    b[0x22..0x24].copy_from_slice(&(KEEP_ALIVE_LEN as u16).to_be_bytes());
    b[0x24] = number;
    b[0x25] = 0x01;
    b[0x26..0x2c].copy_from_slice(&mac);
    b[0x2c..0x30].copy_from_slice(&ip.octets());
    b[0x30] = peers;
    b[0x34] = 0x01;
    b[0x35] = layout as u8;
    b
}

/// The local interface on `peer`'s subnet: address, MAC, broadcast address.
fn interface_for(peer: Ipv4Addr) -> Option<(Ipv4Addr, [u8; 6], Ipv4Addr)> {
    netdev::get_interfaces().into_iter().find_map(|i| {
        let mac = i.mac_addr?.octets();
        i.ipv4.iter().find_map(|n| {
            let (ip, mask) = (n.addr(), n.netmask());
            let m = u32::from(mask);
            (u32::from(ip) & m == u32::from(peer) & m && !ip.is_loopback())
                .then(|| (ip, mac, net::broadcast_of(ip, mask)))
        })
    })
}

/// The track a deck has loaded, as TCNet tells it.
pub struct Want<'a> {
    pub id: u32,
    /// Empty if not known.
    pub title: &'a str,
    /// 0 if not known.
    pub length_s: f64,
}

impl Want<'_> {
    /// The ID, and the title and length where known (the database keeps whole seconds).
    pub fn matches(&self, t: &pdb::Track) -> bool {
        t.id == self.id
            && (self.title.trim().is_empty()
                || t.title.trim().eq_ignore_ascii_case(self.title.trim()))
            && (self.length_s <= 0.0 || (t.duration as f64 - self.length_s).abs() <= 2.0)
    }
}

struct Media {
    read: Instant,
    tracks: Arc<Vec<pdb::Track>>,
}

/// What the media had for a track.
pub struct Found {
    pub track: pdb::Track,
    pub analysis: anlz::Analysis,
    /// `player 2 USB`.
    pub from: String,
}

pub struct ProLink {
    sock: UdpSocket,
    devices: Mutex<HashMap<Ipv4Addr, (Device, Instant)>>,
    announce_until: Mutex<Option<Instant>>,
    announcing_since: Mutex<Option<Instant>>,
    /// Announce all the time (the direct source: the players send their status only to announced devices).
    hold: AtomicBool,
    /// Announcing as the Bridge (the direct source sets it from [`as_bridge()`]).
    bridge: AtomicBool,
    /// While announcing: when we started (the Bridge's join counts from it), the join's next step, the last
    /// keep-alive, and our address (to skip our own packets).
    joined: Mutex<(Option<Instant>, usize, Option<Instant>)>,
    our_ip: Mutex<Option<Ipv4Addr>>,
    /// Players that echo our number in a second keep-alive (logged once).
    echoes: Mutex<std::collections::HashSet<Ipv4Addr>>,
    /// Packet diagnostics (on while the direct source runs).
    pub diag: diag::Diag,
    media: tokio::sync::Mutex<HashMap<(Ipv4Addr, &'static str), Media>>,
}

impl ProLink {
    /// Listens for devices on port 50000 (shared with the PRO DJ LINK Bridge and other DJ software) until `stop`.
    pub fn start(stop: &CancellationToken) -> Option<Arc<ProLink>> {
        let sock = match net::udp(PORT, true, None) {
            Ok(s) => s,
            Err(e) => {
                log::warn!(
                    "Pro DJ Link: can't listen on port {PORT} ({e}); no waveforms from the players"
                );
                return None;
            }
        };
        let pl = Arc::new(ProLink {
            sock,
            devices: Mutex::new(HashMap::new()),
            announce_until: Mutex::new(None),
            announcing_since: Mutex::new(None),
            hold: AtomicBool::new(false),
            bridge: AtomicBool::new(false),
            joined: Mutex::new((None, 0, None)),
            our_ip: Mutex::new(None),
            echoes: Mutex::new(Default::default()),
            diag: diag::Diag::default(),
            media: tokio::sync::Mutex::new(HashMap::new()),
        });
        let (me, stop) = (pl.clone(), stop.clone());
        tokio::spawn(async move { me.run(stop).await });
        Some(pl)
    }

    async fn run(&self, stop: CancellationToken) {
        let mut buf = [0u8; 4096];
        // Fine enough for the Bridge's join (claims 0.31 s apart); keep-alives go out when due.
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                r = self.sock.recv_from(&mut buf) => {
                    let Ok((n, from)) = r else { continue };
                    self.diag.packet(PORT, from, &buf[..n]);
                    self.on_packet(&buf[..n]);
                }
                _ = tick.tick() => self.tick().await,
            }
        }
    }

    fn on_packet(&self, b: &[u8]) {
        let me = player();
        if b.len() > 0x24 && &b[..10] == MAGIC && b[0x0a] == CONFLICT && b[0x24] == me {
            log::warn!("Pro DJ Link: another device says player {me} is taken");
            return;
        }
        let Some(d) = parse_keep_alive(b) else { return };
        if d.name == NAME || Some(d.ip) == *self.our_ip.lock().unwrap() {
            return; // our own keep-alive
        }
        let mut all = self.devices.lock().unwrap();
        // A CDJ-3000X (fw 1.41) also sends a keep-alive with our player number from its own address (seen at the
        // venue, 2026-12-31; what for is not known). Not a device of its own, and not a conflict.
        let echo = !self.bridge.load(Ordering::Relaxed)
            && d.number == me
            && all.get(&d.ip).is_some_and(|(o, _)| o.number != me);
        if echo {
            if self.echoes.lock().unwrap().insert(d.ip) {
                log::info!(
                    "Pro DJ Link: {} at {} also announces our number {me} (an echo; ignored)",
                    d.name,
                    d.ip
                );
            }
            return;
        }
        if !all.contains_key(&d.ip) {
            log::info!("Pro DJ Link: {} (device {}) at {}", d.name, d.number, d.ip);
            if d.number == me {
                log::warn!(
                    "Pro DJ Link: {} uses player number {me}, which we announce as while fetching",
                    d.name
                );
            }
        }
        all.insert(d.ip, (d, Instant::now()));
        all.retain(|_, (_, seen)| seen.elapsed() < Duration::from_secs(10));
    }

    async fn tick(&self) {
        let until = *self.announce_until.lock().unwrap();
        let on = self.hold.load(Ordering::Relaxed) || until.is_some_and(|u| Instant::now() < u);
        if !on {
            *self.joined.lock().unwrap() = (None, 0, None);
            if self.announcing_since.lock().unwrap().take().is_some() {
                log::info!("Pro DJ Link: stopped announcing");
            }
            return;
        }
        self.send_announce().await;
    }

    /// Announce as the Bridge or as a player, whichever is set: switching starts over (the Bridge's join first).
    pub fn set_bridge(&self, on: bool) {
        if self.bridge.swap(on, Ordering::Relaxed) != on {
            *self.joined.lock().unwrap() = (None, 0, None);
            log::info!(
                "Pro DJ Link: announcing as {}",
                if on {
                    "the PRO DJ LINK Bridge".to_owned()
                } else {
                    format!("player {}", player())
                }
            );
        }
    }

    pub fn is_bridge(&self) -> bool {
        self.bridge.load(Ordering::Relaxed)
    }

    async fn send(&self, b: &[u8], to: Ipv4Addr) {
        self.diag.sent(PORT, (to, PORT).into(), b);
        if let Err(e) = self.sock.send_to(b, (to, PORT)).await {
            if self.diag.on() {
                log::warn!("diag: keep-alive to {to}:{PORT} failed: {e}");
            }
        }
    }

    async fn send_announce(&self) {
        let (peer, peers) = {
            let all = self.devices.lock().unwrap();
            let p = all.values().find(|(d, _)| d.player).map(|(d, _)| d.ip);
            (p, all.len() as u8 + 1)
        };
        let Some((ip, mac, bcast)) = peer.and_then(interface_for) else {
            return;
        };
        *self.our_ip.lock().unwrap() = Some(ip);
        let bridge = self.bridge.load(Ordering::Relaxed);
        let now = Instant::now();
        let (packets, keep_alive_due) = {
            let mut j = self.joined.lock().unwrap();
            let since = *j.0.get_or_insert(now);
            let mut packets = Vec::new();
            if bridge {
                let (next, due) = bridge::join_due(j.1, now - since, ip, mac);
                j.1 = next;
                packets = due;
            }
            let (first, every) = if bridge {
                (bridge::FIRST_KEEP_ALIVE, bridge::EVERY)
            } else {
                (Duration::ZERO, EVERY)
            };
            let due = now - since >= first && j.2.is_none_or(|t| now - t >= every);
            if due {
                j.2 = Some(now);
            }
            (packets, due)
        };
        for p in packets {
            self.send(&p, bcast).await;
        }
        if keep_alive_due {
            let b = if bridge {
                bridge::keep_alive(ip, mac, peers)
            } else {
                keep_alive(player(), mac, ip, peers)
            };
            self.send(&b, bcast).await;
        }
    }

    /// Stay announced all the time (`true`), or only while fetching.
    pub fn hold(&self, on: bool) {
        self.hold.store(on, Ordering::Relaxed);
        if on {
            let mut s = self.announcing_since.lock().unwrap();
            if s.is_none() {
                log::info!(
                    "Pro DJ Link: announcing as {}",
                    if self.is_bridge() {
                        "the PRO DJ LINK Bridge".to_owned()
                    } else {
                        format!("player {}", player())
                    }
                );
                *s = Some(Instant::now());
            }
        }
    }

    /// Every device seen in the last 10 s (players, mixer, software), by number.
    pub fn devices(&self) -> Vec<Device> {
        let mut v: Vec<Device> = self
            .devices
            .lock()
            .unwrap()
            .values()
            .filter(|(_, seen)| seen.elapsed() < Duration::from_secs(10))
            .map(|(d, _)| d.clone())
            .collect();
        v.sort_by_key(|d| d.number);
        v
    }

    pub fn players(&self) -> Vec<Device> {
        let mut v: Vec<Device> = self
            .devices
            .lock()
            .unwrap()
            .values()
            .filter(|(d, _)| d.player)
            .map(|(d, _)| d.clone())
            .collect();
        v.sort_by_key(|d| d.number);
        v
    }

    /// Announces us (if not already) and waits until the players have seen us.
    async fn announce(&self) {
        *self.announce_until.lock().unwrap() = Some(Instant::now() + LINGER);
        let since = {
            let mut s = self.announcing_since.lock().unwrap();
            if s.is_none() {
                log::info!(
                    "Pro DJ Link: announcing as player {} to read the players' track analysis",
                    player()
                );
            }
            *s.get_or_insert_with(Instant::now)
        };
        let waited = since.elapsed();
        if waited < SETTLE {
            self.send_announce().await;
            tokio::time::sleep(SETTLE - waited).await;
        }
    }

    /// The analysis of track `id` from the players' media, `player` first. rekordbox IDs are per media, so the
    /// title and the length (seconds), where known (empty, 0 if not), must match too.
    pub async fn track(&self, player: u8, id: u32, title: &str, length_s: f64) -> Option<Found> {
        let mut players = self.players();
        if players.is_empty() || id == 0 {
            return None;
        }
        players.sort_by_key(|d| d.number != player);
        self.announce().await;
        let mut media = self.media.lock().await;
        for p in &players {
            for (slot, slot_name) in SLOTS {
                let want = Want {
                    id,
                    title,
                    length_s,
                };
                let Some(t) = self.find(&mut media, p.ip, slot, &want).await else {
                    continue;
                };
                let from = format!("player {} {slot_name}", p.number);
                let analysis = self.analysis(p.ip, slot, &t).await;
                return Some(Found {
                    track: t,
                    analysis,
                    from,
                });
            }
        }
        None
    }

    /// The database row of track `id` on player `number`'s media `slot` (status packet codes). No title check: the
    /// status says exactly where the track is.
    pub async fn meta_on(&self, number: u8, slot: u8, id: u32) -> Option<pdb::Track> {
        let (path, _) = slot_path(slot)?;
        let ip = self.players().into_iter().find(|d| d.number == number)?.ip;
        self.announce().await;
        let mut media = self.media.lock().await;
        let want = Want {
            id,
            title: "",
            length_s: 0.0,
        };
        self.find(&mut media, ip, path, &want).await
    }

    /// The analysis of track `id` on player `number`'s media `slot`.
    pub async fn track_on(&self, number: u8, slot: u8, id: u32) -> Option<Found> {
        let (path, slot_name) = slot_path(slot)?;
        let ip = self.players().into_iter().find(|d| d.number == number)?.ip;
        let t = self.meta_on(number, slot, id).await?;
        let analysis = self.analysis(ip, path, &t).await;
        Some(Found {
            track: t,
            analysis,
            from: format!("player {number} {slot_name}"),
        })
    }

    async fn find(
        &self,
        media: &mut HashMap<(Ipv4Addr, &'static str), Media>,
        ip: Ipv4Addr,
        slot: &'static str,
        want: &Want<'_>,
    ) -> Option<pdb::Track> {
        let same = |t: &pdb::Track| want.matches(t);
        let stale = media.get(&(ip, slot)).is_none_or(|m| {
            let age = m.read.elapsed();
            age > PDB_AGE || (age > PDB_RECHECK && !m.tracks.iter().any(same))
        });
        if stale {
            let tracks = match self.read_pdb(ip, slot).await {
                Ok(t) => t,
                Err(e) => {
                    log::debug!("Pro DJ Link: {ip} {slot}: {e}");
                    Vec::new()
                }
            };
            media.insert(
                (ip, slot),
                Media {
                    read: Instant::now(),
                    tracks: Arc::new(tracks),
                },
            );
        }
        media
            .get(&(ip, slot))?
            .tracks
            .iter()
            .find(|t| same(t))
            .cloned()
    }

    async fn read_pdb(&self, ip: Ipv4Addr, slot: &str) -> Result<Vec<pdb::Track>, String> {
        read_tracks(ip, slot).await
    }

    async fn analysis(&self, ip: Ipv4Addr, slot: &str, t: &pdb::Track) -> anlz::Analysis {
        read_analysis(ip, slot, t).await
    }
}

/// The tracks in `export.pdb` on a player's medium (`slot`: "/C/" USB, "/B/" SD), read over NFS. Doesn't announce
/// anything on Pro DJ Link (the app announces first, see [`ProLink::track`]); also for test tools.
pub async fn read_tracks(ip: Ipv4Addr, slot: &str) -> Result<Vec<pdb::Track>, String> {
    let mut c = nfs::Client::connect(ip).await.map_err(|e| e.to_string())?;
    let root = c.mount(slot).await.map_err(|e| format!("mount: {e}"))?;
    let fh = c
        .open(&root, "/PIONEER/rekordbox/export.pdb")
        .await
        .map_err(|e| format!("export.pdb: {e}"))?;
    let b = c
        .read_all(&fh)
        .await
        .map_err(|e| format!("export.pdb: {e}"))?;
    let t = pdb::tracks(&b)?;
    log::info!(
        "Pro DJ Link: {ip} {slot}: export.pdb with {} tracks",
        t.len()
    );
    Ok(t)
}

/// A track's analysis files (.DAT, .EXT, .2EX) on a player's medium, read over NFS (see [`read_tracks`]).
pub async fn read_analysis(ip: Ipv4Addr, slot: &str, t: &pdb::Track) -> anlz::Analysis {
    let mut files = Vec::new();
    if let Ok(mut c) = nfs::Client::connect(ip).await {
        if let Ok(root) = c.mount(slot).await {
            let base = t
                .analyze_path
                .strip_suffix(".DAT")
                .unwrap_or(&t.analyze_path)
                .to_owned();
            for ext in [".DAT", ".EXT", ".2EX"] {
                let path = format!("{base}{ext}");
                match c.open(&root, &path).await {
                    Ok(fh) => match c.read_all(&fh).await {
                        Ok(b) => files.push(b),
                        Err(e) => log::info!("Pro DJ Link: {path}: {e}"),
                    },
                    Err(e) => log::debug!("Pro DJ Link: {path}: {e}"),
                }
            }
        }
    }
    let refs: Vec<&[u8]> = files.iter().map(Vec::as_slice).collect();
    anlz::analyse(&refs, t.duration as f64)
}

/// The analysis as the decks show it: beat grid markers (downbeats on multiples of 4), waveforms, the analysed
/// tempo. `length_s`: the track's length (0: the database's). None if the media holds no analysis.
pub fn track_info(key: &str, f: Found, length_s: f64) -> Option<crate::model::TrackInfo> {
    use crate::model::{Grid, Marker, TrackInfo};
    let a = f.analysis;
    if a.overview.is_none() && a.beats.is_empty() {
        return None;
    }
    let down = a.beats.iter().position(|b| b.in_bar == 1).unwrap_or(0) as i64;
    let markers: Vec<Marker> = a
        .beats
        .iter()
        .enumerate()
        .map(|(i, b)| Marker {
            seconds: b.ms as f64 / 1000.0,
            beat: i as i64 - down,
        })
        .collect();
    let bpm = match (markers.first(), markers.last()) {
        (Some(a), Some(b)) if b.seconds > a.seconds => {
            60.0 * (b.beat - a.beat) as f64 / (b.seconds - a.seconds)
        }
        _ => a.beats.first().map_or(0.0, |b| b.bpm100 as f64 / 100.0),
    };
    Some(TrackInfo {
        key: key.to_owned(),
        title: f.track.title,
        artist: f.track.artist,
        length_s: if length_s > 0.0 {
            length_s
        } else {
            f.track.duration as f64
        },
        bpm,
        overview: a.overview,
        detail: a.detail,
        grid: (markers.len() >= 2).then_some(Grid { markers }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CDJ_3000X: &str = "5173707431576d4a4f4c060043444a2d333030305800000000000000000000000103003602012497ed389a15c0a8b2280400000001e4";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn keep_alive_has_the_players_layout() {
        let mac = [0x9c, 0x69, 0xd3, 0xc9, 0xf6, 0xb1];
        let ip = Ipv4Addr::new(192, 168, 178, 37);
        // A captured CDJ-3000X keep-alive with our name, number, MAC and IP put in, and the default layout's
        // bytes 0x21 / 0x35 (Beat Link's, not the player's own).
        let mut want = bytes(CDJ_3000X);
        want[0x21] = 0x02;
        want[0x35] = 0x64;
        want[0x0c..0x20].fill(0);
        want[0x0c..0x0c + NAME.len()].copy_from_slice(NAME.as_bytes());
        want[0x24] = 6;
        want[0x26..0x2c].copy_from_slice(&mac);
        want[0x2c..0x30].copy_from_slice(&ip.octets());
        let b = keep_alive(6, mac, ip, 4);
        assert_eq!(b, want);
        // Diagnostics: other layouts change only 0x21 and 0x35 (here, not in a test of its own: a global).
        assert_eq!(layout(), "beatlink");
        assert!(set_layout("3000x") && !set_layout("nope"));
        assert_eq!(layout(), "3000x");
        let other = keep_alive(6, mac, ip, 4);
        assert!(set_layout("beatlink"));
        assert_eq!((other[0x21], other[0x35]), (0x03, 0xe4));
        let diff: Vec<usize> = (0..b.len()).filter(|&i| b[i] != other[i]).collect();
        assert_eq!(diff, [0x21, 0x35]);
        let d = parse_keep_alive(&b).unwrap();
        assert_eq!(
            d,
            Device {
                number: 6,
                name: NAME.into(),
                ip,
                player: true
            }
        );
    }

    #[test]
    fn a_track_matches_by_id_title_and_length() {
        let t = pdb::Track {
            id: 78,
            title: "Namatik (Original Mix)".into(),
            artist: String::new(),
            duration: 479,
            analyze_path: String::new(),
        };
        let w = |id, title, length_s| Want {
            id,
            title,
            length_s,
        };
        assert!(w(78, "", 0.0).matches(&t));
        assert!(w(78, "namatik (original mix) ", 479.5).matches(&t));
        assert!(!w(77, "", 0.0).matches(&t));
        assert!(
            !w(78, "Groovy Filth", 0.0).matches(&t),
            "same ID on another stick"
        );
        assert!(!w(78, "", 422.0).matches(&t), "same ID, other length");
    }

    #[test]
    fn keep_alive_of_a_real_player() {
        let b = bytes(CDJ_3000X);
        let d = parse_keep_alive(&b).unwrap();
        assert_eq!(
            d,
            Device {
                number: 2,
                name: "CDJ-3000X".into(),
                ip: Ipv4Addr::new(192, 168, 178, 40),
                player: true
            }
        );
        assert!(parse_keep_alive(&b[..40]).is_none());
    }
}
