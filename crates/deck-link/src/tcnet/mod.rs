//! TCNet: Pioneer players through PRO DJ LINK Bridge, ShowKontrol, or anything else that sends TCNet. Joins the
//! network as a slave, follows the master that sends time packets, asks it for metrics, metadata, beat grids and
//! waveforms. Read-only: sends only opt-in/opt-out, time sync answers and data requests. Layers 1..4 are decks
//! 1..4. Port of `tools/deck-view/sources/tcnet` (tested against its simulator, not yet against a real Bridge).

pub mod wire;

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::model::*;
use crate::net;
use wire::*;

const DECKS: u8 = 4;
const UNICAST_FIRST: u16 = 65023;
/// Waveforms arrive as a burst of up to ~5 kB packets; the default buffer drops part of it.
const RECV_BUFFER: usize = 4 << 20;

/// The three broadcast ports (60000..60002). `TCNET_PORT_BASE` moves them for tests on a PC where Windows has
/// reserved them (`netsh int ipv4 show excludedportrange protocol=udp`); real devices only use 60000..60002.
fn port_base() -> u16 {
    std::env::var("TCNET_PORT_BASE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60000)
}

/// The spec's node timer: microseconds within the current second.
fn micros() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_micros())
        .unwrap_or(0)
}

/// Another node on the network.
#[derive(Debug, Clone)]
struct Peer {
    addr: Ipv4Addr,
    node_id: u16,
    name: String,
    options: u16,
    listener_port: u16,
    vendor: String,
    app: String,
    version: [u8; 3],
    seen: Instant,
}

fn key(addr: Ipv4Addr, node_id: u16) -> String {
    format!("{addr}:{node_id}")
}

struct Packet {
    h: Header,
    b: Vec<u8>,
    from: Ipv4Addr,
}

/// Our node: sockets, the node list, every packet on a broadcast channel.
struct Node {
    me: Mutex<Me>,
    uni: Arc<UdpSocket>,
    listener_port: u16,
    started: Instant,
    peers: Mutex<HashMap<String, Peer>>,
    packets: broadcast::Sender<Arc<Packet>>,
}

