//! "Pro DJ Link direct": the decks straight from the Pioneer players and mixer, without the PRO DJ LINK Bridge
//! (`docs/prodjlink-notes.md`). We announce ourselves all the time, as the PRO DJ LINK Bridge (default,
//! `super::bridge`: then the DJM sends us its channel faders too) or as player [`super::player()`]; the players
//! send us their status (port 50002: track, source player and slot, play state, tempo, master). The CDJ-3000s
//! broadcast their playhead every 30 ms (port 50001), the mixer which channels are on air. Title, artist, beat grid
//! and waveforms come from the players' media (export.pdb and ANLZ files), as with TCNet.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::packets::{self, CdjStatus, BEAT_PORT, STATUS_PORT};
use super::{pdb, player, slot_path, ProLink};
use crate::model::*;
use crate::net;

/// A player without status for this long is taken as gone.
const GONE: Duration = Duration::from_secs(5);
/// On-air flags without news for this long are dropped (the mixer left).
const ON_AIR_STALE: Duration = Duration::from_secs(5);
/// A track's analysis is waited for this long.
const FETCH: Duration = Duration::from_secs(40);
/// The diagnostics' count summary comes this often.
pub const SUMMARY: Duration = Duration::from_secs(10);

/// The hub's key of a track: where it is (source player, slot) and its rekordbox ID. Only rekordbox tracks on USB
/// or SD have one (the analysis is read from there).
pub fn track_key(s: &CdjStatus) -> Option<String> {
    (s.track_type == 1 && s.rekordbox_id != 0 && slot_path(s.slot).is_some())
        .then(|| format!("pdl:{}:{}:{}", s.source, s.slot, s.rekordbox_id))
}

fn parse_key(key: &str) -> Option<(u8, u8, u32)> {
    let mut p = key.strip_prefix("pdl:")?.split(':');
    let r = (
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    );
    p.next().is_none().then_some(r)
}

struct Deck {
    status: CdjStatus,
    seen: Instant,
    /// From the position packets (whole seconds; 0: none yet).
    length_s: u32,
    /// When a usable position packet last came (only as a player: to a Bridge they come scrambled).
    precise: Option<Instant>,
    /// The playhead from the beat counter and the beat grid, while there are no position packets.
    head: Option<Playhead>,
}

impl Deck {
    fn new(status: CdjStatus) -> Self {
        Deck {
            status,
            seen: Instant::now(),
            length_s: 0,
            precise: None,
            head: None,
        }
    }
    fn precise_fresh(&self) -> bool {
        self.precise.is_some_and(|t| t.elapsed() < PRECISE_STALE)
    }
}

/// Position packets without news for this long: the playhead comes from the beat grid again.
const PRECISE_STALE: Duration = Duration::from_secs(1);
/// The playhead from the grid is sent this often while a deck plays.
const HEAD_EVERY: Duration = Duration::from_millis(50);

/// The playhead as beat-link's TimeFinder works it out without position packets: the status counts the beats
/// (beat N is the grid's Nth beat), a beat packet marks the moment a beat starts, and between beats the track time
/// moves on with the pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Playhead {
    /// The beat counter (1: the grid's first beat).
    beat: u32,
    /// Track seconds at `at`.
    seconds: f64,
    at: Instant,
    playing: bool,
    pitch: f64,
    /// The next beat's time: the playhead does not run past it before that beat is seen.
    next: Option<f64>,
}

impl Playhead {
    fn seconds_at(&self, now: Instant) -> f64 {
        if !self.playing {
            return self.seconds;
        }
        let s = self.seconds
            + now.saturating_duration_since(self.at).as_secs_f64() * self.pitch.max(0.0);
        self.next.map_or(s, |n| s.min(n.max(self.seconds)))
    }

