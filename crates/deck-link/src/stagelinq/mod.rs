//! Denon Engine OS players over StageLinQ. Deck state from StateMap, playhead from BeatInfo, track analysis
//! from the library on the player's card (FileTransfer: m.db, overview files). Read-only towards the device:
//! it subscribes to state, receives beat info and downloads files. Port of `tools/deck-view/sources/stagelinq`,
//! which was tested against a Prime GO+.

pub mod engine;
pub mod wire;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout, timeout_at};
use tokio_util::sync::CancellationToken;

use crate::model::*;
use crate::net;
use engine::Library;
use wire::*;

const DECK_KEYS: [&str; 9] = [
    "PlayState",
    "Track/SongLoaded",
    "Track/SongName",
    "Track/ArtistName",
    "Track/TrackUri",
    "Track/TrackName",
    "Track/TrackLength",
    "Track/SampleRate",
    "CurrentBPM",
];
/// Service messages larger than this are taken as a broken stream.
const MAX_FRAME: usize = 16 << 20;
const CHUNK: u64 = 65536;

type Result<T> = std::result::Result<T, String>;

/// Runs until `stop`: finds a player, follows it, reconnects when it goes away.
pub async fn run(
    ev: Events,
    mut requests: mpsc::Receiver<TrackRequest>,
    stop: CancellationToken,
    cache_dir: PathBuf,
) {
    let (conn_tx, conn_rx) = watch::channel::<Option<Arc<Conn>>>(None);
    // Track requests: answered from the current connection's library, or None while there is none.
    tokio::spawn({
        let stop = stop.clone();
        async move {
            loop {
                let req = tokio::select! {
                    _ = stop.cancelled() => return,
                    r = requests.recv() => match r { Some(r) => r, None => return },
                };
                let conn = conn_rx.borrow().clone();
                match conn {
                    None => {
                        let _ = req.reply.send(None);
                    }
                    Some(c) => {
                        tokio::spawn(async move {
                            let t = fetch_track(&c, &req.key).await;
                            let _ = req.reply.send(t);
                        });
                    }
                }
            }
        }
    });
    while !stop.is_cancelled() {
        ev.status(false, None, "looking for a StageLinQ device…");
        let found = tokio::select! {
            _ = stop.cancelled() => break,
            r = discover(Duration::from_secs(15)) => r,
        };
        let pause = match found {
            Ok(None) => false,
            Ok(Some((dev, ip))) => {
                match session(&dev, ip, &ev, &stop, &conn_tx, &cache_dir).await {
                    Ok(()) => {}
                    Err(e) => log::warn!("StageLinQ: {e}"),
                }
                conn_tx.send_replace(None);
                true
            }
            Err(e) => {
                log::warn!("StageLinQ: {e}");
                true
            }
        };
        if pause && !stop.is_cancelled() {
            ev.status(false, None, "disconnected; retrying…");
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = sleep(Duration::from_secs(3)) => {}
            }
        }
    }
    conn_tx.send_replace(None);
}

/// Waits for a player's announcement on the discovery port. Ok(None) after `wait` without one.
async fn discover(wait: Duration) -> Result<Option<(Discovery, Ipv4Addr)>> {
    let sock = net::udp(DISCOVERY_PORT, true, None)
        .map_err(|e| format!("cannot listen on UDP {DISCOVERY_PORT}: {e}"))?;
    let deadline = tokio::time::Instant::now() + wait;
    let mut buf = vec![0u8; 2048];
    loop {
        let Ok(r) = timeout_at(deadline, sock.recv_from(&mut buf)).await else {
            return Ok(None);
        };
        let (n, from) = r.map_err(|e| e.to_string())?;
        let IpAddr::V4(ip) = from.ip() else { continue };
        if let Some(d) = parse_discovery(&buf[..n]) {
            if d.is_player() {
                return Ok(Some((d, ip)));
            }
        }
    }
}

/// Monotonic nanoseconds for our directory timestamps.
fn now_ns() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