impl Node {
    async fn start(stop: &CancellationToken) -> Result<Arc<Node>, String> {
        let base = port_base();
        let mut shared = Vec::new();
        for p in [base, base + 1, base + 2] {
            shared.push(
                net::udp(p, true, None).map_err(|e| format!("cannot listen on UDP {p}: {e}"))?,
            );
        }
        let (uni, listener_port) = (UNICAST_FIRST..=u16::MAX)
            .find_map(|p| net::udp(p, false, Some(RECV_BUFFER)).ok().map(|s| (s, p)))
            .ok_or("no free TCNet unicast port (65023..65535)")?;
        let node = Arc::new(Node {
            me: Mutex::new(Me {
                node_id: 1
                    + (u16::from_le_bytes(
                        uuid::Uuid::new_v4().as_bytes()[..2].try_into().unwrap(),
                    ) % 0xfffe),
                name: "SEQDECKS".into(),
                node_type: NODE_SLAVE,
                options: 0,
                vendor: "clip-sequencer".into(),
                app: "decks".into(),
                version: [0, 6, 0],
                major: 3,
                minor: 5,
                seq: 0,
            }),
            uni: Arc::new(uni),
            listener_port,
            started: Instant::now(),
            peers: Mutex::new(HashMap::new()),
            packets: broadcast::channel(4096).0,
        });
        let mut socks: Vec<Arc<UdpSocket>> = shared.into_iter().map(Arc::new).collect();
        socks.push(node.uni.clone());
        for s in socks {
            let (node, stop) = (node.clone(), stop.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                loop {
                    let r = tokio::select! {
                        _ = stop.cancelled() => return,
                        r = s.recv_from(&mut buf) => r,
                    };
                    match r {
                        Ok((n, SocketAddr::V4(from))) => node.on_message(&buf[..n], *from.ip()),
                        Ok(_) => {}
                        // Windows reports ICMP "port unreachable" from an earlier send as a receive error.
                        Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                    }
                }
            });
        }
        Ok(node)
    }

    fn packet(&self, f: impl FnOnce(&mut Me, u32) -> Vec<u8>) -> Vec<u8> {
        f(&mut self.me.lock().unwrap(), micros())
    }

    fn send_to(&self, b: &[u8], addr: Ipv4Addr, port: u16) {
        let _ = self.uni.try_send_to(b, (addr, port).into());
    }

    fn send(&self, p: &Peer, b: &[u8]) {
        self.send_to(b, p.addr, p.listener_port);
    }

    fn is_me(&self, h: &Header) -> bool {
        let me = self.me.lock().unwrap();
        h.node_id == me.node_id && h.name == me.name
    }

    fn on_message(&self, b: &[u8], from: Ipv4Addr) {
        let Some(h) = parse_header(b) else { return };
        if self.is_me(&h) {
            return; // our own broadcast
        }
        let k = key(from, h.node_id);
        match h.kind {
            msg::OPT_IN => {
                let Some(o) = parse_opt_in(b) else { return };
                let peer = Peer {
                    addr: from,
                    node_id: h.node_id,
                    name: h.name.clone(),
                    options: h.options,
                    listener_port: o.listener_port,
                    vendor: o.vendor,
                    app: o.app,
                    version: o.version,
                    seen: Instant::now(),
                };
                if self
                    .peers
                    .lock()
                    .unwrap()
                    .insert(k.clone(), peer.clone())
                    .is_none()
                {
                    log::info!(
                        "TCNet node: {} \"{}\" {} {}.{}.{} (type {}, options {}) at {}:{}",
                        peer.name,
                        peer.app,
                        peer.vendor,
                        peer.version[0],
                        peer.version[1],
                        peer.version[2],
                        h.node_type,
                        peer.options,
                        peer.addr,
                        peer.listener_port
                    );
                }
            }
            msg::OPT_OUT => {
                if let Some(p) = self.peers.lock().unwrap().remove(&k) {
                    log::info!("TCNet node gone: {} at {}", p.name, p.addr);
                }
                return;
            }
            msg::TIME_SYNC => {
                // Step 0 asks for our timer; answer to the port it names.
                if let Some((0, port)) = parse_time_sync(b) {
                    let r =
                        self.packet(|me, us| time_sync(me, 1, self.listener_port, h.timestamp, us));
                    self.send_to(&r, from, port);
                }
            }
            _ => {}
        }
        if let Some(p) = self.peers.lock().unwrap().get_mut(&k) {
            p.seen = Instant::now();
        }
        let _ = self.packets.send(Arc::new(Packet {
            h,
            b: b.to_vec(),
            from,
        }));
    }

    /// Opt-in every second: broadcast on every interface, unicast to every known node. Drops silent nodes.
    fn announce(&self) {
        let peers: Vec<Peer> = {
            let mut all = self.peers.lock().unwrap();
            all.retain(|_, p| {
                let keep = p.seen.elapsed() < Duration::from_secs(5);
                if !keep {
                    log::info!("TCNet node gone: {} at {}", p.name, p.addr);
                }
                keep
            });
            all.values().cloned().collect()
        };
        let up = self.started.elapsed().as_secs();
        let b = self.packet(|me, us| opt_in(me, peers.len() as u16, self.listener_port, up, us));
        for (_, _, bcast) in net::interfaces() {
            self.send_to(&b, bcast, port_base());
        }
        for p in &peers {
            self.send(p, &b);
        }
    }

    fn goodbye(&self) {
        let peers: Vec<Peer> = self.peers.lock().unwrap().values().cloned().collect();
        let b = self.packet(|me, us| opt_out(me, peers.len() as u16, self.listener_port, us));
        for (_, _, bcast) in net::interfaces() {
            self.send_to(&b, bcast, port_base());
        }
        for p in &peers {
            self.send(p, &b);
        }
    }

    fn peer(&self, k: &str) -> Option<Peer> {
        self.peers.lock().unwrap().get(k).cloned()
    }

    fn ask(&self, p: &Peer, data_type: u8, layer: u8) {
        let b = self.packet(|me, us| request(me, data_type, layer, us));
        self.send(p, &b);
    }

    /// Asks `p` for split data (beat grid, waveforms) and collects the packets in order.
    async fn fetch(&self, p: &Peer, data_type: u8, layer: u8, wait: Duration) -> Fetched {
        let mut rx = self.packets.subscribe();
        self.ask(p, data_type, layer);
        let deadline = tokio::time::Instant::now() + wait;
        let mut parts: HashMap<u32, Vec<u8>> = HashMap::new();
        let mut total = 0u32;
        loop {
            let pk = match tokio::time::timeout_at(deadline, rx.recv()).await {
                Err(_) => break,
                Ok(Ok(pk)) => pk,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) => break,
            };
            if pk.from != p.addr || pk.h.node_id != p.node_id {
                continue;
            }
            if pk.h.kind == msg::ERROR {
                if let Some(e) = parse_error(&pk.b) {
                    if e.data_type == data_type
                        && (e.layer == layer || e.layer == 0)
                        && e.code != CODE_OK
                    {
                        return Fetched::Error(e.code);
                    }
                }
                continue;
            }
            if pk.h.kind != msg::DATA || pk.b[24] != data_type || pk.b[25] != layer {
                continue;
            }
            let Some(c) = parse_chunk(&pk.b) else {
                continue;
            };
            let size = c.size;
            total = c.total.max(1);
            parts.insert(c.packet_no, c.payload.to_vec());
            if parts.len() as u32 >= total {
                let mut nos: Vec<_> = parts.keys().copied().collect();
                nos.sort_unstable();
                let mut d: Vec<u8> = nos.iter().flat_map(|n| parts[n].iter().copied()).collect();
                if size > 0 && (size as usize) <= d.len() {
                    d.truncate(size as usize);
                }
                return Fetched::Data(d);
            }
        }
        if parts.is_empty() {
            Fetched::Nothing
        } else {
            Fetched::Partial(parts.len() as u32, total)
        }
    }
}