    /// A status: the same beat goes on; another one (seek, cue, loop, the next beat) starts there. A status one beat
    /// behind a beat packet just taken is late, not a jump back.
    fn follow(
        prev: Option<Playhead>,
        s: &CdjStatus,
        times: &[f64],
        now: Instant,
    ) -> Option<Playhead> {
        let b = s.beat.filter(|&b| b >= 1)?;
        let t = *times.get(b as usize - 1)?;
        let next = times.get(b as usize).copied();
        match prev {
            Some(p)
                if p.beat == b
                    || (p.beat == b + 1 && now.saturating_duration_since(p.at) < LATE) =>
            {
                Some(Playhead {
                    seconds: p.seconds_at(now),
                    at: now,
                    playing: s.playing,
                    pitch: s.pitch,
                    ..p
                })
            }
            _ => Some(Playhead {
                beat: b,
                seconds: t,
                at: now,
                playing: s.playing,
                pitch: s.pitch,
                next,
            }),
        }
    }

    /// A beat packet: the next beat starts now (unless the counter has just been moved there).
    fn on_beat(self, times: &[f64], now: Instant) -> Playhead {
        let i = self.beat as usize;
        let (Some(&start), Some(&next), true) = (times.get(i - 1), times.get(i), self.playing)
        else {
            return self;
        };
        if self.seconds_at(now) < (start + next) / 2.0 {
            return self; // the packet of the beat the counter is on
        }
        Playhead {
            beat: self.beat + 1,
            seconds: next,
            at: now,
            next: times.get(i + 1).copied(),
            ..self
        }
    }
}

/// A status this much behind a beat packet still counts the beat before.
const LATE: Duration = Duration::from_millis(400);

/// Title, artist and length (s) from the media's database.
type Meta = Option<(String, String, u16)>;

#[derive(Default)]
struct State {
    decks: BTreeMap<u8, Deck>,
    meta: HashMap<String, Meta>,
    /// The beat times (s) of the tracks whose analysis was read, by track key.
    grids: HashMap<String, Vec<f64>>,
    asked: HashSet<String>,
    on_air: Option<(Vec<(u8, bool)>, Instant)>,
    /// The DJM's channel faders (only to a Bridge) and when they came; while fresh they give the levels, not the
    /// on-air flags.
    faders: Option<([u8; 6], Instant)>,
    last_status: Option<Instant>,
    /// The status message last sent (sent again only when it changes).
    said: Option<(bool, Option<String>, String)>,
    started: Option<Instant>,
    /// Diagnostics: the last status summary per sender and device, warnings given once, seconds ticked.
    diag_last: HashMap<(std::net::SocketAddr, u8), String>,
    diag_warned: HashSet<(std::net::SocketAddr, u8)>,
    ticks: u64,
}

impl State {
    fn deck_state(&self, n: u8) -> DeckState {
        let Some(d) = self.decks.get(&n) else {
            return DeckState {
                deck: n,
                ..DeckState::default()
            };
        };
        let s = &d.status;
        let key = track_key(s);
        let meta = key
            .as_ref()
            .and_then(|k| self.meta.get(k).cloned().flatten());
        let length_s = match (d.length_s, &meta) {
            (0, Some((_, _, l))) => *l as f64,
            (l, _) => l as f64,
        };
        let (title, artist) = meta.map(|(t, a, _)| (t, a)).unwrap_or_default();
        DeckState {
            deck: n,
            loaded: s.loaded(),
            playing: s.loaded() && s.playing,
            track_key: key,
            title,
            artist,
            length_s,
            bpm: s.tempo().unwrap_or(0.0),
        }
    }
}