fn random4() -> [u8; 4] {
    uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()
}

/// One session with a device: announce, directory handshake, service connections. Returns when the device
/// goes away (any of its connections closes) or on `stop`.
async fn session(
    dev: &Discovery,
    ip: Ipv4Addr,
    ev: &Events,
    stop: &CancellationToken,
    conn_tx: &watch::Sender<Option<Arc<Conn>>>,
    cache_dir: &Path,
) -> Result<()> {
    let s = stop.child_token();
    let _end = s.clone().drop_guard(); // ends every task of this session when we return
    let token = make_token(random4());
    let io = |e: std::io::Error| e.to_string();

    // Idle listeners announced as our own services (the device connects; nothing is sent there).
    let mut own = Vec::new();
    for name in [
        "StateMap",
        "FileTransfer",
        "BeatInfo",
        "TimeSynchronization",
    ] {
        let l = TcpListener::bind("0.0.0.0:0").await.map_err(io)?;
        own.push((name, l.local_addr().map_err(io)?.port()));
        tokio::spawn(idle(l, s.clone()));
    }
    let own = Arc::new(own);
    // Our directory: the device connects and asks for our services.
    let dir = TcpListener::bind("0.0.0.0:0").await.map_err(io)?;
    let dir_port = dir.local_addr().map_err(io)?.port();
    tokio::spawn({
        let (s, own) = (s.clone(), own.clone());
        async move {
            loop {
                let c = tokio::select! {
                    _ = s.cancelled() => return,
                    c = dir.accept() => c,
                };
                if let Ok((c, _)) = c {
                    tokio::spawn(directory(c, false, token, own.clone(), s.clone(), None));
                }
            }
        }
    });
    // Announce on the device's subnet once a second; goodbye at the end.
    let udp = net::udp(0, false, None).map_err(io)?;
    let bcast = (net::broadcast_for(ip), DISCOVERY_PORT);
    tokio::spawn({
        let s = s.clone();
        async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    _ = s.cancelled() => {
                        let _ = udp.send_to(&discovery(&token, EXIT, dir_port), bcast).await;
                        return;
                    }
                    _ = tick.tick() => {
                        let _ = udp.send_to(&discovery(&token, HOWDY, dir_port), bcast).await;
                    }
                }
            }
        }
    });
    sleep(Duration::from_millis(1200)).await;

    // Directory handshake with the device.
    let c = timeout(Duration::from_secs(5), TcpStream::connect((ip, dev.port)))
        .await
        .map_err(|_| "the device did not accept the connection".to_string())?
        .map_err(io)?;
    let (svc_tx, svc_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(directory(
        c,
        true,
        token,
        own.clone(),
        s.clone(),
        Some(svc_tx),
    ));
    let services = tokio::select! {
        _ = s.cancelled() => return Ok(()),
        r = timeout(Duration::from_secs(10), svc_rx) => match r {
            Ok(Ok(v)) => v,
            _ => return Err("the device did not list its services".into()),
        },
    };
    log::info!(
        "StageLinQ: connected to {} ({} {}), services: {}",
        dev.name,
        dev.software,
        dev.version,
        services.keys().cloned().collect::<Vec<_>>().join(", ")
    );
    ev.status(
        true,
        Some(format!("{} ({} {})", dev.name, dev.software, dev.version)),
        "connected",
    );

    let sides = crossfader_sides(dev);
    ev.mixer(|m| {
        let changed = m.sides != sides;
        m.sides = sides;
        changed
    });

    let state = Arc::new(Mutex::new(DeckValues::default()));
    let svc = |name: &str| {
        services
            .get(name)
            .copied()
            .ok_or(format!("the device has no {name}"))
    };
    let (sm_w, sm_r) = open_service(ip, svc("StateMap")?, &token, "StateMap", &s).await?;
    let (bi_w, bi_r) = open_service(ip, svc("BeatInfo")?, &token, "BeatInfo", &s).await?;
    let (ft_w, ft_r) = open_service(ip, svc("FileTransfer")?, &token, "FileTransfer", &s).await?;
    tokio::spawn(state_map(sm_w, sm_r, state.clone(), ev.clone(), s.clone()));
    tokio::spawn(beat_info(bi_w, bi_r, state.clone(), ev.clone(), s.clone()));
    let conn = Arc::new(Conn {
        files: Files {
            inner: tokio::sync::Mutex::new(FilesInner {
                wr: ft_w,
                rx: ft_r,
                next: 0x100,
            }),
            ready: tokio::time::Instant::now() + Duration::from_millis(300),
        },
        lib: tokio::sync::Mutex::new(LibState::new(cache_dir.to_owned())),
    });
    conn_tx.send_replace(Some(conn));
    s.cancelled().await;
    Ok(())
}