enum Fetched {
    Data(Vec<u8>),
    Error(u16),
    Partial(u32, u32),
    Nothing,
}

fn code_text(c: u16) -> String {
    match c {
        1 => "request unknown".into(),
        13 => "request not possible".into(),
        14 => "no data".into(),
        c => format!("code {c}"),
    }
}

#[derive(Default, Clone)]
struct Layer {
    time_ms: u32,
    total_ms: u32,
    state: u8,
    track_id: u32,
    bpm: f64,
    speed: u32,
    title: String,
    artist: String,
    meta_for: Option<String>,
    meta_asked: Option<Instant>,
}

#[derive(Default)]
struct State {
    /// Node key of the node whose time packets we follow.
    master: Option<String>,
    last_time: Option<Instant>,
    layers: [Layer; DECKS as usize + 1],
    warned: HashSet<String>,
    /// A layer's on-air value was above 0 once: the master fills it (without a mixer linked it may send only
    /// zeros, which would mark every deck as silent).
    on_air_seen: bool,
}

impl State {
    fn loaded(&self, d: u8) -> bool {
        let l = &self.layers[d as usize];
        l.total_ms > 0 || l.track_id > 0
    }
    /// Stable key for a deck's current track: the master, the layer and the track ID (or the length while the
    /// track ID is unknown). Data is per layer in TCNet, so the key only works while the track is still loaded.
    fn track_key(&self, d: u8) -> Option<String> {
        let l = &self.layers[d as usize];
        let m = self.master.as_ref()?;
        self.loaded(d).then(|| match l.track_id {
            0 => format!("tcnet:{m}:{d}:len{}", l.total_ms),
            id => format!("tcnet:{m}:{d}:{id}"),
        })
    }
    fn deck(&self, d: u8) -> DeckState {
        let l = &self.layers[d as usize];
        let key = self.track_key(d);
        let meta = l.meta_for.is_some() && l.meta_for == key;
        DeckState {
            deck: d,
            loaded: self.loaded(d),
            playing: l.state == STATE_PLAYING || l.state == STATE_LOOPING,
            track_key: key,
            title: if meta { l.title.clone() } else { String::new() },
            artist: if meta {
                l.artist.clone()
            } else {
                String::new()
            },
            length_s: l.total_ms as f64 / 1000.0,
            bpm: l.bpm,
        }
    }
    fn warn(&mut self, id: &str, msg: &str) {
        if self.warned.insert(id.to_owned()) {
            log::warn!("TCNet: {msg}");
        }
    }
}

