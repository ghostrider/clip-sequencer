//! djm-probe: test tool for Pro DJ Link, for everything the sequencer reads from Pioneer gear:
//! - DJM: channel faders, trim, master (0x39) and VU meters (0x58), which a DJM sends only to the PRO DJ LINK Bridge;
//!   channels on air (0x03);
//! - CDJ: status (0x0a: track, play state, tempo, pitch, master, on air), precise position (0x0b), beats (0x28);
//! - tracks and waveforms: title, artist, length from the medium's export.pdb and the analysis files (waveforms,
//!   beat grid), read over NFS from the player the track was loaded from.
//!
//! It announces as the Bridge ("TCS-SHOWKONTROL", default) or as a player like the sequencer's "Pro DJ Link direct"
//! (`--as player`), so both can be compared on the same rig. It prints what it gets, logs everything and records every
//! packet in and out to a .jsonl file. `--simulate` runs fake devices (a DJM and players) to test it on one computer.
//!
//! Not part of the app, and the Bridge layouts are not documented by AlphaTheta (see packets.rs). Don't run it next to
//! the real Bridge, ShowKontrol, rekordbox or the sequencer: they share the UDP ports, and a DJM judges the first
//! Bridge keep-alive it sees.

mod packets;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{LineWriter, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use clap::{Parser, ValueEnum};
use deck_link::prolink::packets as pdl;
use socket2::{Domain, Protocol, Socket, Type};

use packets::*;

const KEEP_ALIVE_PORT: u16 = 50000;
const BEAT_PORT: u16 = 50001;
const STATUS_PORT: u16 = 50002;
const SUBSCRIBE_PORT: u16 = 50006;

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
enum Identity {
    /// As the PRO DJ LINK Bridge: 54-byte "TCS-SHOWKONTROL" keep-alive, device type 05.
    Bridge,
    /// As a player, like the sequencer's "Pro DJ Link direct" (`--player`, `--layout`).
    Player,
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
enum Profile {
    /// As the real Bridge joined in our capture with the DJM-V10 (2026-12-31): hellos and number claims first, then
    /// 0x24 = be, 0x30 = devices + 1, keep-alive every 1.0 s, VU subscribe with 0x21 = d4. No 95-byte unicast.
    Capture,
    /// Listen first, then 0x24 = e4 and 0x30 = max(highest 0x30 seen, devices + 1), clamped 2..7.
    Auto,
    /// 0x24 = e4, 0x30 = 05 (capture: DJM-A9 + 3x CDJ-3000)
    E4,
    /// 0x24 = f9, 0x30 = 04 (capture: DJM-A9 rig)
    F9,
    /// 0x24 = c0, 0x30 = 03 (capture: 2x CDJ-2000NXS2)
    C0,
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
enum Unicast {
    /// To every player (SuperTimecodeConverter's default).
    All,
    /// Only to players whose name has "3000".
    #[value(name = "3000")]
    Only3000,
    /// Never (the real Bridge sends none).
    Off,
}

#[derive(Parser, Debug)]
#[command(
    about = "Pro DJ Link test tool: DJM faders and VU, CDJ status, positions, tracks and waveforms"
)]
struct Args {
    /// Announce as the Bridge (DJM faders, and per the captures the players' status) or as a player.
    #[arg(long = "as", value_enum, default_value = "bridge")]
    identity: Identity,
    /// Bridge: identity bytes of the keep-alive.
    #[arg(long, value_enum, default_value = "capture")]
    profile: Profile,
    /// Bridge: override byte 0x30 of the keep-alive (otherwise from --profile).
    #[arg(long)]
    b30: Option<u8>,
    /// Bridge: also send the 95-byte keep-alive (number 5, "PIONEER DJ CORP" / "PRODJLINK BRIDGE") by unicast to
    /// the players, every 1.5 s, as SuperTimecodeConverter does; without it the players sent STC no status.
    /// Default: off with --profile capture, all otherwise.
    #[arg(long, value_enum)]
    unicast: Option<Unicast>,
    /// Player: the number to announce as (7..15 never collide with a real player).
    #[arg(long, default_value_t = 7)]
    player: u8,
    /// Player: bytes 0x21/0x35 of the keep-alive (3000x = 03/e4, beatlink = 02/64, 03-64, 02-e4).
    #[arg(long, default_value = "beatlink")]
    layout: String,
    /// Seconds to listen before announcing (devices, the network's 0x30 mark, the interface).
    #[arg(long, default_value_t = 5)]
    listen_secs: u64,
    /// Never send anything: only listen and record.
    #[arg(long)]
    passive: bool,
    /// Don't send the VU subscribe (0x57); faders (0x39) need only the keep-alive.
    #[arg(long)]
    no_subscribe: bool,
    /// Don't read tracks and waveforms from the players' media (NFS).
    #[arg(long)]
    no_tracks: bool,
    /// Our address on the DJ network (default: the interface on the first device's subnet).
    #[arg(long)]
    iface_ip: Option<Ipv4Addr>,
    /// Where keep-alives go (default: that interface's subnet broadcast address).
    #[arg(long)]
    broadcast: Option<Ipv4Addr>,
    /// Stop after this many minutes (0: until Ctrl+C).
    #[arg(long, default_value_t = 0)]
    minutes: u64,
    /// Folder for the .log, .jsonl and track files.
    #[arg(long, default_value = ".")]
    out: std::path::PathBuf,
    /// Run fake devices instead (a DJM-V10-LF and players) to test the tool on one computer.
    #[arg(long, alias = "simulate-djm")]
    simulate: bool,
    /// Fake devices: the DJM's address (players follow from .11 up), and the probe's address.
    #[arg(long, default_value = "127.0.0.2")]
    sim_ip: Ipv4Addr,
    #[arg(long, default_value = "127.0.0.1")]
    probe_ip: Ipv4Addr,
    /// Fake DJM: its own 0x30 mark; it accepts a Bridge only if that one's 0x30 is at least this, and only judges
    /// the first Bridge keep-alive (like the real one, per the captures).
    #[arg(long, default_value_t = 5)]
    sim_mark: u8,
    /// Fake players: how many (1..4); 1..3 are CDJ-3000X, 4 a CDJ-3000.
    #[arg(long, default_value_t = 4)]
    sim_players: u8,
    /// Fake players: the CDJ-3000X send status to a player only with Beat Link's keep-alive layout (02 / 64), as at
    /// the venue (2026-12-31). To a Bridge, fake players send status only after its join (hellos) or its 95-byte
    /// unicast keep-alive, as there.
    #[arg(long)]
    sim_x_needs_bridge: bool,
}

impl Args {
    fn unicast(&self) -> Unicast {
        self.unicast.unwrap_or(if self.profile == Profile::Capture {
            Unicast::Off
        } else {
            Unicast::All
        })
    }
    fn capture(&self) -> bool {
        self.identity == Identity::Bridge && self.profile == Profile::Capture
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.simulate {
        simulate(&args)
    } else {
        probe(&args)
    }
}

// ---------------------------------------------------------------------------------------------- output

struct Out {
    start: Instant,
    dir: std::path::PathBuf,
    log: Mutex<LineWriter<File>>,
    raw: Mutex<LineWriter<File>>,
}

impl Out {
    fn new(dir: &std::path::Path, prefix: &str) -> Result<(Arc<Out>, String)> {
        std::fs::create_dir_all(dir)?;
        let stamp = utc_stamp();
        let base = dir.join(format!("{prefix}-{stamp}"));
        let log = File::create(base.with_extension("log"))?;
        let raw = File::create(base.with_extension("jsonl"))?;
        Ok((
            Arc::new(Out {
                start: Instant::now(),
                dir: dir.to_owned(),
                log: Mutex::new(LineWriter::new(log)),
                raw: Mutex::new(LineWriter::new(raw)),
            }),
            base.display().to_string(),
        ))
    }
    fn t(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    fn say(&self, s: &str) {
        let line = format!("{:9.3}  {s}", self.t());
        println!("{line}");
        let _ = writeln!(self.log.lock().unwrap(), "{line}");
    }
    fn record(&self, dir: &str, port: u16, peer: SocketAddr, b: &[u8]) {
        let _ = writeln!(
            self.raw.lock().unwrap(),
            "{{\"t\":{:.4},\"dir\":\"{dir}\",\"port\":{port},\"peer\":\"{peer}\",\"len\":{},\"hex\":\"{}\"}}",
            self.t(),
            b.len(),
            b.iter().map(|x| format!("{x:02x}")).collect::<String>()
        );
    }
}

/// UTC date and time for file names, e.g. 20261231-141502.
fn utc_stamp() -> String {
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn mmss(ms: u64) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

// ---------------------------------------------------------------------------------------------- sockets

fn bind(ip: Ipv4Addr, port: u16) -> Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.set_broadcast(true)?;
    let _ = s.set_recv_buffer_size(1 << 20);
    s.bind(&SocketAddr::V4(SocketAddrV4::new(ip, port)).into()).with_context(|| {
        format!("UDP {ip}:{port} is in use (close the sequencer, the Bridge, ShowKontrol, rekordbox)")
    })?;
    let u: UdpSocket = s.into();
    u.set_read_timeout(Some(Duration::from_millis(200)))?;
    Ok(u)
}

type Packet = (u16, SocketAddr, Vec<u8>);
/// Our keep-alive, where it goes, our address, the 95-byte unicast keep-alive.
type Announce = (Vec<u8>, SocketAddr, Ipv4Addr, Option<Vec<u8>>);

fn spawn_rx(sock: UdpSocket, port: u16, tx: mpsc::Sender<Packet>, out: Arc<Out>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if tx.send((port, from, buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => out.say(&format!("receive on UDP {port} failed: {e}")),
            }
        }
    });
}

/// The interface whose subnet holds `peer`: (address, MAC, broadcast).
fn interface_for(peer: Ipv4Addr) -> Option<(Ipv4Addr, [u8; 6], Ipv4Addr)> {
    netdev::get_interfaces().into_iter().find_map(|i| {
        let mac = i.mac_addr.map(|m| m.octets()).unwrap_or([0; 6]);
        i.ipv4.iter().find_map(|n| {
            let bits = n.prefix_len();
            let mask = if bits == 0 {
                0
            } else {
                u32::MAX << (32 - bits)
            };
            let (a, p) = (u32::from(n.addr()), u32::from(peer));
            (a & mask == p & mask).then(|| (n.addr(), mac, Ipv4Addr::from(a | !mask)))
        })
    })
}

/// Players that take a peer for a device with a database server ask TCP 12523 for its port; unanswered, a
/// CDJ-2000NXS2 retried at ~25 connections a second until it froze (SuperTimecodeConverter issue #6). Logs each
/// connection and answers "port 0" (no database here), as STC does.
fn db_port_listener(out: Arc<Out>) {
    let l = match std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 12523)) {
        Ok(l) => l,
        Err(e) => {
            out.say(&format!(
                "TCP 12523 not available ({e}); not counting database-port queries"
            ));
            return;
        }
    };
    out.say("answering TCP 12523 (database-port queries from players) with port 0");
    std::thread::spawn(move || {
        let mut n = 0u64;
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            n += 1;
            let peer = c.peer_addr().map(|a| a.to_string()).unwrap_or_default();
            let _ = c.set_read_timeout(Some(Duration::from_millis(500)));
            let mut buf = [0u8; 32];
            let got = std::io::Read::read(&mut c, &mut buf).unwrap_or(0);
            let _ = c.write_all(&[0, 0]);
            if n <= 20 || n.is_multiple_of(100) {
                out.say(&format!(
                    "TCP 12523 query #{n} from {peer}: {} (a player asks for our database port; answered 0)",
                    String::from_utf8_lossy(&buf[..got]).trim_matches('\0')
                ));
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------- tracks (NFS)

/// Reads the track a player has loaded, from the medium it came from, and reports title, waveforms and grid.
/// Runs on the tokio runtime; `pdbs` keeps each medium's track list.
type Pdbs = Arc<
    tokio::sync::Mutex<HashMap<(Ipv4Addr, &'static str), Arc<Vec<deck_link::prolink::pdb::Track>>>>,
>;

async fn read_track(out: Arc<Out>, pdbs: Pdbs, deck: u8, src_ip: Ipv4Addr, s: pdl::CdjStatus) {
    let Some((path, slot_name)) = deck_link::prolink::slot_path(s.slot) else {
        out.say(&format!(
            "TRACK deck {deck}: slot {} is not USB or SD; not read",
            s.slot
        ));
        return;
    };
    let from = format!("player {} {slot_name} ({src_ip})", s.source);
    let started = Instant::now();
    let tracks = {
        let mut cache = pdbs.lock().await;
        match cache.get(&(src_ip, path)) {
            Some(t) => t.clone(),
            None => match deck_link::prolink::read_tracks(src_ip, path).await {
                Ok(t) => {
                    out.say(&format!(
                        "NFS {from}: export.pdb with {} tracks ({} ms)",
                        t.len(),
                        started.elapsed().as_millis()
                    ));
                    let t = Arc::new(t);
                    cache.insert((src_ip, path), t.clone());
                    t
                }
                Err(e) => {
                    out.say(&format!("NFS {from}: export.pdb not readable: {e}"));
                    return;
                }
            },
        }
    };
    let Some(t) = tracks.iter().find(|t| t.id == s.rekordbox_id).cloned() else {
        out.say(&format!(
            "TRACK deck {deck}: id {} not in export.pdb of {from}",
            s.rekordbox_id
        ));
        return;
    };
    out.say(&format!(
        "TRACK deck {deck}: {} – {} ({}), id {} from {from}",
        if t.artist.is_empty() { "?" } else { &t.artist },
        t.title,
        mmss(u64::from(t.duration) * 1000),
        t.id
    ));
    let a_started = Instant::now();
    let a = deck_link::prolink::read_analysis(src_ip, path, &t).await;
    let wave = |w: &Option<deck_link::Waveform>| {
        w.as_ref().map_or("none".to_owned(), |w| {
            format!(
                "{} points × {} bands ({:.1} ms/point)",
                w.points,
                w.bands.len(),
                w.seconds_per_point * 1000.0
            )
        })
    };
    let bpm = a.beats.first().map(|b| f64::from(b.bpm100) / 100.0);
    out.say(&format!(
        "WAVEFORM deck {deck}: overview {}, detail {}, grid {} beats{} ({} ms)",
        wave(&a.overview),
        wave(&a.detail),
        a.beats.len(),
        bpm.map(|b| format!(", {b:.2} BPM")).unwrap_or_default(),
        a_started.elapsed().as_millis()
    ));
    if let Some(w) = &a.overview {
        out.say(&format!("  overview: {}", sparkline(w, 72)));
    }
    // The analysis as the sequencer shows it, for a closer look.
    let key = format!("pdl:{}:{}:{}", s.source, s.slot, s.rekordbox_id);
    let found = deck_link::prolink::Found {
        track: t.clone(),
        analysis: a,
        from: from.clone(),
    };
    if let Some(info) = deck_link::prolink::track_info(&key, found, f64::from(t.duration)) {
        let file = out.dir.join(format!(
            "track-p{}-{}-{}.json",
            s.source, s.slot, s.rekordbox_id
        ));
        match serde_json::to_vec(&info).map(|b| std::fs::write(&file, b)) {
            Ok(Ok(())) => out.say(&format!("  saved {}", file.display())),
            _ => out.say(&format!("  could not save {}", file.display())),
        }
    }
}

/// The overview as one line of block characters (loudest band per column).
fn sparkline(w: &deck_link::Waveform, width: usize) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let bands = w.bands.len().max(1);
    if w.points == 0 {
        return String::new();
    }
    (0..width)
        .map(|c| {
            let (a, b) = (
                c * w.points / width,
                ((c + 1) * w.points / width).max(c * w.points / width + 1),
            );
            let peak = (a..b.min(w.points))
                .flat_map(|p| w.values[p * bands..(p + 1) * bands].iter().copied())
                .max()
                .unwrap_or(0);
            BLOCKS[usize::from(peak) * 7 / 255]
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------- probe

#[derive(Default)]
struct Seen {
    devices: BTreeMap<Ipv4Addr, KeepAlive>,
    mark: u8,
    counts: BTreeMap<(Ipv4Addr, u16, String), u64>,
    first: HashSet<(Ipv4Addr, u16, u8, usize)>,
    last: HashMap<(Ipv4Addr, u16, u8), Vec<u8>>,
    mixer: HashMap<Ipv4Addr, Mixer>,
    on_air: HashMap<Ipv4Addr, Vec<u8>>,
    vu_last_print: Option<Instant>,
    /// Per player: the last status line printed, the track asked for, the last position line.
    status: HashMap<u8, String>,
    status_from: HashMap<u8, Ipv4Addr>,
    tracks: HashSet<(u8, u8, u32)>,
    position_printed: HashMap<u8, Instant>,
}

fn label(port: u16, k: u8) -> String {
    match (port, k) {
        (KEEP_ALIVE_PORT, KEEP_ALIVE) => "keep-alive".into(),
        (BEAT_PORT, 0x28) => "beat".into(),
        (BEAT_PORT, 0x0b) => "precise position".into(),
        (BEAT_PORT, ON_AIR) => "channels on air".into(),
        (BEAT_PORT, VU) => "VU meters".into(),
        (_, MIXER_STATE) => "MIXER STATE (faders)".into(),
        (STATUS_PORT, CDJ_STATUS) => "CDJ status".into(),
        (STATUS_PORT, MIXER_STATUS) => "mixer status".into(),
        (_, k) => format!("type {k:02x}"),
    }
}

fn fader_bar(v: u8) -> String {
    let n = (usize::from(v) * 8).div_ceil(255);
    format!("{:<8}", "#".repeat(n))
}

struct Ctx<'a> {
    out: &'a Arc<Out>,
    rt: &'a tokio::runtime::Runtime,
    pdbs: &'a Pdbs,
    read_tracks: bool,
    our_ip: Option<Ipv4Addr>,
}

fn probe(args: &Args) -> Result<()> {
    let (out, base) = Out::new(&args.out, "djm-probe")?;
    let who = match args.identity {
        Identity::Bridge => format!(
            "as the Bridge, profile {:?}{}, 95-byte unicast keep-alive: {:?}",
            args.profile,
            args.b30
                .map(|b| format!(", 0x30 = {b:02x}"))
                .unwrap_or_default(),
            args.unicast()
        ),
        Identity::Player => format!(
            "as player {} (keep-alive layout {})",
            args.player, args.layout
        ),
    };
    out.say(&format!(
        "djm-probe {}: {who}{}{}{}; log {base}.log, packets {base}.jsonl",
        env!("CARGO_PKG_VERSION"),
        if args.passive {
            ", passive (sends nothing)"
        } else {
            ""
        },
        if args.no_subscribe {
            ", no VU subscribe"
        } else {
            ""
        },
        if args.no_tracks {
            ", no track reading"
        } else {
            ""
        }
    ));
    if args.identity == Identity::Player {
        if !(1..=15).contains(&args.player) {
            bail!("--player must be 1..15");
        }
        if !deck_link::prolink::set_layout(&args.layout) {
            bail!("--layout: one of 3000x, beatlink, 03-64, 02-e4");
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let pdbs: Pdbs = Arc::default();
    let any = Ipv4Addr::UNSPECIFIED;
    let (tx, rx) = mpsc::channel();
    let ka = bind(any, KEEP_ALIVE_PORT)?;
    let sub = bind(any, SUBSCRIBE_PORT)?;
    for (s, p) in [
        (ka.try_clone()?, KEEP_ALIVE_PORT),
        (bind(any, BEAT_PORT)?, BEAT_PORT),
        (bind(any, STATUS_PORT)?, STATUS_PORT),
        (sub.try_clone()?, SUBSCRIBE_PORT),
    ] {
        spawn_rx(s, p, tx.clone(), out.clone());
    }
    out.say("listening on UDP 50000, 50001, 50002 and 50006");
    if !args.passive {
        db_port_listener(out.clone());
    }

    let mut seen = Seen::default();
    let started = Instant::now();
    let stop_at = (args.minutes > 0).then(|| started + Duration::from_secs(args.minutes * 60));
    // keep-alive, where to, our address, the 95-byte unicast keep-alive
    let mut announce: Option<Announce> = None;
    // The Bridge's join (capture profile): packets due at a time, then keep-alives from `ka_from` on.
    let mut join: Vec<(Instant, Vec<u8>)> = Vec::new();
    let mut ka_from = Instant::now();
    let mut first_ka: Option<Instant> = None;
    let (mut last_ka, mut last_sub, mut last_summary) =
        (None::<Instant>, None::<Instant>, Instant::now());
    let mut warned_bridge = HashSet::new();

    loop {
        if stop_at.is_some_and(|t| Instant::now() >= t) {
            out.say("time is up");
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok((port, from, b)) => {
                out.record("in", port, from, &b);
                let ctx = Ctx {
                    out: &out,
                    rt: &rt,
                    pdbs: &pdbs,
                    read_tracks: !args.no_tracks,
                    our_ip: announce.as_ref().map(|a| a.2),
                };
                on_packet(&ctx, &mut seen, port, from, &b, &mut warned_bridge);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("receivers stopped"),
        }
        let now = Instant::now();

        // Announce after the listen window, with the identity fixed for the whole run.
        if announce.is_none()
            && !args.passive
            && now >= started + Duration::from_secs(args.listen_secs)
        {
            let peer = seen
                .devices
                .keys()
                .find(|ip| Some(**ip) != args.iface_ip)
                .copied();
            let iface = match (args.iface_ip, peer) {
                (Some(ip), _) => interface_for(ip).or(Some((ip, [0; 6], ip))),
                (None, Some(p)) => interface_for(p),
                (None, None) => None,
            };
            match iface {
                None => {
                    if last_summary.elapsed() >= Duration::from_secs(5) {
                        out.say("no device seen yet, so no interface to announce on; waiting (or give --iface-ip)");
                        last_summary = Instant::now();
                    }
                }
                Some((ip, mac, bcast)) => {
                    let others = seen
                        .devices
                        .values()
                        .filter(|d| d.name != BRIDGE_NAME)
                        .count();
                    let bcast = args.broadcast.unwrap_or(bcast);
                    let to = SocketAddr::V4(SocketAddrV4::new(bcast, KEEP_ALIVE_PORT));
                    let mac_s = mac
                        .iter()
                        .map(|x| format!("{x:02x}"))
                        .collect::<Vec<_>>()
                        .join(":");
                    let packet = match args.identity {
                        Identity::Bridge => {
                            let (dev, b30) = match args.profile {
                                Profile::Auto => {
                                    (0xe4, seen.mark.max(others as u8 + 1).clamp(2, 7))
                                }
                                Profile::E4 => (0xe4, 0x05),
                                Profile::F9 => (0xf9, 0x04),
                                Profile::C0 => (0xc0, 0x03),
                                Profile::Capture => (0xbe, (others as u8 + 1).clamp(2, 7)),
                            };
                            let b30 = args.b30.unwrap_or(b30);
                            out.say(&format!(
                                "announcing as {BRIDGE_NAME}: 0x24 = {dev:02x}, 0x30 = {b30:02x} (network mark {:02x}, \
                                 {others} devices); from {ip} mac {mac_s} to {to} every {} s",
                                seen.mark,
                                if args.capture() { "1.0" } else { "1.5" }
                            ));
                            if args.capture() {
                                let now = Instant::now();
                                for _ in 0..4 {
                                    join.push((now, bridge_hello().to_vec()));
                                }
                                for (i, b) in BRIDGE_CLAIMS.iter().enumerate() {
                                    let at = now + Duration::from_millis(620 + 310 * i as u64);
                                    join.push((
                                        at,
                                        bridge_claim(ip, mac, *b, i as u8 + 1).to_vec(),
                                    ));
                                }
                                ka_from = now + Duration::from_millis(4990);
                                out.say(
                                    "joining like the Bridge: 4 hellos (0x0a), 11 number claims (0x02) 0.31 s apart, \
                                     first keep-alive in 5 s",
                                );
                            }
                            (
                                bridge_keep_alive(dev, b30, mac, ip).to_vec(),
                                (args.unicast() != Unicast::Off).then(|| {
                                    out.say(&format!(
                                        "also sending the 95-byte keep-alive (number 5, PRODJLINK BRIDGE) by unicast \
                                         to {} every 1.5 s",
                                        if args.unicast() == Unicast::All { "every player" } else { "the CDJ-3000s" }
                                    ));
                                    bridge_unicast_keep_alive(5, mac, ip).to_vec()
                                }),
                            )
                        }
                        Identity::Player => {
                            let p = deck_link::prolink::keep_alive(
                                args.player,
                                mac,
                                ip,
                                others as u8 + 1,
                            );
                            out.say(&format!(
                                "announcing as player {} (layout {}: 0x21 = {:02x}, 0x35 = {:02x}); from {ip} mac {mac_s} \
                                 to {to} every 1.5 s",
                                args.player, args.layout, p[0x21], p[0x35]
                            ));
                            (p, None)
                        }
                    };
                    announce = Some((packet.0, to, ip, packet.1));
                }
            }
        }
        if let Some((packet, to, _, unicast)) = &announce {
            while join.first().is_some_and(|(at, _)| *at <= Instant::now()) {
                let (_, p) = join.remove(0);
                match ka.send_to(&p, to) {
                    Ok(_) => out.record("out", KEEP_ALIVE_PORT, *to, &p),
                    Err(e) => out.say(&format!("join packet to {to} failed: {e}")),
                }
            }
            let every = Duration::from_millis(if args.capture() { 1000 } else { 1500 });
            if Instant::now() >= ka_from && last_ka.is_none_or(|t| t.elapsed() >= every) {
                if last_ka.is_none() {
                    first_ka = Some(Instant::now());
                }
                match ka.send_to(packet, to) {
                    Ok(_) => out.record("out", KEEP_ALIVE_PORT, *to, packet),
                    Err(e) => out.say(&format!("keep-alive to {to} failed: {e}")),
                }
                if let Some(u) = unicast {
                    // Players only, never a mixer, never a real player 5 (our number in this packet).
                    let targets: Vec<Ipv4Addr> = seen
                        .devices
                        .values()
                        .filter(|d| d.device_type == 1 && d.number != 5 && d.name != BRIDGE_NAME)
                        .filter(|d| args.unicast() == Unicast::All || d.name.contains("3000"))
                        .map(|d| d.ip)
                        .collect();
                    for ip in targets {
                        let to = SocketAddr::V4(SocketAddrV4::new(ip, KEEP_ALIVE_PORT));
                        match ka.send_to(u, to) {
                            Ok(_) => out.record("out", KEEP_ALIVE_PORT, to, u),
                            Err(e) => out.say(&format!("95-byte keep-alive to {to} failed: {e}")),
                        }
                    }
                }
                last_ka = Some(Instant::now());
            }
            // The real Bridge subscribed once, 2 s after its first keep-alive; STC every second.
            let subscribe_now = args.identity == Identity::Bridge
                && !args.no_subscribe
                && first_ka.is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
                && last_sub.is_none_or(|t| {
                    t.elapsed() >= Duration::from_secs(if args.capture() { 10 } else { 1 })
                });
            if subscribe_now {
                let p = subscribe(if args.capture() { 0xd4 } else { 0x98 });
                for d in seen.devices.values().filter(|d| d.name.starts_with("DJM")) {
                    let to = SocketAddr::V4(SocketAddrV4::new(d.ip, BEAT_PORT));
                    match sub.send_to(&p, to) {
                        Ok(_) => out.record("out", SUBSCRIBE_PORT, to, &p),
                        Err(e) => out.say(&format!("VU subscribe to {to} failed: {e}")),
                    }
                }
                last_sub = Some(Instant::now());
            }
        }
        if last_summary.elapsed() >= Duration::from_secs(10) {
            summary(&out, &mut seen);
            last_summary = Instant::now();
        }
    }
    summary(&out, &mut seen);
    Ok(())
}

fn on_packet(
    ctx: &Ctx,
    seen: &mut Seen,
    port: u16,
    from: SocketAddr,
    b: &[u8],
    warned_bridge: &mut HashSet<Ipv4Addr>,
) {
    let out = ctx.out;
    let SocketAddr::V4(f) = from else { return };
    let ip = *f.ip();
    let Some(k) = kind(b) else {
        *seen
            .counts
            .entry((ip, port, format!("not Pro DJ Link ({} B)", b.len())))
            .or_insert(0) += 1;
        if seen.first.insert((ip, port, 0xff, b.len())) {
            out.say(&format!(
                "{from} → {port}: {} bytes, not Pro DJ Link: {}",
                b.len(),
                hex(b)
            ));
        }
        return;
    };
    let dev = b.get(0x21).copied().unwrap_or(0);
    *seen
        .counts
        .entry((
            ip,
            port,
            format!("{} dev {dev} ({} B)", label(port, k), b.len()),
        ))
        .or_insert(0) += 1;

    if let Some(d) = keep_alive(b) {
        if port != KEEP_ALIVE_PORT || Some(d.ip) == ctx.our_ip {
            return;
        }
        if d.name == BRIDGE_NAME && warned_bridge.insert(ip) {
            out.say(&format!(
                "WARNING: another Bridge/ShowKontrol at {ip} (0x24 = {:02x}, 0x30 = {:02x}). Close it: the DJM serves \
                 the first one it accepted.",
                d.number, d.b30
            ));
        }
        seen.mark = seen.mark.max(d.b30);
        if seen.devices.get(&d.ip).is_none_or(|o| o != &d) {
            out.say(&format!(
                "device {} (number {}) at {}: type {:02x}, 0x30 = {:02x}, 0x35 = {:02x}",
                d.name, d.number, d.ip, d.device_type, d.b30, d.b35
            ));
        }
        seen.devices.insert(d.ip, d);
        return;
    }
    let first = seen.first.insert((ip, port, k, b.len()));
    if first {
        out.say(&format!(
            "first {} from {from} on {port}: {} bytes: {}",
            label(port, k),
            b.len(),
            hex(b)
        ));
    }
    match (port, k) {
        (_, MIXER_STATE) => {
            if let Some(m) = mixer_state(b) {
                if seen.mixer.get(&ip) != Some(&m) {
                    let ch: Vec<String> = m
                        .faders
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!("{}:{v:3} {}", i + 1, fader_bar(*v)))
                        .collect();
                    out.say(&format!(
                        "FADERS {ip}  {}  master {:3} trim {:?}",
                        ch.join(" "),
                        m.master,
                        m.trims
                    ));
                    seen.mixer.insert(ip, m);
                }
            }
            let key = (ip, port, k);
            if let Some(old) = seen.last.get(&key) {
                if old.as_slice() != b {
                    out.say(&format!("  0x39 bytes changed: {}", changes(old, b)));
                }
            }
            seen.last.insert(key, b.to_vec());
        }
        (_, VU) => {
            if seen
                .vu_last_print
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            {
                if let Some(v) = vu(b) {
                    let s: Vec<String> = v
                        .iter()
                        .map(|(n, lit, _)| format!("{n} {lit:2}/15"))
                        .collect();
                    out.say(&format!("VU {ip}  {}", s.join("  ")));
                }
                seen.vu_last_print = Some(Instant::now());
            }
        }
        (BEAT_PORT, ON_AIR) => {
            if let Some(v) = on_air(b) {
                if seen.on_air.get(&ip) != Some(&v) {
                    out.say(&format!("ON AIR {ip}: channels {v:?}"));
                    seen.on_air.insert(ip, v);
                }
            }
        }
        (STATUS_PORT, CDJ_STATUS) => on_status(ctx, seen, ip, b),
        (BEAT_PORT, 0x0b) => {
            if let Some(p) = pdl::position(b) {
                let due = seen
                    .position_printed
                    .get(&p.device)
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
                if due {
                    out.say(&format!(
                        "POSITION deck {}: {} / {}, pitch {:+.2} %, tempo {}",
                        p.device,
                        mmss(u64::from(p.ms)),
                        mmss(u64::from(p.length_s) * 1000),
                        (p.pitch - 1.0) * 100.0,
                        p.tempo.map(|t| format!("{t:.1}")).unwrap_or("–".into())
                    ));
                    seen.position_printed.insert(p.device, Instant::now());
                }
            }
        }
        (BEAT_PORT, 0x28) => {}
        _ => {
            let key = (ip, port, k);
            if let Some(old) = seen.last.get(&key) {
                if old.as_slice() != b && !first {
                    out.say(&format!(
                        "{} from {ip} changed: {}",
                        label(port, k),
                        changes(old, b)
                    ));
                }
            }
            seen.last.insert(key, b.to_vec());
        }
    }
}

fn on_status(ctx: &Ctx, seen: &mut Seen, ip: Ipv4Addr, b: &[u8]) {
    let out = ctx.out;
    let Some(s) = pdl::cdj_status(b) else {
        out.say(&format!(
            "CDJ status from {ip} not readable ({} bytes)",
            b.len()
        ));
        return;
    };
    if seen.status_from.insert(s.device, ip) != Some(ip) {
        out.say(&format!(
            "STATUS from player {} at {ip} ({} bytes): it sends us its status",
            s.device,
            b.len()
        ));
    }
    let line = format!(
        "deck {}: {} track {}:{}:{} (type {}), {}, {}{}{} tempo {}, pitch {:+.2} %",
        s.device,
        if s.loaded() { "loaded" } else { "empty" },
        s.source,
        s.slot,
        s.rekordbox_id,
        s.track_type,
        match s.play_mode {
            0 => "no track",
            2 => "loading",
            3 => "playing",
            4 => "looping",
            5 => "paused",
            6 => "cued",
            7 => "cue play",
            9 => "searching",
            0x11 => "ended",
            _ => "other state",
        },
        if s.playing { "moving" } else { "still" },
        if s.master { ", MASTER" } else { "" },
        if s.on_air { ", on air" } else { "" },
        s.tempo().map(|t| format!("{t:.2}")).unwrap_or("–".into()),
        (s.pitch - 1.0) * 100.0
    );
    if seen.status.get(&s.device) != Some(&line) {
        out.say(&format!("STATUS {line}"));
        seen.status.insert(s.device, line);
    }
    let track = (s.source, s.slot, s.rekordbox_id);
    if ctx.read_tracks
        && s.loaded()
        && s.track_type == 1
        && s.rekordbox_id != 0
        && seen.tracks.insert(track)
    {
        // The medium is in the player the track came from (maybe another than the deck).
        let src = seen
            .devices
            .values()
            .find(|d| d.number == s.source)
            .map(|d| d.ip)
            .or_else(|| (s.source == s.device).then_some(ip));
        match src {
            Some(src_ip) => {
                ctx.rt.spawn(read_track(
                    ctx.out.clone(),
                    ctx.pdbs.clone(),
                    s.device,
                    src_ip,
                    s,
                ));
            }
            None => out.say(&format!(
                "TRACK deck {}: player {} (the medium) not seen yet",
                s.device, s.source
            )),
        }
    }
}

fn summary(out: &Out, seen: &mut Seen) {
    let counts = std::mem::take(&mut seen.counts);
    if counts.is_empty() {
        out.say("summary: nothing received in the last 10 s");
        return;
    }
    let mut by_ip: BTreeMap<Ipv4Addr, Vec<String>> = BTreeMap::new();
    for ((ip, port, what), n) in counts {
        by_ip
            .entry(ip)
            .or_default()
            .push(format!("{port} {what} ×{n}"));
    }
    for (ip, v) in by_ip {
        let name = seen
            .devices
            .get(&ip)
            .map(|d| d.name.as_str())
            .unwrap_or("?");
        out.say(&format!("summary {ip} ({name}): {}", v.join(", ")));
    }
    let djms = seen
        .devices
        .values()
        .filter(|d| d.name.starts_with("DJM"))
        .count();
    if djms > 0 && seen.mixer.is_empty() {
        out.say("summary: a DJM is on the network but sent no mixer state (0x39) to us");
    }
    let silent: Vec<String> = seen
        .devices
        .values()
        .filter(|d| {
            d.device_type == 1
                && (1..=6).contains(&d.number)
                && !seen.status_from.contains_key(&d.number)
        })
        .map(|d| format!("{} {} ({})", d.name, d.number, d.ip))
        .collect();
    if !silent.is_empty() {
        out.say(&format!(
            "summary: players seen but no status from them: {}",
            silent.join(", ")
        ));
    }
}

// ---------------------------------------------------------------------------------------------- fake devices

fn simulate(args: &Args) -> Result<()> {
    let (out, base) = Out::new(&args.out, "djm-sim")?;
    let n_players = args.sim_players.clamp(0, 4);
    out.say(&format!(
        "fake DJM-V10-LF at {} and {n_players} players, sending to {}; mark {:02x}{}; log {base}.log",
        args.sim_ip,
        args.probe_ip,
        args.sim_mark,
        if args.sim_x_needs_bridge { "; the CDJ-3000X answer only a Bridge" } else { "" }
    ));
    let (tx, rx) = mpsc::channel();
    let ka = bind(args.sim_ip, KEEP_ALIVE_PORT)?;
    let beat = bind(args.sim_ip, BEAT_PORT)?;
    spawn_rx(ka.try_clone()?, KEEP_ALIVE_PORT, tx.clone(), out.clone());
    spawn_rx(beat.try_clone()?, BEAT_PORT, tx, out.clone());
    let send = UdpSocket::bind(SocketAddrV4::new(args.sim_ip, 0))?;
    let o = args.sim_ip.octets();
    let players: Vec<(u8, &str, UdpSocket)> = (1..=n_players)
        .map(|n| {
            let ip = Ipv4Addr::new(o[0], o[1], o[2], 10 + n);
            let name = if n == 4 { "CDJ-3000" } else { "CDJ-3000X" };
            let s = bind(ip, KEEP_ALIVE_PORT)?;
            s.set_nonblocking(true)?;
            Ok((n, name, s))
        })
        .collect::<Result<_>>()?;
    let mut got_unicast: HashSet<u8> = HashSet::new();
    let mut joined = false;
    let to = |port| SocketAddr::V4(SocketAddrV4::new(args.probe_ip, port));

    let start = Instant::now();
    let mut judged = None::<bool>;
    let mut announced: Option<(u8, u8)> = None; // device type and byte 0x35 of the probe's keep-alive
    let mut vu_until = None::<Instant>;
    let (mut last_ka, mut last_state, mut last_vu, mut last_status, mut last_pos) = (
        None::<Instant>,
        None::<Instant>,
        None::<Instant>,
        None::<Instant>,
        None::<Instant>,
    );
    let stop_at = (args.minutes > 0).then(|| start + Duration::from_secs(args.minutes * 60));
    loop {
        if stop_at.is_some_and(|t| Instant::now() >= t) {
            break;
        }
        if let Ok((port, from, b)) = rx.recv_timeout(Duration::from_millis(5)) {
            out.record("in", port, from, &b);
            if let Some(d) = keep_alive(&b) {
                if announced.is_none() {
                    out.say(&format!(
                        "probe announced from {from}: {} number {:02x}, type {:02x}",
                        d.name, d.number, d.device_type
                    ));
                }
                announced = Some((d.device_type, d.b35));
                if d.name == BRIDGE_NAME && judged.is_none() {
                    let ok = d.b30 >= args.sim_mark;
                    out.say(&format!(
                        "DJM: first Bridge keep-alive (0x24 = {:02x}, 0x30 = {:02x}): {}",
                        d.number,
                        d.b30,
                        if ok {
                            "accepted, sending faders"
                        } else {
                            "REFUSED for good (0x30 below our mark)"
                        }
                    ));
                    judged = Some(ok);
                }
            } else if kind(&b) == Some(0x0a) && !joined {
                out.say(&format!(
                    "players: Bridge hello from {from}: it joins like the real one"
                ));
                joined = true;
            } else if kind(&b) == Some(SUBSCRIBE)
                && b.len() >= 0x25
                && b[0x21] == 0x98
                && b[0x24] == 1
            {
                if vu_until.is_none() {
                    out.say(&format!(
                        "DJM: VU subscribe from {from}: streaming VU meters"
                    ));
                }
                vu_until = Some(Instant::now() + Duration::from_secs(3));
            }
        }
        for (n, name, s) in &players {
            let mut buf = [0u8; 512];
            while let Ok((len, from)) = s.recv_from(&mut buf) {
                out.record("in", KEEP_ALIVE_PORT, from, &buf[..len]);
                if len == 95 && &buf[74..90] == b"PRODJLINK BRIDGE" && got_unicast.insert(*n) {
                    out.say(&format!(
                        "{name} {n}: 95-byte Bridge keep-alive from {from}: sending it status"
                    ));
                }
            }
        }
        let now = Instant::now();
        let t = start.elapsed().as_secs_f64();
        if last_ka.is_none_or(|l| l.elapsed() >= Duration::from_millis(1500)) {
            let _ = send.send_to(
                &djm_keep_alive("DJM-V10-LF", args.sim_ip, args.sim_mark),
                to(KEEP_ALIVE_PORT),
            );
            for (n, name, s) in &players {
                let ip = Ipv4Addr::new(o[0], o[1], o[2], 10 + n);
                let _ = s.send_to(&cdj_keep_alive(name, *n, ip), to(KEEP_ALIVE_PORT));
            }
            // Channels on air: the channels of the playing players.
            let mut on = vec![0u8; 0x2f];
            on[..10].copy_from_slice(MAGIC);
            on[0x0a] = ON_AIR;
            on[0x20] = 0x03;
            on[0x21] = 33;
            on[0x24] = 1;
            on[0x26] = 1;
            let _ = send.send_to(&on, to(BEAT_PORT));
            last_ka = Some(now);
        }
        if judged == Some(true)
            && last_state.is_none_or(|l| l.elapsed() >= Duration::from_millis(250))
        {
            // Each channel's fader sweeps at its own pace.
            let mut f = [0u8; 6];
            for (i, v) in f.iter_mut().enumerate() {
                let x = ((t / (4.0 + i as f64)) * std::f64::consts::TAU).sin() * 0.5 + 0.5;
                *v = (x * 255.0).round() as u8;
            }
            let _ = send.send_to(&fake_mixer_state(&f, 200), to(STATUS_PORT));
            last_state = Some(now);
        }
        if vu_until.is_some_and(|u| now < u)
            && last_vu.is_none_or(|l| l.elapsed() >= Duration::from_millis(33))
        {
            let mut lit = [0usize; 8];
            for (i, v) in lit.iter_mut().enumerate() {
                *v = (((t * 3.0 + i as f64).sin() * 0.5 + 0.5) * 15.0) as usize;
            }
            let _ = send.send_to(&fake_vu(&lit), to(BEAT_PORT));
            last_vu = Some(now);
        }
        // Players: status 5 times a second, position every 30 ms, once the probe has announced itself.
        let Some((probe_type, probe_b35)) = announced else {
            continue;
        };
        let answers = |n: u8, name: &str| {
            if probe_type == 0x05 {
                joined || got_unicast.contains(&n)
            } else {
                !(args.sim_x_needs_bridge && name == "CDJ-3000X" && probe_b35 != 0x64)
            }
        };
        if last_status.is_none_or(|l| l.elapsed() >= Duration::from_millis(200)) {
            for (n, name, s) in &players {
                if answers(*n, name) {
                    let playing = *n % 2 == 1;
                    let beat = if playing {
                        (t * 124.0 / 60.0) as u32 + 1
                    } else {
                        1
                    };
                    let p = fake_cdj_status(name, *n, 70 + u32::from(*n), playing, 12400, beat);
                    let _ = s.send_to(&p, to(STATUS_PORT));
                }
            }
            last_status = Some(now);
        }
        if last_pos.is_none_or(|l| l.elapsed() >= Duration::from_millis(30)) {
            for (n, name, s) in &players {
                if answers(*n, name) {
                    let ms = if *n % 2 == 1 { (t * 1000.0) as u32 } else { 0 };
                    let _ = s.send_to(&fake_position(name, *n, 398, ms, 1240), to(BEAT_PORT));
                }
            }
            last_pos = Some(now);
        }
    }
    Ok(())
}