/// Accepts connections and reads them to nowhere until the session ends.
async fn idle(l: TcpListener, s: CancellationToken) {
    loop {
        let c = tokio::select! {
            _ = s.cancelled() => return,
            c = l.accept() => c,
        };
        let Ok((mut c, _)) = c else { continue };
        let s = s.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            loop {
                tokio::select! {
                    _ = s.cancelled() => return,
                    r = c.read(&mut buf) => if !matches!(r, Ok(n) if n > 0) { return },
                }
            }
        });
    }
}

/// One message per write, Nagle off: the device reads only the first message of a TCP packet.
async fn write_each(w: &mut OwnedWriteHalf, msgs: &[Vec<u8>]) -> std::io::Result<()> {
    for m in msgs {
        w.write_all(m).await?;
        sleep(Duration::from_millis(30)).await;
    }
    Ok(())
}

/// Directory protocol on a connection; `ours` = the one we opened to the device (its services go to `services`,
/// and when it closes the session ends).
async fn directory(
    c: TcpStream,
    ours: bool,
    token: Token,
    own: Arc<Vec<(&'static str, u16)>>,
    s: CancellationToken,
    mut services: Option<tokio::sync::oneshot::Sender<HashMap<String, u16>>>,
) {
    let _ = c.set_nodelay(true);
    let local_port = c.local_addr().map(|a| a.port()).unwrap_or(0);
    let (mut rd, mut wr) = c.into_split();
    let (mut buf, mut chunk) = (Vec::new(), vec![0u8; 4096]);
    let (mut answered, mut last_echo, mut found) = (false, None::<Instant>, HashMap::new());
    'read: loop {
        let n = tokio::select! {
            _ = s.cancelled() => return,
            r = rd.read(&mut chunk) => match r { Ok(n) if n > 0 => n, _ => break },
        };
        buf.extend_from_slice(&chunk[..n]);
        loop {
            let (m, len) = match parse_dir(&buf) {
                Ok(Some(x)) => x,
                Ok(None) => continue 'read,
                Err(()) => {
                    buf.clear();
                    continue 'read;
                }
            };
            buf.drain(..len);
            match m {
                // Services request: answer with ours (and ask back on our own connection).
                Dir::ServicesRequest { from } if !answered => {
                    answered = true;
                    let mut msgs: Vec<Vec<u8>> = own
                        .iter()
                        .map(|(n, p)| dir_service(&token, n, *p))
                        .collect();
                    msgs.push(dir_service(&token, "DirectoryService", local_port));
                    msgs.push(if ours {
                        dir_services_request(&token)
                    } else {
                        dir_timestamp(&token, &from, now_ns())
                    });
                    if write_each(&mut wr, &msgs).await.is_err() {
                        break 'read;
                    }
                }
                Dir::ServicesRequest { .. } => {}
                // The device sends one every 5 s. Answer at most once a second: an echo for every message can
                // turn into an endless ping-pong with the device (seen after ~3 h, one core at 100 %).
                Dir::Timestamp { from, ts } => {
                    if ours && last_echo.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                        last_echo = Some(Instant::now());
                        if wr
                            .write_all(&dir_timestamp(&token, &from, ts))
                            .await
                            .is_err()
                        {
                            break 'read;
                        }
                    }
                }
                Dir::Service { name, port } if ours => {
                    found.insert(name, port);
                    if ["StateMap", "BeatInfo", "FileTransfer"]
                        .iter()
                        .all(|k| found.contains_key(*k))
                    {
                        if let Some(tx) = services.take() {
                            sleep(Duration::from_millis(200)).await;
                            let _ = tx.send(found.clone());
                        }
                    }
                }
                Dir::Service { .. } => {}
            }
        }
    }
    if ours {
        log::info!("StageLinQ: directory connection closed");
        s.cancel();
    }
}