/// Runs until `stop`.
pub async fn run(ev: Events, mut requests: mpsc::Receiver<TrackRequest>, stop: CancellationToken) {
    let node = match Node::start(&stop).await {
        Ok(n) => n,
        Err(e) => {
            ev.status(false, None, format!("TCNet: {e}"));
            while let Some(r) =
                tokio::select! { _ = stop.cancelled() => None, r = requests.recv() => r }
            {
                let _ = r.reply.send(None);
            }
            return;
        }
    };
    log::info!(
        "TCNet: node SEQDECKS on unicast port {}",
        node.listener_port
    );
    ev.status(
        false,
        None,
        "looking for a TCNet master (PRO DJ LINK Bridge, ShowKontrol…)",
    );
    for d in 1..=DECKS {
        ev.deck(DeckState {
            deck: d,
            ..DeckState::default()
        });
    }
    let st = Arc::new(Mutex::new(State::default()));
    // The Bridge withholds beat grids and waveforms; the players' media has them (Pro DJ Link, read-only).
    let prolink = crate::prolink::ProLink::start(&stop);
    let mut rx = node.packets.subscribe();
    let mut second = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            r = rx.recv() => match r {
                Ok(pk) => on_packet(&node, &st, &ev, &pk),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break,
            },
            r = requests.recv() => {
                let Some(r) = r else { break };
                let (node, st, pl) = (node.clone(), st.clone(), prolink.clone());
                tokio::spawn(async move {
                    let t = load_track(&node, &st, &r.key, pl.as_deref()).await;
                    let _ = r.reply.send(t);
                });
            }
            _ = second.tick() => {
                node.announce();
                every_second(&node, &st, &ev);
            }
        }
    }
    node.goodbye();
    tokio::time::sleep(Duration::from_millis(100)).await;
}

fn announce_master(st: &mut State, ev: &Events, p: Option<&Peer>, name: &str) {
    let device = match p {
        Some(p) => {
            if p.options & OPTION_NEED_AUTH != 0 {
                st.warn(
                    "auth",
                    &format!("{} says it needs authentication; that part is not in the public spec, so data requests may be refused", p.name),
                );
            }
            let app = if p.app.is_empty() { &p.name } else { &p.app };
            if p.vendor.is_empty() {
                app.clone()
            } else {
                format!(
                    "{app} ({} {}.{}.{})",
                    p.vendor, p.version[0], p.version[1], p.version[2]
                )
            }
        }
        None => name.to_owned(),
    };
    ev.status(true, Some(device), "connected");
}