pub async fn run(ev: Events, mut requests: mpsc::Receiver<TrackRequest>, stop: CancellationToken) {
    let fail = |msg: String| {
        let (ev, stop) = (ev.clone(), stop.clone());
        async move {
            ev.status(false, None, msg);
            stop.cancelled().await;
        }
    };
    let Some(pl) = ProLink::start(&stop) else {
        return fail("can't listen on UDP 50000 (Pro DJ Link)".into()).await;
    };
    let beats = match net::udp(BEAT_PORT, true, None) {
        Ok(s) => s,
        Err(e) => return fail(format!("can't listen on UDP {BEAT_PORT}: {e}")).await,
    };
    let status = match net::udp(STATUS_PORT, true, Some(1 << 20)) {
        Ok(s) => s,
        Err(e) => {
            return fail(format!(
                "can't listen on UDP {STATUS_PORT} ({e}): is the PRO DJ LINK Bridge or rekordbox running on this PC?"
            ))
            .await
        }
    };
    // Packet diagnostics only on request (very chatty): SEQ_PRODJLINK_DIAG=1.
    pl.diag
        .set(std::env::var_os("SEQ_PRODJLINK_DIAG").is_some_and(|v| v != "0" && !v.is_empty()));
    pl.set_bridge(super::as_bridge());
    pl.hold(true);
    let (meta_tx, mut meta_rx) = mpsc::unbounded_channel::<(String, Meta)>();
    let (grid_tx, mut grid_rx) = mpsc::unbounded_channel::<(String, Vec<f64>)>();
    let mut heads = tokio::time::interval(HEAD_EVERY);
    heads.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut st = State {
        started: Some(Instant::now()),
        ..State::default()
    };
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    // 4096: CDJ-3000s also push packets of about 2.5 kB (type 0x3d, per SuperTimecodeConverter); on Windows a
    // datagram larger than the buffer is an error, not a truncated packet.
    let (mut b1, mut b2) = ([0u8; 4096], [0u8; 4096]);
    say(&mut st, &ev, &pl);
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            r = beats.recv_from(&mut b1) => {
                match r {
                    Ok((n, from)) => {
                        pl.diag.packet(BEAT_PORT, from, &b1[..n]);
                        if !on_mixer_state(&mut st, &ev, &b1[..n]) {
                            on_beat_port(&mut st, &ev, pl.is_bridge(), &b1[..n]);
                        }
                    }
                    Err(e) => log::warn!("diag: receive on UDP {BEAT_PORT} failed: {e}"),
                }
            }
            r = status.recv_from(&mut b2) => {
                match r {
                    Ok((n, from)) => {
                        pl.diag.packet(STATUS_PORT, from, &b2[..n]);
                        if !on_mixer_state(&mut st, &ev, &b2[..n]) {
                            on_status_port(&mut st, &ev, &pl, &meta_tx, from, &b2[..n]);
                        }
                    }
                    Err(e) => log::warn!("diag: receive on UDP {STATUS_PORT} failed: {e}"),
                }
            }
            Some(req) = requests.recv() => {
                let pl = pl.clone();
                let grid_tx = grid_tx.clone();
                tokio::spawn(async move {
                    let info = match parse_key(&req.key) {
                        Some((p, slot, id)) => tokio::time::timeout(FETCH, pl.track_on(p, slot, id))
                            .await
                            .ok()
                            .flatten()
                            .and_then(|f| {
                                let from = f.from.clone();
                                let i = super::track_info(&req.key, f, 0.0);
                                if let Some(i) = &i {
                                    log::info!(
                                        "Pro DJ Link: {} read from {from}'s media: {} grid markers, {} waveform",
                                        i.title,
                                        i.grid.as_ref().map_or(0, |g| g.markers.len()),
                                        match &i.overview {
                                            Some(o) if o.bands.len() == 3 => "3-band",
                                            Some(_) => "blue",
                                            None => "no",
                                        }
                                    );
                                }
                                i
                            }),
                        None => None,
                    };
                    if let Some(g) = info.as_ref().and_then(|i| i.grid.as_ref()) {
                        let _ = grid_tx.send((req.key.clone(), g.markers.iter().map(|m| m.seconds).collect()));
                    }
                    let _ = req.reply.send(info);
                });
            }
            Some((key, meta)) = meta_rx.recv() => {
                st.meta.insert(key.clone(), meta);
                let ns: Vec<u8> = st
                    .decks
                    .iter()
                    .filter(|(_, d)| track_key(&d.status).as_deref() == Some(key.as_str()))
                    .map(|(n, _)| *n)
                    .collect();
                for n in ns {
                    ev.deck(st.deck_state(n));
                }
            }
            Some((key, times)) = grid_rx.recv() => {
                st.grids.insert(key, times);
            }
            _ = heads.tick() => send_heads(&st, &ev, false),
            _ = tick.tick() => on_tick(&mut st, &ev, &pl),
        }
    }
    pl.hold(false);
    pl.diag.set(false);
}

