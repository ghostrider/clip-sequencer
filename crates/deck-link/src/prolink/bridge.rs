//! Announcing as the PRO DJ LINK Bridge ("TCS-SHOWKONTROL") instead of as a player. A DJM sends its channel
//! faders (mixer state, type 0x39) only to a Bridge, and the players send it their status and positions too.
//!
//! The packets are the ones the real Bridge sent in our capture with a DJM-V10, three CDJ-3000X and a CDJ-3000
//! (2026-12-31, `tools/djm-probe`, `docs/prodjlink-notes.md`): four hellos (type 0x0a) at once; from 0.62 s on,
//! eleven number claims (type 0x02) 0.31 s apart; 5 s after the hellos its first keep-alive (0x24 = be, 0x30 = the
//! number of devices including itself), then one every second. The DJM sent its first mixer state 26 ms after
//! that keep-alive. With the 54-byte keep-alive alone (SuperTimecodeConverter's way) the DJM-V10 sent no faders,
//! and the players no status. The Bridge's layouts are not documented by AlphaTheta; byte 0x2e of the claims is
//! replayed as captured, its meaning unknown.

use std::net::Ipv4Addr;
use std::time::Duration;

use super::MAGIC;

/// The name the Bridge announces itself with.
pub const NAME: &str = "TCS-SHOWKONTROL";
/// Byte 0x24 of its keep-alive (its device number) in our capture.
pub const NUMBER: u8 = 0xbe;
/// Keep-alive interval of the real Bridge.
pub const EVERY: Duration = Duration::from_millis(1000);

/// Byte 0x2e of the eleven number claims, in order, as captured.
const CLAIMS: [u8; 11] = [
    0xed, 0xea, 0xeb, 0xe8, 0xe9, 0xd6, 0xd7, 0xd4, 0xd5, 0xd2, 0xd3,
];
/// The first claim after the hellos, the gap between claims, and the first keep-alive (all from the hellos).
const FIRST_CLAIM: Duration = Duration::from_millis(620);
const CLAIM_GAP: Duration = Duration::from_millis(310);
pub const FIRST_KEEP_ALIVE: Duration = Duration::from_millis(4990);

fn header(kind: u8, len: usize, tail: u8) -> Vec<u8> {
    let mut p = vec![0u8; len];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = kind;
    p[0x0c..0x0c + NAME.len()].copy_from_slice(NAME.as_bytes());
    p[0x20] = 0x01;
    p[0x21] = 0x01;
    p[0x23] = tail;
    p
}

/// The hello (type 0x0a, 37 bytes).
pub fn hello() -> Vec<u8> {
    let mut p = header(0x0a, 37, 0x25);
    p[0x24] = 0x05;
    p
}

/// Number claim `seq` (1..11; type 0x02, 50 bytes).
pub fn claim(seq: u8, ip: Ipv4Addr, mac: [u8; 6]) -> Vec<u8> {
    let mut p = header(0x02, 50, 0x32);
    p[0x24..0x28].copy_from_slice(&ip.octets());
    p[0x28..0x2e].copy_from_slice(&mac);
    p[0x2e] = CLAIMS[(seq.clamp(1, 11) - 1) as usize];
    p[0x2f] = seq;
    p[0x30] = 0x05;
    p
}

/// The keep-alive (type 0x06, 54 bytes; device type 0x05 at 0x34). `devices`: the devices on the network
/// including us (the real Bridge sent 06 with five other devices).
pub fn keep_alive(ip: Ipv4Addr, mac: [u8; 6], devices: u8) -> Vec<u8> {
    let mut p = header(0x06, 54, 0x36);
    p[0x24] = NUMBER;
    p[0x26..0x2c].copy_from_slice(&mac);
    p[0x2c..0x30].copy_from_slice(&ip.octets());
    p[0x30] = devices.clamp(2, 7);
    p[0x34] = 0x05;
    p[0x35] = 0x20;
    p
}

/// The join's packets due `since` the hellos, from step `next` on: (the next step, the packets to send now).
/// Steps 0..3 are the hellos, 4..14 the claims; after step 15 the keep-alives follow (`FIRST_KEEP_ALIVE`).
pub fn join_due(next: usize, since: Duration, ip: Ipv4Addr, mac: [u8; 6]) -> (usize, Vec<Vec<u8>>) {
    let mut out = Vec::new();
    let mut n = next;
    while n < 15 {
        let at = if n < 4 {
            Duration::ZERO
        } else {
            FIRST_CLAIM + CLAIM_GAP * (n as u32 - 4)
        };
        if since < at {
            break;
        }
        out.push(if n < 4 {
            hello()
        } else {
            claim(n as u8 - 3, ip, mac)
        });
        n += 1;
    }
    (n, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Byte for byte as the real Bridge sent them in our capture (2026-12-31), from 192.168.178.38.
    #[test]
    fn as_the_bridge_sent_them() {
        let (ip, mac) = (
            Ipv4Addr::new(192, 168, 178, 38),
            [0x9c, 0x69, 0xd3, 0xbf, 0x81, 0x42],
        );
        let head = "5173707431576d4a4f4c";
        let name = "5443532d53484f574b4f4e54524f4c 0000000000";
        assert_eq!(
            hello(),
            unhex(&format!("{head} 0a 00 {name} 01 01 00 25 05"))
        );
        assert_eq!(
            claim(1, ip, mac),
            unhex(&format!(
                "{head} 02 00 {name} 01 01 00 32 c0a8b226 9c69d3bf8142 ed 01 05 00"
            ))
        );
        assert_eq!(claim(11, ip, mac)[0x2e..], [0xd3, 0x0b, 0x05, 0x00]);
        assert_eq!(
            keep_alive(ip, mac, 6),
            unhex(&format!(
                "{head} 06 00 {name} 01 01 00 36 be 00 9c69d3bf8142 c0a8b226 06 000000 05 20"
            ))
        );
    }

    #[test]
    fn the_join_in_time() {
        let (ip, mac) = (Ipv4Addr::new(10, 0, 0, 1), [0; 6]);
        let (n, now) = join_due(0, Duration::ZERO, ip, mac);
        assert_eq!((n, now.len()), (4, 4), "four hellos at once");
        assert!(now.iter().all(|p| p[0x0a] == 0x0a));
        let (n, now) = join_due(n, Duration::from_millis(700), ip, mac);
        assert_eq!(
            (n, now.len(), now[0][0x2f]),
            (5, 1, 1),
            "the first claim at 0.62 s"
        );
        let (n, now) = join_due(n, Duration::from_secs(10), ip, mac);
        assert_eq!(
            (n, now.len(), now[9][0x2f]),
            (15, 10, 11),
            "the rest, up to claim 11"
        );
        assert!(join_due(n, Duration::from_secs(20), ip, mac).1.is_empty());
    }
}