fn on_packet(node: &Node, st: &Mutex<State>, ev: &Events, pk: &Packet) {
    let k = key(pk.from, pk.h.node_id);
    let mut s = st.lock().unwrap();
    if pk.h.kind == msg::TIME {
        if s.master.as_ref() != Some(&k) {
            if s.master.is_some()
                && s.last_time
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
            {
                return; // keep following the first master
            }
            s.master = Some(k.clone());
            let peer = node.peer(&k);
            announce_master(&mut s, ev, peer.as_ref(), &pk.h.name);
        }
        s.last_time = Some(Instant::now());
        let Some(t) = parse_time(&pk.b) else { return };
        let mut positions = Vec::new();
        for d in 1..=DECKS {
            let l = t[d as usize - 1];
            let (changed, new_len) = {
                let ly = &mut s.layers[d as usize];
                let changed = l.state != ly.state || l.total_ms != ly.total_ms;
                let new_len = l.total_ms != ly.total_ms;
                ly.time_ms = l.time_ms;
                ly.state = l.state;
                ly.total_ms = l.total_ms;
                (changed, new_len)
            };
            if new_len {
                ask_meta(node, &mut s, d);
            }
            if changed {
                ev.deck(s.deck(d));
            }
            if s.loaded(d) {
                positions.push(DeckPosition {
                    deck: d,
                    seconds: l.time_ms as f64 / 1000.0,
                    bpm: s.layers[d as usize].bpm,
                    beat: None,
                    at: s.last_time,
                });
            }
        }
        ev.positions(positions);
        s.on_air_seen |= t[..DECKS as usize]
            .iter()
            .any(|l| l.on_air.unwrap_or(0) > 0);
        if s.on_air_seen {
            ev.mixer(|m| {
                let mut changed = false;
                for d in 1..=DECKS {
                    let v = t[d as usize - 1].on_air.unwrap_or(0) as f64 / 255.0;
                    changed |= m.on_air.insert(d, v) != Some(v);
                }
                changed
            });
        }
        return;
    }
    if s.master.as_ref() != Some(&k) {
        return;
    }
    match pk.h.kind {
        msg::STATUS => {
            if let Some(ids) = parse_status_track_ids(&pk.b) {
                for d in 1..=DECKS {
                    set_track_id(node, &mut s, ev, d, ids[d as usize - 1]);
                }
            }
        }
        msg::DATA if pk.b[24] == data::METRICS => {
            let Some(m) = parse_metrics(&pk.b) else {
                return;
            };
            if !(1..=DECKS).contains(&m.layer) {
                return;
            }
            if m.bpm_raw != 0 {
                let msg = format!(
                    "first metrics: BPM value {} read as {} (hundredths assumed)",
                    m.bpm_raw,
                    bpm_of(m.bpm_raw)
                );
                s.warn("bpm", &msg);
            }
            ev.mixer(|x| x.set_master(m.layer, m.sync_master));
            let ly = &mut s.layers[m.layer as usize];
            ly.bpm = bpm_of(m.bpm_raw);
            ly.speed = if m.speed == 0 { 32768 } else { m.speed };
            set_track_id(node, &mut s, ev, m.layer, m.track_id);
            ev.deck(s.deck(m.layer));
        }
        msg::DATA if pk.b[24] == data::METADATA => {
            let Some(m) = parse_metadata(&pk.b, &pk.h) else {
                return;
            };
            if !(1..=DECKS).contains(&m.layer) {
                return;
            }
            let key = s.track_key(m.layer);
            let ly = &mut s.layers[m.layer as usize];
            ly.title = m.title;
            ly.artist = m.artist;
            ly.meta_for = key;
            ev.deck(s.deck(m.layer));
        }
        _ => {}
    }
}

fn set_track_id(node: &Node, s: &mut State, ev: &Events, d: u8, id: u32) {
    if id == 0 || id == s.layers[d as usize].track_id {
        return;
    }
    s.layers[d as usize].track_id = id;
    ask_meta(node, s, d);
    ev.deck(s.deck(d));
}

fn ask_meta(node: &Node, s: &mut State, d: u8) {
    let Some(p) = s.master.as_deref().and_then(|m| node.peer(m)) else {
        return;
    };
    let ly = &mut s.layers[d as usize];
    if ly
        .meta_asked
        .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    {
        return;
    }
    ly.meta_asked = Some(Instant::now());
    node.ask(&p, data::METADATA, d);
    node.ask(&p, data::METRICS, d);
}

/// Metrics (BPM, track ID) once a second per loaded deck; the master is dropped after 3 s without time packets.
fn every_second(node: &Node, st: &Mutex<State>, ev: &Events) {
    let mut s = st.lock().unwrap();
    if s.master.is_some()
        && s.last_time
            .is_none_or(|t| t.elapsed() > Duration::from_secs(3))
    {
        s.master = None;
        s.on_air_seen = false;
        ev.mixer(|m| !std::mem::take(&mut m.on_air).is_empty());
        ev.status(
            false,
            None,
            "no time packets from the TCNet master; waiting…",
        );
        return;
    }
    let Some(p) = s.master.as_deref().and_then(|m| node.peer(m)) else {
        return;
    };
    for d in 1..=DECKS {
        if !s.loaded(d) {
            continue;
        }
        node.ask(&p, data::METRICS, d);
        if s.layers[d as usize].meta_for != s.track_key(d) {
            ask_meta(node, &mut s, d);
        }
    }
}