/// The DJM's mixer state (to a Bridge, port 50002; also taken on 50001): channel N's fader as deck N's level.
fn on_mixer_state(st: &mut State, ev: &Events, b: &[u8]) -> bool {
    let Some(m) = packets::mixer_state(b) else {
        return false;
    };
    if st.faders.is_none() {
        log::info!(
            "Pro DJ Link: the mixer sends its channel faders: {:?}",
            m.faders
        );
    }
    let changed = st.faders.is_none_or(|(old, _)| old != m.faders);
    st.faders = Some((m.faders, Instant::now()));
    if changed {
        ev.mixer(|mx| {
            let new: BTreeMap<u8, f64> = m
                .faders
                .iter()
                .enumerate()
                .map(|(i, &v)| (i as u8 + 1, f64::from(v) / 255.0))
                .collect();
            let cleared = !std::mem::take(&mut mx.on_air).is_empty();
            std::mem::replace(&mut mx.faders, new) != mx.faders || cleared
        });
    }
    true
}

/// The decks' playheads from the beat grid (those without fresh position packets); `all`: paused ones too.
fn send_heads(st: &State, ev: &Events, all: bool) {
    let now = Instant::now();
    let ps: Vec<DeckPosition> = st
        .decks
        .iter()
        .filter(|(_, d)| !d.precise_fresh())
        .filter_map(|(&n, d)| {
            let h = d.head?;
            (all || h.playing).then(|| DeckPosition {
                deck: n,
                seconds: h.seconds_at(now),
                bpm: d.status.tempo().unwrap_or(0.0),
                beat: None,
                at: Some(now),
            })
        })
        .collect();
    if !ps.is_empty() {
        ev.positions(ps);
    }
}

fn grid_of<'a>(grids: &'a HashMap<String, Vec<f64>>, s: &CdjStatus) -> Option<&'a [f64]> {
    track_key(s).and_then(|k| grids.get(&k)).map(Vec::as_slice)
}

/// `bridge`: we are the Bridge, to which the players send their position packets scrambled (the device byte and
/// the payload change from packet to packet, 2026-12-31): those are not read.
fn on_beat_port(st: &mut State, ev: &Events, bridge: bool, b: &[u8]) {
    if let Some(p) = packets::position(b) {
        if bridge {
            return;
        }
        let Some(d) = st.decks.get_mut(&p.device) else {
            return;
        };
        d.precise = Some(Instant::now());
        d.length_s = p.length_s;
        let tempo = p.tempo.or(d.status.tempo()).unwrap_or(0.0);
        ev.position(DeckPosition {
            deck: p.device,
            seconds: p.ms as f64 / 1000.0,
            bpm: tempo,
            beat: None,
            at: Some(Instant::now()),
        });
    } else if let Some(bt) = packets::beat(b) {
        let Some(d) = st.decks.get_mut(&bt.device) else {
            return;
        };
        if let (Some(h), Some(times)) = (d.head, grid_of(&st.grids, &d.status)) {
            d.head = Some(h.on_beat(times, Instant::now()));
        }
    } else if let Some(v) = packets::on_air(b) {
        if st.faders.is_some() {
            return; // the faders say more
        }
        let changed = st.on_air.as_ref().is_none_or(|(old, _)| *old != v);
        st.on_air = Some((v.clone(), Instant::now()));
        if changed {
            ev.mixer(|m| {
                let new: BTreeMap<u8, f64> = v
                    .iter()
                    .map(|&(c, on)| (c, if on { 1.0 } else { 0.0 }))
                    .collect();
                std::mem::replace(&mut m.on_air, new) != m.on_air
            });
        }
    }
}

