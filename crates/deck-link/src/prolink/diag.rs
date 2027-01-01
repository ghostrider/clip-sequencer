//! Diagnostics for "Pro DJ Link direct" (while that source runs, if the environment sets SEQ_PRODJLINK_DIAG=1): logs every kind of packet the app gets on
//! UDP 50000..50002, from which address, with hex dumps and the bytes that change, plus a count summary every
//! few seconds. For finding out what a player sends (or doesn't), e.g. CDJ-3000X firmware that stops sending its
//! status to us. Verbose on purpose: the log of a test run is the evidence.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::MAGIC;

/// Positions (30 ms) and beats are dumped at most this often per sender; everything else on every change.
const FAST_DUMP: Duration = Duration::from_secs(5);
/// Changed packets of one kind and sender are logged at most this often.
const CHANGE_EVERY: Duration = Duration::from_secs(1);
/// Packets that aren't Pro DJ Link: every one is logged up to this many per sender, then one a second.
const ODD_FULL: u32 = 50;
/// Longest dump (bytes).
const DUMP_MAX: usize = 0x240;
/// Most changed offsets listed in one line.
const CHANGES_MAX: usize = 48;

#[derive(Default)]
struct Inner {
    first: HashSet<(String, u16, Option<u8>, u8, usize)>,
    counts: BTreeMap<String, BTreeMap<(u16, String), u64>>,
    last: HashMap<(String, u16, Option<u8>, u8), Vec<u8>>,
    dumped: HashMap<(String, u16, Option<u8>, u8), Instant>,
    odd: HashMap<String, (u32, Option<Instant>)>,
}

#[derive(Default)]
pub struct Diag {
    on: std::sync::atomic::AtomicBool,
    inner: Mutex<Inner>,
}

/// The packet's kind (byte 0x0a) if it has the Pro DJ Link header.
pub fn kind_of(b: &[u8]) -> Option<u8> {
    (b.len() > 0x0a && &b[..10] == MAGIC).then(|| b[0x0a])
}

pub fn label(port: u16, kind: Option<u8>) -> String {
    match (port, kind) {
        (_, None) => "not Pro DJ Link".into(),
        (50000, Some(0x06)) => "keep-alive".into(),
        (50000, Some(0x0a)) => "hello".into(),
        (50000, Some(0x00 | 0x02 | 0x04)) => format!("number claim (type {:02x})", kind.unwrap()),
        (50000, Some(0x08)) => "number conflict".into(),
        (50001, Some(0x28)) => "beat".into(),
        (50001, Some(0x0b)) => "precise position".into(),
        (50001, Some(0x03)) => "channels on air".into(),
        (50001, Some(0x02)) => "fader start".into(),
        (50001, Some(0x2a)) => "sync control".into(),
        (50001, Some(0x26)) => "master handoff request".into(),
        (50001, Some(0x27)) => "master handoff response".into(),
        (50002, Some(0x0a)) => "CDJ status".into(),
        (50002, Some(0x29)) => "mixer status".into(),
        (50002, Some(0x05)) => "media query".into(),
        (50002, Some(0x06)) => "media response".into(),
        (50002, Some(0x19 | 0x1a)) => "load track".into(),
        (_, Some(k)) => format!("type {k:02x}"),
    }
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len().min(DUMP_MAX) * 3 + 16);
    for (i, x) in b.iter().take(DUMP_MAX).enumerate() {
        if i > 0 {
            s.push(if i % 16 == 0 { '|' } else { ' ' });
        }
        let _ = write!(s, "{x:02x}");
    }
    if b.len() > DUMP_MAX {
        let _ = write!(s, " … ({} more)", b.len() - DUMP_MAX);
    }
    s
}

/// Offsets whose byte changed: `0x7b 05→03, 0x89 00→40, …`.
pub fn changes(old: &[u8], new: &[u8]) -> String {
    let mut v = Vec::new();
    for i in 0..old.len().max(new.len()) {
        let (a, b) = (old.get(i), new.get(i));
        if a != b {
            v.push(match (a, b) {
                (Some(a), Some(b)) => format!("0x{i:02x} {a:02x}→{b:02x}"),
                (None, Some(b)) => format!("0x{i:02x} +{b:02x}"),
                (Some(a), None) => format!("0x{i:02x} {a:02x}→gone"),
                (None, None) => unreachable!(),
            });
        }
    }
    let n = v.len();
    v.truncate(CHANGES_MAX);
    let mut s = v.join(", ");
    if n > CHANGES_MAX {
        let _ = write!(s, ", … ({} more)", n - CHANGES_MAX);
    }
    s
}

fn name_of(b: &[u8]) -> String {
    let at = if b.len() > 0x0b && b[0x0a] == 0x06 {
        0x0c
    } else {
        0x0b
    };
    b.get(at..(at + 20).min(b.len()))
        .unwrap_or_default()
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| {
            if c.is_ascii_graphic() || c == b' ' {
                c as char
            } else {
                '?'
            }
        })
        .collect()
}