async fn load_track(
    node: &Node,
    st: &Mutex<State>,
    key: &str,
    prolink: Option<&crate::prolink::ProLink>,
) -> Option<TrackInfo> {
    let d: u8 = key.rsplit(':').nth(1)?.parse().ok()?;
    if !(1..=DECKS).contains(&d) {
        return None;
    }
    let current = || st.lock().unwrap().track_key(d).as_deref() == Some(key);
    let (p, length_s) = {
        let s = st.lock().unwrap();
        if s.track_key(d).as_deref() != Some(key) {
            return None;
        }
        (
            node.peer(s.master.as_deref()?)?,
            s.layers[d as usize].total_ms as f64 / 1000.0,
        )
    };
    if let Some(t) = from_prolink(st, key, d, prolink).await {
        return Some(t);
    }
    // One after the other (fewer packets in flight), each tried up to three times. Incomplete data is not
    // used: a waveform with packets missing would be stretched over the whole track.
    let mut got = Vec::new();
    for dt in [data::BEAT_GRID, data::SMALL_WAVE, data::BIG_WAVE] {
        let mut out = None;
        for attempt in 1..=3 {
            if out.is_some() || !current() {
                break;
            }
            match node.fetch(&p, dt, d, Duration::from_secs(4)).await {
                Fetched::Data(v) => out = Some(v),
                Fetched::Nothing => st.lock().unwrap().warn(
                    &format!("none{dt}"),
                    &format!("no answer to data request {dt} (layer {d})"),
                ),
                Fetched::Error(c) => {
                    st.lock().unwrap().warn(
                        &format!("err{dt}:{c}"),
                        &format!("data request {dt} (layer {d}): {}", code_text(c)),
                    );
                    break;
                }
                Fetched::Partial(n, total) => {
                    log::info!("TCNet: data {dt} (layer {d}) incomplete ({n} of {total} packets), attempt {attempt}")
                }
            }
        }
        got.push(out);
    }
    let s = st.lock().unwrap();
    if s.track_key(d).as_deref() != Some(key) {
        return None; // another track was loaded meanwhile
    }
    let ly = &s.layers[d as usize];
    let markers = grid_markers(&decode_beat_grid(got[0].as_deref().unwrap_or_default()));
    // Analysed tempo: average over the whole grid (grid times are whole milliseconds, single gaps are too coarse).
    let bpm = match (markers.first(), markers.last()) {
        (Some(a), Some(b)) if b.seconds > a.seconds => {
            60.0 * (b.beat - a.beat) as f64 / (b.seconds - a.seconds)
        }
        _ => ly.bpm * 32768.0 / ly.speed.max(1) as f64,
    };
    let meta = ly.meta_for.as_deref() == Some(key);
    let wave = |d: &Option<Vec<u8>>| {
        d.as_deref()
            .filter(|d| d.len() >= 2 && length_s > 0.0)
            .map(|d| waveform(d, length_s))
    };
    Some(TrackInfo {
        key: key.to_owned(),
        title: if meta {
            ly.title.clone()
        } else {
            String::new()
        },
        artist: if meta {
            ly.artist.clone()
        } else {
            String::new()
        },
        length_s,
        bpm,
        overview: wave(&got[1]),
        detail: wave(&got[2]),
        grid: (markers.len() >= 2).then_some(Grid { markers }),
    })
}