fn on_status_port(
    st: &mut State,
    ev: &Events,
    pl: &Arc<ProLink>,
    meta_tx: &mpsc::UnboundedSender<(String, Meta)>,
    from: std::net::SocketAddr,
    b: &[u8],
) {
    if let Some((_, master)) = packets::mixer_master(b) {
        if master {
            ev.mixer(|m| m.master.take().is_some());
        }
        return;
    }
    let Some(s) = packets::cdj_status(b) else {
        if pl.diag.on() && super::diag::kind_of(b) == Some(0x0a) {
            log::warn!(
                "diag: CDJ status from {} is too short to read ({} bytes, need 204)",
                from.ip(),
                b.len()
            );
        }
        return;
    };
    if pl.diag.on() {
        status_diag(st, pl, from, b, &s);
    }
    if !(1..=6).contains(&s.device) || (!pl.is_bridge() && s.device == player()) {
        if pl.diag.on() {
            log::info!(
                "diag: status from {} as device {} ignored (not a player 1..6, or our own number)",
                from.ip(),
                s.device
            );
        }
        return;
    }
    st.last_status = Some(Instant::now());
    let n = s.device;
    let key = track_key(&s);
    if let Some(k) = key.clone().filter(|k| st.asked.insert(k.clone())) {
        let (pl, tx) = (pl.clone(), meta_tx.clone());
        let (src, slot, id) = (s.source, s.slot, s.rekordbox_id);
        tokio::spawn(async move {
            let t: Option<pdb::Track> = pl.meta_on(src, slot, id).await;
            if t.is_none() {
                log::info!(
                    "Pro DJ Link: track {id} not found on player {src}'s media (slot {slot})"
                );
            }
            let _ = tx.send((k, t.map(|t| (t.title, t.artist, t.duration))));
        });
    }
    let master = s.master;
    match st.decks.get_mut(&n) {
        Some(d) => {
            if track_key(&d.status) != key {
                d.length_s = 0;
                d.head = None;
            }
            d.status = s;
            d.seen = Instant::now();
        }
        None => {
            log::info!("Pro DJ Link: status from player {n} ({})", from.ip());
            st.decks.insert(n, Deck::new(s));
        }
    }
    if let Some(d) = st.decks.get_mut(&n) {
        let before = d.head;
        d.head = match grid_of(&st.grids, &d.status) {
            Some(times) => Playhead::follow(d.head, &d.status, times, Instant::now()),
            None => None,
        };
        if d.head.is_some() && before.is_none() {
            log::info!("Pro DJ Link: player {n}'s playhead from its beat grid");
        }
    }
    ev.deck(st.deck_state(n));
    send_heads(st, ev, true);
    ev.mixer(|m| m.set_master(n, master));
}

/// Diagnostics of one status packet: the fields when they change (not the beat counter), and whether its
/// device number fits the sender's keep-alive.
fn status_diag(st: &mut State, pl: &ProLink, from: std::net::SocketAddr, b: &[u8], s: &CdjStatus) {
    let summary = format!(
        "src player {} slot {} type {} id {} P1 {:#04x} P2 {:#04x} flags {:#04x} playing {} master {} on-air {} bpm {:?} pitch {:.4} (len {}, 0x24 = {})",
        s.source,
        s.slot,
        s.track_type,
        s.rekordbox_id,
        s.play_mode,
        b.get(0x8b).copied().unwrap_or(0),
        b.get(0x89).copied().unwrap_or(0),
        s.playing,
        s.master,
        s.on_air,
        s.bpm,
        s.pitch,
        b.len(),
        b.get(0x24).copied().unwrap_or(0)
    );
    let key = (from, s.device);
    if st.diag_last.get(&key) != Some(&summary) {
        log::info!(
            "diag: status device {} from {}: {summary}",
            s.device,
            from.ip()
        );
        st.diag_last.insert(key, summary);
    }
    if b.get(0x24).is_some_and(|&d| d != s.device) {
        log::warn!(
            "diag: status from {}: device byte 0x21 = {} but 0x24 = {}",
            from.ip(),
            s.device,
            b[0x24]
        );
    }
    let by_ip = pl
        .devices()
        .into_iter()
        .find(|d| std::net::IpAddr::V4(d.ip) == from.ip());
    match by_ip {
        Some(d) if d.number != s.device && st.diag_warned.insert((from, s.device)) => {
            log::warn!(
                "diag: status says device {} but {} announces itself as {} (device {})",
                s.device,
                from.ip(),
                d.name,
                d.number
            );
        }
        None if st.diag_warned.insert((from, s.device)) => {
            log::warn!(
                "diag: status from {} (device {}), which sent no keep-alive",
                from.ip(),
                s.device
            );
        }
        _ => {}
    }
}