/// Opens a service connection: intro message, then u32-length-framed messages on the receiver. When the device
/// closes it, the session ends.
async fn open_service(
    ip: Ipv4Addr,
    port: u16,
    token: &Token,
    name: &'static str,
    s: &CancellationToken,
) -> Result<(OwnedWriteHalf, mpsc::Receiver<Vec<u8>>)> {
    let mut c = timeout(Duration::from_secs(5), TcpStream::connect((ip, port)))
        .await
        .map_err(|_| format!("{name}: no connection"))?
        .map_err(|e| format!("{name}: {e}"))?;
    let _ = c.set_nodelay(true);
    c.write_all(&service_intro(token, name))
        .await
        .map_err(|e| format!("{name}: {e}"))?;
    let (mut rd, wr) = c.into_split();
    let (tx, rx) = mpsc::channel(1024);
    let s = s.clone();
    tokio::spawn(async move {
        let mut buf = Vec::new();
        let mut chunk = vec![0u8; 65536];
        loop {
            let n = tokio::select! {
                _ = s.cancelled() => return,
                r = rd.read(&mut chunk) => match r { Ok(n) if n > 0 => n, _ => break },
            };
            buf.extend_from_slice(&chunk[..n]);
            let mut at = 0;
            while let Some(len) = rd_u32(&buf, at) {
                let len = len as usize;
                if len > MAX_FRAME {
                    log::warn!("StageLinQ {name}: message of {len} bytes; reconnecting");
                    s.cancel();
                    return;
                }
                if buf.len() < at + 4 + len {
                    break;
                }
                if tx.send(buf[at + 4..at + 4 + len].to_vec()).await.is_err() {
                    return;
                }
                at += 4 + len;
            }
            buf.drain(..at);
        }
        log::info!("StageLinQ: {name} closed");
        s.cancel();
    });
    Ok((wr, rx))
}

/// StateMap values by path, and the deck count.
#[derive(Default)]
struct DeckValues {
    values: HashMap<String, Value>,
    deck_count: u8,
}

impl DeckValues {
    fn get(&self, d: u8, k: &str) -> Option<&Value> {
        self.values.get(&format!("/Engine/Deck{d}/{k}"))
    }
    fn num(&self, d: u8, k: &str) -> f64 {
        self.get(d, k).and_then(Value::as_f64).unwrap_or(0.0)
    }
    fn flag(&self, d: u8, k: &str) -> bool {
        match self.get(d, k) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
            Some(Value::String(s)) => !s.is_empty(),
            _ => false,
        }
    }
    fn text(&self, d: u8, k: &str) -> String {
        self.get(d, k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }
    fn sample_rate(&self, d: u8) -> f64 {
        Some(self.num(d, "Track/SampleRate"))
            .filter(|v| *v > 0.0)
            .unwrap_or(44100.0)
    }
    fn deck(&self, d: u8) -> DeckState {
        // Streams have a TrackUri; local files only a TrackName (their path on the player, notes).
        let uri = Some(self.text(d, "Track/TrackUri"))
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| self.text(d, "Track/TrackName"));
        DeckState {
            deck: d,
            loaded: self.flag(d, "Track/SongLoaded"),
            playing: self.flag(d, "PlayState"),
            track_key: (!uri.is_empty()).then_some(uri),
            title: self.text(d, "Track/SongName"),
            artist: self.text(d, "Track/ArtistName"),
            length_s: self.num(d, "Track/TrackLength") / self.sample_rate(d),
            bpm: self.num(d, "CurrentBPM"),
        }
    }
}