/// The track's analysis from the players' media (Pro DJ Link), looked up by the TCNet track ID (and title).
async fn from_prolink(
    st: &Mutex<State>,
    key: &str,
    d: u8,
    prolink: Option<&crate::prolink::ProLink>,
) -> Option<TrackInfo> {
    let pl = prolink?;
    // The title and the length tell tracks with the same ID on different media apart: wait a moment for them.
    let mut known = (0, String::new(), 0.0);
    for _ in 0..12 {
        known = {
            let s = st.lock().unwrap();
            let ly = &s.layers[d as usize];
            let meta = ly.meta_for.as_deref() == Some(key);
            let title = if meta {
                ly.title.clone()
            } else {
                String::new()
            };
            (ly.track_id, title, ly.total_ms as f64 / 1000.0)
        };
        if !known.1.is_empty() && known.2 > 0.0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let (id, title, length_s) = known;
    if title.is_empty() && length_s <= 0.0 {
        log::info!("TCNet: deck {d}: no title or length yet; track {id} is matched by its ID only");
    }
    let f = tokio::time::timeout(Duration::from_secs(40), pl.track(d, id, &title, length_s))
        .await
        .ok()??;
    let a = f.analysis;
    if a.overview.is_none() && a.beats.is_empty() {
        log::info!(
            "TCNet: deck {d}: {} has no analysis on {}",
            f.track.title,
            f.from
        );
        return None;
    }
    let beats: Vec<GridBeat> = a
        .beats
        .iter()
        .enumerate()
        .map(|(i, b)| GridBeat {
            beat: (i + 1).min(u16::MAX as usize) as u16,
            downbeat: b.in_bar == 1,
            ms: b.ms,
        })
        .collect();
    let markers = grid_markers(&beats);
    log::info!(
        "TCNet: deck {d}: {} from {} via Pro DJ Link: {} beats, {} waveform",
        f.track.title,
        f.from,
        markers.len(),
        match &a.overview {
            Some(o) if o.bands.len() == 3 => "3-band",
            Some(_) => "blue",
            None => "no",
        }
    );
    let s = st.lock().unwrap();
    if s.track_key(d).as_deref() != Some(key) {
        return None; // another track was loaded meanwhile
    }
    let ly = &s.layers[d as usize];
    let length_s = match ly.total_ms {
        0 => f.track.duration as f64,
        ms => ms as f64 / 1000.0,
    };
    let bpm = match (markers.first(), markers.last()) {
        (Some(a), Some(b)) if b.seconds > a.seconds => {
            60.0 * (b.beat - a.beat) as f64 / (b.seconds - a.seconds)
        }
        _ => ly.bpm * 32768.0 / ly.speed.max(1) as f64,
    };
    let meta = ly.meta_for.as_deref() == Some(key);
    Some(TrackInfo {
        key: key.to_owned(),
        // The Bridge sends no title for some layers: then the database's.
        title: if meta && !ly.title.is_empty() {
            ly.title.clone()
        } else {
            f.track.title.clone()
        },
        artist: if meta {
            ly.artist.clone()
        } else {
            String::new()
        },
        length_s,
        bpm,
        overview: a.overview,
        detail: a.detail,
        grid: (markers.len() >= 2).then_some(Grid { markers }),
    })
}

/// Beat grid entries -> markers, renumbered so that downbeats fall on multiples of 4 (bar lines are drawn there).
fn grid_markers(beats: &[GridBeat]) -> Vec<Marker> {
    let mut sorted: Vec<GridBeat> = beats
        .iter()
        .copied()
        .filter(|b| b.ms > 0 || b.beat > 0)
        .collect();
    sorted.sort_by_key(|b| b.beat);
    let Some(down) = sorted
        .iter()
        .find(|b| b.downbeat)
        .or(sorted.first())
        .copied()
    else {
        return Vec::new();
    };
    sorted
        .iter()
        .map(|b| Marker {
            seconds: b.ms as f64 / 1000.0,
            beat: b.beat as i64 - down.beat as i64,
        })
        .collect()
}

/// Waveform data -> one band (the bar level, scaled by the largest level) and a tint per point (the bar colour).
fn waveform(d: &[u8], length_s: f64) -> Waveform {
    let (level, color) = decode_wave(d);
    let max = level.iter().copied().max().unwrap_or(1).max(1) as u32;
    Waveform {
        bands: vec!["level".into()],
        points: level.len(),
        seconds_per_point: length_s / level.len() as f64,
        values: level
            .iter()
            .map(|&v| (v as u32 * 255 / max) as u8)
            .collect(),
        tint: Some(color),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_start_at_the_first_downbeat() {
        let beats = [
            GridBeat {
                beat: 1,
                downbeat: false,
                ms: 100,
            },
            GridBeat {
                beat: 2,
                downbeat: true,
                ms: 569,
            },
            GridBeat {
                beat: 3,
                downbeat: false,
                ms: 1038,
            },
        ];
        let m = grid_markers(&beats);
        assert_eq!(m.iter().map(|m| m.beat).collect::<Vec<_>>(), vec![-1, 0, 1]);
        assert_eq!(m[1].seconds, 0.569);
    }

    #[test]
    fn waveform_scaling() {
        let w = waveform(&[0, 0, 100, 128, 50, 255], 3.0);
        assert_eq!(w.values, vec![0, 255, 127]);
        assert_eq!(w.tint, Some(vec![0, 128, 255]));
        assert_eq!(w.seconds_per_point, 1.0);
    }
}