fn on_tick(st: &mut State, ev: &Events, pl: &ProLink) {
    st.ticks += 1;
    if pl.diag.on() && st.ticks.is_multiple_of(SUMMARY.as_secs()) {
        pl.diag.summary(SUMMARY.as_secs());
        let silent: Vec<String> = pl
            .players()
            .into_iter()
            .filter(|d| d.number != player() && !st.decks.contains_key(&d.number))
            .map(|d| format!("{} {} ({})", d.name, d.number, d.ip))
            .collect();
        if !silent.is_empty() {
            log::warn!(
                "diag: players seen but no status from them: {}",
                silent.join(", ")
            );
        }
    }
    let gone: Vec<u8> = st
        .decks
        .iter()
        .filter(|(_, d)| d.seen.elapsed() > GONE)
        .map(|(n, _)| *n)
        .collect();
    for n in gone {
        log::info!("Pro DJ Link: no status from player {n} any more");
        st.decks.remove(&n);
        ev.deck(st.deck_state(n));
        ev.mixer(|m| m.set_master(n, false));
    }
    if st.faders.is_some_and(|(_, t)| t.elapsed() > ON_AIR_STALE) {
        log::info!("Pro DJ Link: no channel faders from the mixer any more");
        st.faders = None;
        ev.mixer(|m| !std::mem::take(&mut m.faders).is_empty());
    }
    pl.set_bridge(super::as_bridge());
    if st
        .on_air
        .as_ref()
        .is_some_and(|(_, t)| t.elapsed() > ON_AIR_STALE)
    {
        st.on_air = None;
        ev.mixer(|m| !std::mem::take(&mut m.on_air).is_empty());
    }
    say(st, ev, pl);
}