/// Mixer values seen in the probe (notes: StateMap). Channel N is taken as deck N.
const CROSSFADER: &str = "/Mixer/CrossfaderPosition";
fn fader_path(d: u8) -> String {
    format!("/Mixer/CH{d}faderPosition")
}

/// The tempo master flag. The path is the one the `stagelinq` npm library subscribes to (MIT); not seen on the GO+
/// yet. A device without it says nothing, and the clock then goes by the faders.
fn master_path(d: u8) -> String {
    format!("/Client/Deck{d}/DeckIsMaster")
}

fn deck_paths(from: u8, to: u8) -> Vec<String> {
    let mut out = if from == 1 {
        vec!["/Engine/DeckCount".to_owned(), CROSSFADER.to_owned()]
    } else {
        Vec::new()
    };
    for d in from..=to {
        for k in DECK_KEYS {
            out.push(format!("/Engine/Deck{d}/{k}"));
        }
        out.push(fader_path(d));
        out.push(master_path(d));
    }
    out
}

/// Crossfader sides for devices where they are fixed: the Prime GO+ (software JP11; deck 1 always left, deck 2
/// always right, confirmed by Uli 2026-12-23). Others (e.g. an X1850 with assign switches) stay unknown.
fn crossfader_sides(dev: &Discovery) -> BTreeMap<u8, i8> {
    if dev.name == "primegoplus" || dev.software == "JP11" {
        BTreeMap::from([(1, -1), (2, 1)])
    } else {
        BTreeMap::new()
    }
}

/// A mixer value into the facade (true if `path` is one).
fn on_mixer(ev: &Events, path: &str, v: &Value) -> bool {
    let Some(x) = v.as_f64().map(|x| x.clamp(0.0, 1.0)) else {
        return path.starts_with("/Mixer/");
    };
    if path == CROSSFADER {
        ev.mixer(|m| m.crossfader.replace(x) != Some(x));
        return true;
    }
    let ch = path
        .strip_prefix("/Mixer/CH")
        .and_then(|r| r.strip_suffix("faderPosition"))
        .and_then(|n| n.parse::<u8>().ok());
    match ch {
        Some(d) => {
            ev.mixer(|m| m.faders.insert(d, x) != Some(x));
            true
        }
        None => path.starts_with("/Mixer/"),
    }
}

async fn state_map(
    mut w: OwnedWriteHalf,
    mut rx: mpsc::Receiver<Vec<u8>>,
    state: Arc<Mutex<DeckValues>>,
    ev: Events,
    s: CancellationToken,
) {
    sleep(Duration::from_millis(300)).await;
    state.lock().unwrap().deck_count = 2;
    for p in deck_paths(1, 2) {
        if w.write_all(&frame(&smaa_subscribe(&p))).await.is_err() {
            return;
        }
    }
    // Decks 1 and 2 are there from the start (more come if the device has them).
    for d in 1..=2 {
        ev.deck(DeckState {
            deck: d,
            ..DeckState::default()
        });
    }
    loop {
        let m = tokio::select! {
            _ = s.cancelled() => return,
            m = rx.recv() => match m { Some(m) => m, None => return },
        };
        let Some((path, v)) = parse_smaa(&m) else {
            continue;
        };
        if on_mixer(&ev, &path, &v) {
            continue;
        }
        if let Some(d) = path
            .strip_prefix("/Client/Deck")
            .and_then(|r| r.strip_suffix("/DeckIsMaster"))
            .and_then(|n| n.parse::<u8>().ok())
        {
            let on = v.as_bool().unwrap_or(v.as_f64().unwrap_or(0.0) != 0.0);
            log::debug!("StageLinQ: deck {d} tempo master: {on}");
            ev.mixer(|m| m.set_master(d, on));
            continue;
        }
        let (more, deck) = {
            let mut st = state.lock().unwrap();
            let mut more = None;
            if path == "/Engine/DeckCount" {
                let n = v.as_f64().unwrap_or(0.0).clamp(0.0, 8.0) as u8;
                if n > st.deck_count {
                    more = Some(deck_paths(st.deck_count + 1, n));
                    st.deck_count = n;
                }
            }
            let deck = path
                .strip_prefix("/Engine/Deck")
                .and_then(|r| r.split('/').next())
                .and_then(|n| n.parse::<u8>().ok());
            st.values.insert(path, v);
            (more, deck.map(|d| st.deck(d)))
        };
        if let Some(paths) = more {
            for p in paths {
                if w.write_all(&frame(&smaa_subscribe(&p))).await.is_err() {
                    return;
                }
            }
        }
        if let Some(d) = deck {
            ev.deck(d);
        }
    }
}