impl Diag {
    pub fn set(&self, on: bool) {
        self.on.store(on, std::sync::atomic::Ordering::Relaxed);
        if on {
            log::info!(
                "diag: on (every packet kind on UDP 50000..50002 is logged with its sender; summary every {} s)",
                super::direct::SUMMARY.as_secs()
            );
            for i in netdev::get_interfaces() {
                for n in &i.ipv4 {
                    log::info!(
                        "diag: interface {} ({}): {}/{} mac {:?} up {}",
                        i.friendly_name.as_deref().unwrap_or(&i.name),
                        i.name,
                        n.addr(),
                        n.prefix_len(),
                        i.mac_addr.map(|m| m.to_string()),
                        i.is_up()
                    );
                }
            }
        }
    }
    pub fn on(&self) -> bool {
        self.on.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// One received packet.
    pub fn packet(&self, port: u16, from: SocketAddr, b: &[u8]) {
        if !self.on() {
            return;
        }
        let kind = kind_of(b);
        let what = label(port, kind);
        let ip = from.ip().to_string();
        // The sender's number: 0x24 in keep-alives, 0x21 in the others.
        let at = if port == 50000 && kind == Some(0x06) {
            0x24
        } else {
            0x21
        };
        // The status to a Bridge has it at 0x24; its position packets carry no readable number (0x21 changes from
        // packet to packet, 0x80..0xff): counted together as device 0, not as up to 128 devices.
        let at = if port == 50002 && kind == Some(0x0a) {
            0x24
        } else {
            at
        };
        let dev = b.get(at).copied().filter(|_| kind.is_some()).unwrap_or(0);
        let dev = if port == 50001 && kind == Some(0x0b) && dev > 15 {
            0
        } else {
            dev
        };
        let mut g = self.inner.lock().unwrap();
        *g.counts
            .entry(ip.clone())
            .or_default()
            .entry((port, format!("{what} dev {dev} ({} B)", b.len())))
            .or_insert(0) += 1;
        if kind.is_none() {
            let e = g.odd.entry(ip.clone()).or_insert((0, None));
            e.0 += 1;
            let log_it =
                e.0 <= ODD_FULL || e.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
            if log_it {
                e.1 = Some(Instant::now());
                let n = e.0;
                drop(g);
                log::info!(
                    "diag: {ip}:{} → {port}: {} bytes that are not Pro DJ Link (#{n}): {}",
                    from.port(),
                    b.len(),
                    hex(b)
                );
            }
            return;
        }
        let first = g.first.insert((ip.clone(), port, kind, dev, b.len()));
        if first {
            log::info!(
                "diag: first {what} from {ip}:{} on {port}: {} bytes, device {dev}, name \"{}\": {}",
                from.port(),
                b.len(),
                name_of(b),
                hex(b)
            );
        }
        let key = (ip.clone(), port, kind, dev);
        let fast = matches!((port, kind), (50001, Some(0x28 | 0x0b)));
        if fast {
            let due = g.dumped.get(&key).is_none_or(|t| t.elapsed() >= FAST_DUMP);
            if due && !first {
                g.dumped.insert(key, Instant::now());
                log::info!("diag: {what} from {ip} device {dev}: {}", hex(b));
            } else if first {
                g.dumped.insert(key, Instant::now());
            }
            return;
        }
        // Changes: at most one line a second per sender and kind, against the last state logged.
        if let Some(old) = g.last.get(&key) {
            let due = g
                .dumped
                .get(&key)
                .is_none_or(|t| t.elapsed() >= CHANGE_EVERY);
            if old.as_slice() == b || !due {
                return;
            }
        }
        g.dumped.insert(key.clone(), Instant::now());
        let old = g.last.insert(key, b.to_vec());
        match old {
            Some(old) => {
                log::info!(
                    "diag: {what} from {ip} device {dev} changed: {}",
                    changes(&old, b)
                );
            }
            None if !first => {
                log::info!("diag: {what} from {ip} device {dev}: {}", hex(b));
            }
            _ => {}
        }
    }

    /// Our own packet, as sent.
    pub fn sent(&self, port: u16, to: SocketAddr, b: &[u8]) {
        if !self.on() {
            return;
        }
        let kind = kind_of(b);
        let key = ("us".to_owned(), port, kind, 0);
        let mut g = self.inner.lock().unwrap();
        *g.counts
            .entry(format!("us → {}", to.ip()))
            .or_default()
            .entry((port, label(port, kind)))
            .or_insert(0) += 1;
        match g.last.insert(key, b.to_vec()) {
            None => log::info!("diag: we send {} to {to}: {}", label(port, kind), hex(b)),
            Some(old) if old != b => log::info!(
                "diag: our {} to {to} changed: {}",
                label(port, kind),
                changes(&old, b)
            ),
            _ => {}
        }
    }

    /// Logs and clears the counts: one line per sender.
    pub fn summary(&self, secs: u64) {
        if !self.on() {
            return;
        }
        let counts = std::mem::take(&mut self.inner.lock().unwrap().counts);
        if counts.is_empty() {
            log::info!("diag: nothing received in the last {secs} s");
            return;
        }
        for (ip, c) in counts {
            let parts: Vec<String> = c
                .into_iter()
                .map(|((port, what), n)| format!("{port} {what} ×{n}"))
                .collect();
            log::info!("diag {secs} s: {ip}: {}", parts.join(", "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_changes() {
        assert_eq!(hex(&[0x51, 0x73, 0x70]), "51 73 70");
        let b: Vec<u8> = (0..18).collect();
        assert!(hex(&b).contains("0f|10 11"));
        assert_eq!(changes(&[1, 2, 3], &[1, 9, 3, 4]), "0x01 02→09, 0x03 +04");
        assert_eq!(changes(&[1, 2], &[1]), "0x01 02→gone");
    }

    #[test]
    fn labels() {
        let mut b = vec![0u8; 0x30];
        b[..10].copy_from_slice(MAGIC);
        b[0x0a] = 0x0a;
        assert_eq!(label(50002, kind_of(&b)), "CDJ status");
        assert_eq!(label(50000, kind_of(&b[..5])), "not Pro DJ Link");
        assert_eq!(label(50001, Some(0x77)), "type 77");
    }
}