/// The connection status: the devices seen, and whether their status reaches us.
fn say(st: &mut State, ev: &Events, pl: &ProLink) {
    let devices = pl.devices();
    let me = player();
    let players: Vec<u8> = devices
        .iter()
        .filter(|d| d.player)
        .map(|d| d.number)
        .collect();
    let mut names: Vec<(String, usize)> = Vec::new();
    for d in &devices {
        match names.iter_mut().find(|(n, _)| *n == d.name) {
            Some((_, c)) => *c += 1,
            None => names.push((d.name.clone(), 1)),
        }
    }
    let device = (!names.is_empty()).then(|| {
        names
            .iter()
            .map(|(n, c)| {
                if *c > 1 {
                    format!("{n} ×{c}")
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    });
    let quiet = st.last_status.is_none_or(|t| t.elapsed() > GONE)
        && st.started.is_some_and(|t| t.elapsed() > GONE);
    let list = |v: &[u8]| v.iter().map(u8::to_string).collect::<Vec<_>>().join(", ");
    let bridge = pl.is_bridge();
    let us = if bridge {
        "as the Bridge".to_owned()
    } else {
        format!("as player {me}")
    };
    let other_bridge = devices.iter().find(|d| d.name == super::bridge::NAME);
    let (connected, message) = if players.is_empty() {
        (
            false,
            "no Pro DJ Link players seen yet; waiting…".to_owned(),
        )
    } else if let (true, Some(d)) = (bridge, other_bridge) {
        (
            false,
            format!(
                "another PRO DJ LINK Bridge (or ShowKontrol) is on the network at {}: close it, or choose a player number under \"As\"",
                d.ip
            ),
        )
    } else if let Some(d) = devices.iter().find(|d| !bridge && d.number == me) {
        (
            false,
            format!(
                "{} uses player number {me}: choose another one under \"As\"",
                d.name
            ),
        )
    } else if quiet {
        (
            false,
            format!(
                "players {} seen, but no status from them ({us}); is the PRO DJ LINK Bridge running on this PC, or the firewall closed for UDP 50002?",
                list(&players)
            ),
        )
    } else {
        let with: Vec<u8> = st.decks.keys().copied().collect();
        let faders = if st.faders.is_some() {
            ", mixer faders"
        } else {
            ""
        };
        (true, format!("players {} {us}{faders}", list(&with)))
    };
    let now = (connected, device, message);
    if st.said.as_ref() != Some(&now) {
        ev.status(now.0, now.1.clone(), now.2.clone());
        st.said = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prolink::packets::tests::status;

    #[test]
    fn keys_say_where_the_track_is() {
        let s = packets::cdj_status(&status(2, 3, 78, true)).unwrap();
        let k = track_key(&s).unwrap();
        assert_eq!(k, "pdl:3:3:78");
        assert_eq!(parse_key(&k), Some((3, 3, 78)));
        assert_eq!(parse_key("pdl:3:3"), None);
        assert_eq!(parse_key("tcnet:x"), None);
        let mut s = s;
        s.slot = 6; // streaming: nothing to read
        assert_eq!(track_key(&s), None);
    }

    #[test]
    fn deck_state_from_status_and_database() {
        let mut st = State::default();
        let s = packets::cdj_status(&status(2, 3, 78, true)).unwrap();
        st.decks.insert(2, Deck::new(s));
        st.meta.insert(
            "pdl:3:3:78".into(),
            Some(("Namatik".into(), "Alan Cerra".into(), 479)),
        );
        let d = st.deck_state(2);
        assert!(d.loaded && d.playing);
        assert_eq!(
            (d.title.as_str(), d.artist.as_str(), d.length_s),
            ("Namatik", "Alan Cerra", 479.0)
        );
        assert_eq!(d.track_key.as_deref(), Some("pdl:3:3:78"));
        assert!((d.bpm - 125.66).abs() < 0.01);
        st.decks.get_mut(&2).unwrap().length_s = 480;
        assert_eq!(
            st.deck_state(2).length_s,
            480.0,
            "the player's length first"
        );
        assert!(!st.deck_state(1).loaded, "no status: empty");
    }

    fn at_beat(beat: u32, playing: bool) -> CdjStatus {
        let mut s = packets::cdj_status(&status(2, 3, 78, playing)).unwrap();
        s.beat = Some(beat);
        s.pitch = 1.0;
        s
    }

    #[test]
    fn the_playhead_from_the_beat_counter_and_the_grid() {
        // 120 bpm from 0.1 s: beat N at 0.1 + (N-1) * 0.5.
        let times: Vec<f64> = (0..16).map(|i| 0.1 + i as f64 * 0.5).collect();
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let h = Playhead::follow(None, &at_beat(5, true), &times, t0).unwrap();
        assert_eq!((h.beat, h.seconds), (5, 2.1));
        assert!(
            (h.seconds_at(ms(200)) - 2.3).abs() < 1e-9,
            "runs on with the pitch"
        );
        assert!(
            (h.seconds_at(ms(900)) - 2.6).abs() < 1e-9,
            "not past the next beat"
        );
        // The next beat's packet moves it on; the late status of the beat before keeps it there.
        let h = h.on_beat(&times, ms(500));
        assert_eq!((h.beat, h.seconds), (6, 2.6));
        let h = Playhead::follow(Some(h), &at_beat(5, true), &times, ms(550)).unwrap();
        assert_eq!(h.beat, 6);
        assert!((h.seconds - 2.65).abs() < 1e-9);
        // A packet of the beat it is on changes nothing.
        assert_eq!(h.on_beat(&times, ms(560)).beat, 6);
        // Paused: it stands; a jump (cue) goes to that beat.
        let h = Playhead::follow(Some(h), &at_beat(6, false), &times, ms(600)).unwrap();
        assert!((h.seconds_at(ms(5000)) - 2.7).abs() < 1e-9);
        let h = Playhead::follow(Some(h), &at_beat(1, false), &times, ms(700)).unwrap();
        assert_eq!((h.beat, h.seconds), (1, 0.1));
        assert_eq!(
            Playhead::follow(None, &at_beat(40, true), &times, t0),
            None,
            "past the grid"
        );
    }
}