async fn beat_info(
    mut w: OwnedWriteHalf,
    mut rx: mpsc::Receiver<Vec<u8>>,
    state: Arc<Mutex<DeckValues>>,
    ev: Events,
    s: CancellationToken,
) {
    sleep(Duration::from_millis(300)).await;
    if w.write_all(&frame(&[0; 4])).await.is_err() {
        return;
    }
    loop {
        let m = tokio::select! {
            _ = s.cancelled() => return,
            m = rx.recv() => match m { Some(m) => m, None => return },
        };
        let Some(decks) = parse_beat_info(&m) else {
            continue;
        };
        let at = Instant::now();
        let st = state.lock().unwrap();
        let n = st.deck_count.max(2) as usize;
        ev.positions(decks.iter().take(n).enumerate().map(|(i, b)| {
            let d = i as u8 + 1;
            DeckPosition {
                deck: d,
                seconds: b.samples / st.sample_rate(d),
                bpm: b.bpm,
                // No beats: the track has no grid.
                beat: (b.total_beats > 0.0).then_some(b.beat),
                at: Some(at),
            }
        }));
    }
}

// ---- Files and the library -----------------------------------------------------------------------------------

struct Conn {
    files: Files,
    lib: tokio::sync::Mutex<LibState>,
}

/// FileTransfer, one request at a time. Each request has its own number (the device answers under it) and is
/// closed with 0x7d3, like Resolume does; without that the device does not serve the same file twice.
struct Files {
    inner: tokio::sync::Mutex<FilesInner>,
    ready: tokio::time::Instant,
}

struct FilesInner {
    wr: OwnedWriteHalf,
    rx: mpsc::Receiver<Vec<u8>>,
    next: u32,
}

impl FilesInner {
    async fn send(&mut self, body: Vec<u8>) -> bool {
        self.wr.write_all(&frame(&body)).await.is_ok()
    }
    async fn finish(&mut self, req: u32) {
        self.send(fltx(req, &[&u32be(0x7d3)])).await;
    }
    /// The next answer to `req` before `deadline`: (message id, message).
    async fn answer(&mut self, req: u32, deadline: tokio::time::Instant) -> Option<(u32, Vec<u8>)> {
        loop {
            let m = timeout_at(deadline, self.rx.recv()).await.ok()??;
            if let Some((r, id)) = fltx_answer(&m) {
                if r == req {
                    return Some((id, m));
                }
            }
        }
    }
}

impl Files {
    async fn begin(&self) -> (tokio::sync::MutexGuard<'_, FilesInner>, u32) {
        tokio::time::sleep_until(self.ready).await;
        let mut f = self.inner.lock().await;
        let req = f.next;
        f.next = f.next.wrapping_add(1);
        (f, req)
    }

    /// A listing (sources with `path` None).
    async fn names(&self, path: Option<&str>) -> Option<Vec<String>> {
        let (mut f, req) = self.begin().await;
        let p = path.map(str_bytes).unwrap_or_default();
        if !f.send(fltx(req, &[&u32be(0x7d2), &p, &u32be(0)])).await {
            return None;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut out = None;
        while let Some((id, m)) = f.answer(req, deadline).await {
            if id == 3 {
                out = Some(fltx_names(&m));
                break;
            }
        }
        f.finish(req).await;
        out
    }

    /// Downloads a file: transfer id, then the chunks under the same request number, then close it.
    async fn get(&self, path: &str) -> Option<Vec<u8>> {
        let (mut f, req) = self.begin().await;
        if !f
            .send(fltx(req, &[&u32be(0x7d4), &str_bytes(path), &u32be(0)]))
            .await
        {
            return None;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let (mut data, mut got): (Option<Vec<u8>>, u64) = (None, 0);
        let mut out = None;
        while let Some((id, m)) = f.answer(req, deadline).await {
            match id {
                4 => {
                    let (Some(size), Some(tx)) = (rd_u64(&m, 12), rd_u32(&m, 20)) else {
                        break;
                    };
                    if size == 0 {
                        out = Some(Vec::new());
                        break;
                    }
                    if size > 1 << 30 {
                        log::warn!("StageLinQ: {path}: {size} bytes, not downloaded");
                        break;
                    }
                    data = Some(vec![0; size as usize]);
                    let last = size.div_ceil(CHUNK) - 1;
                    let ask = fltx(
                        req,
                        &[
                            &u32be(0x7d5),
                            &u32be(0),
                            &u32be(tx),
                            &0u64.to_be_bytes(),
                            &last.to_be_bytes(),
                        ],
                    );
                    if !f.send(ask).await {
                        break;
                    }
                }
                5 => {
                    let Some(d) = data.as_mut() else { continue };
                    let (Some(off), Some(len)) = (rd_u64(&m, 12), rd_u32(&m, 20)) else {
                        continue;
                    };
                    let (off, len) = (off as usize, len as usize);
                    if let (Some(dst), Some(src)) = (d.get_mut(off..off + len), m.get(24..24 + len))
                    {
                        dst.copy_from_slice(src);
                        got += len as u64;
                    }
                    if got >= d.len() as u64 {
                        out = data.take();
                        break;
                    }
                }
                _ => {}
            }
        }
        f.finish(req).await;
        out
    }
}

/// The local copy of the device's library database.
struct LibState {
    dir: PathBuf,
    library: Option<Library>,
    file: Option<PathBuf>,
    fetched: Option<Instant>,
    /// The source holding "Engine Library", e.g. "/NO NAME (SD)".
    source: Option<String>,
    /// Tracks found without overview or grid (looked up in a fresh copy next time).
    unanalysed: HashSet<String>,
}

impl Drop for LibState {
    fn drop(&mut self) {
        self.library = None;
        if let Some(f) = &self.file {
            let _ = std::fs::remove_file(f);
        }
    }
}

impl LibState {
    fn new(dir: PathBuf) -> LibState {
        LibState {
            dir,
            library: None,
            file: None,
            fetched: None,
            source: None,
            unanalysed: HashSet::new(),
        }
    }

    /// Makes sure the library has `key`: fetches m.db again when it is missing (at most every 10 s).
    async fn refresh(&mut self, files: &Files, key: &str, fresh: bool) {
        if !fresh && self.library.as_ref().is_some_and(|l| l.find(key).is_some()) {
            return;
        }
        if self
            .fetched
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.fetched = Some(Instant::now());
        if self.source.is_none() {
            for s in files.names(None).await.unwrap_or_default() {
                let path = format!("/{s}");
                if files
                    .names(Some(&path))
                    .await
                    .is_some_and(|l| l.iter().any(|n| n == "Engine Library"))
                {
                    self.source = Some(path);
                    break;
                }
            }
        }
        let Some(source) = self.source.clone() else {
            log::warn!("StageLinQ: no Engine Library on the device's sources");
            return;
        };
        let Some(buf) = files
            .get(&format!("{source}/Engine Library/Database2/m.db"))
            .await
        else {
            log::warn!("StageLinQ: could not download m.db");
            return;
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let file = self.dir.join(format!("m-{stamp}.db"));
        let opened = std::fs::create_dir_all(&self.dir)
            .and_then(|_| std::fs::write(&file, &buf))
            .map_err(|e| e.to_string())
            .and_then(|_| Library::open(&file).map_err(|e| e.to_string()));
        match opened {
            Ok(lib) => {
                log::info!("StageLinQ: library {}: {} bytes", lib.uuid, buf.len());
                self.library = Some(lib);
                if let Some(old) = self.file.replace(file) {
                    let _ = std::fs::remove_file(old);
                }
            }
            Err(e) => {
                log::warn!("StageLinQ: library copy {}: {e}", file.display());
                let _ = std::fs::remove_file(&file);
            }
        }
    }
}

async fn fetch_track(c: &Conn, key: &str) -> Option<TrackInfo> {
    let (row, ov_path) = {
        let mut lib = c.lib.lock().await;
        let fresh = lib.unanalysed.contains(key);
        lib.refresh(&c.files, key, fresh).await;
        let l = lib.library.as_ref()?;
        let row = l.find(key)?;
        let path = l.overview_path(lib.source.as_deref().unwrap_or_default(), row.id);
        (row, path)
    };
    let ov = c.files.get(&ov_path).await.filter(|b| !b.is_empty());
    let grid = row.beat_data.as_deref().and_then(engine::decode_beat_data);
    let sr = grid
        .as_ref()
        .map(|g| g.sample_rate)
        .filter(|r| *r > 0.0)
        .unwrap_or(44100.0);
    let t = TrackInfo {
        key: key.to_owned(),
        title: row.title.unwrap_or_default(),
        artist: row.artist.unwrap_or_default(),
        length_s: row.length.unwrap_or(0.0),
        bpm: row.bpm_analyzed.unwrap_or(0.0),
        overview: ov
            .as_deref()
            .and_then(engine::decode_overview)
            .map(|o| Waveform {
                bands: vec!["low".into(), "mid".into(), "high".into()],
                points: o.points,
                seconds_per_point: o.samples_per_point / sr,
                values: o.values,
                tint: None,
            }),
        detail: None,
        grid: grid.map(|g| Grid {
            markers: g
                .markers
                .iter()
                .map(|&(s, beat)| Marker {
                    seconds: s / sr,
                    beat,
                })
                .collect(),
        }),
    };
    let mut lib = c.lib.lock().await;
    if t.complete() {
        lib.unanalysed.remove(key);
    } else {
        lib.unanalysed.insert(key.to_owned());
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn events() -> (Events, watch::Receiver<Mixer>) {
        let mixer = Arc::new(watch::channel(Mixer::default()).0);
        let rx = mixer.subscribe();
        let ev = Events {
            status: Arc::new(watch::channel(Status::default()).0),
            decks: Arc::new(watch::channel(Default::default()).0),
            positions: Arc::new(watch::channel(Default::default()).0),
            mixer,
            prefetch: mpsc::unbounded_channel().0,
            alive: CancellationToken::new(),
        };
        (ev, rx)
    }

    #[test]
    fn mixer_values() {
        let (ev, mut rx) = events();
        assert!(on_mixer(&ev, "/Mixer/CH2faderPosition", &json!(0.75)));
        assert!(on_mixer(&ev, CROSSFADER, &json!(1.5)));
        assert!(on_mixer(&ev, "/Mixer/SomethingElse", &json!(0.1)));
        assert!(!on_mixer(&ev, "/Engine/Deck1/PlayState", &json!(true)));
        assert!(rx.has_changed().unwrap());
        let m = rx.borrow_and_update().clone();
        assert_eq!(m.faders.get(&2), Some(&0.75));
        assert_eq!(m.crossfader, Some(1.0)); // clamped
                                             // The same value again is no change.
        on_mixer(&ev, "/Mixer/CH2faderPosition", &json!(0.75));
        assert!(!rx.has_changed().unwrap());
    }
}
