//! Pro DJ Link packets for the Bridge approach. Nothing here is documented by AlphaTheta: the layouts come from
//! SuperTimecodeConverter (MIT, `ProDJLinkInput.h`: sendBridgeKeepalive, sendBridgeSubscribe, handleMixerPacket,
//! handleVuMeterPacket; built from captures of the real Bridge) and Deep Symmetry's dysentery notes (Stagehand page).

use std::net::Ipv4Addr;

pub const MAGIC: &[u8; 10] = b"Qspt1WmJOL";
pub const BRIDGE_NAME: &str = "TCS-SHOWKONTROL";

pub const KEEP_ALIVE: u8 = 0x06;
pub const ON_AIR: u8 = 0x03;
pub const CDJ_STATUS: u8 = 0x0a;
pub const MIXER_STATUS: u8 = 0x29;
pub const MIXER_STATE: u8 = 0x39;
pub const SUBSCRIBE: u8 = 0x57;
pub const VU: u8 = 0x58;

/// The packet's type (byte 0x0a) if it has the Pro DJ Link header.
pub fn kind(b: &[u8]) -> Option<u8> {
    (b.len() > 0x0a && &b[..10] == MAGIC).then(|| b[0x0a])
}

pub fn name_at(b: &[u8], at: usize) -> String {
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

/// The Bridge's 54-byte keep-alive (broadcast to UDP 50000 every 1.5 s). Only `dev` (0x24) and `b30` (0x30) vary
/// between captures of real Bridges: (f9, 04), (c0, 03), (e4, 05).
pub fn bridge_keep_alive(dev: u8, b30: u8, mac: [u8; 6], ip: Ipv4Addr) -> [u8; 54] {
    let mut p = [0u8; 54];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = KEEP_ALIVE;
    p[0x0c..0x0c + BRIDGE_NAME.len()].copy_from_slice(BRIDGE_NAME.as_bytes());
    p[0x20] = 0x01;
    p[0x21] = 0x01;
    p[0x23] = 0x36;
    p[0x24] = dev;
    p[0x26..0x2c].copy_from_slice(&mac);
    p[0x2c..0x30].copy_from_slice(&ip.octets());
    p[0x30] = b30;
    p[0x34] = 0x05;
    p[0x35] = 0x20;
    p
}

/// How the real PRO DJ LINK Bridge joined in our capture with a DJM-V10, three CDJ-3000X and a CDJ-3000
/// (2026-12-31, `bridge-20261231-165731.pcapng`): four of these hellos (type 0x0a, 37 bytes) at once, ...
pub fn bridge_hello() -> [u8; 37] {
    let mut p = [0u8; 37];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = 0x0a;
    p[0x0c..0x0c + BRIDGE_NAME.len()].copy_from_slice(BRIDGE_NAME.as_bytes());
    p[0x20] = 0x01;
    p[0x21] = 0x01;
    p[0x23] = 0x25;
    p[0x24] = 0x05;
    p
}

/// ... then, from 0.62 s on, eleven of these (type 0x02, 50 bytes) 0.31 s apart, `seq` 1..11, with byte 0x2e from
/// [`BRIDGE_CLAIMS`] (meaning unknown; replayed as captured), and its first keep-alive (0x24 = be, 0x30 = 06) 5 s
/// after the hellos. The DJM sent its first mixer state 26 ms after that keep-alive.
pub fn bridge_claim(ip: Ipv4Addr, mac: [u8; 6], b2e: u8, seq: u8) -> [u8; 50] {
    let mut p = [0u8; 50];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = 0x02;
    p[0x0c..0x0c + BRIDGE_NAME.len()].copy_from_slice(BRIDGE_NAME.as_bytes());
    p[0x20] = 0x01;
    p[0x21] = 0x01;
    p[0x23] = 0x32;
    p[0x24..0x28].copy_from_slice(&ip.octets());
    p[0x28..0x2e].copy_from_slice(&mac);
    p[0x2e] = b2e;
    p[0x2f] = seq;
    p[0x30] = 0x05;
    p
}

/// Byte 0x2e of the Bridge's eleven number claims, in order, as captured.
pub const BRIDGE_CLAIMS: [u8; 11] = [
    0xed, 0xea, 0xeb, 0xe8, 0xe9, 0xd6, 0xd7, 0xd4, 0xd5, 0xd2, 0xd3,
];

/// The 95-byte keep-alive STC sends by unicast to each player besides the 54-byte broadcast: number 5, and the
/// strings "PIONEER DJ CORP" / "PRODJLINK BRIDGE" from byte 54 (as SuperTimecodeConverter builds it). Per STC's
/// history, with the broadcast alone the players sent it no status; the captures of the real Bridge show none of
/// these, so it is not the Bridge's own behaviour. Never broadcast it: a DJM that sees two identities from one
/// address refuses the faders.
pub fn bridge_unicast_keep_alive(number: u8, mac: [u8; 6], ip: Ipv4Addr) -> [u8; 95] {
    let mut p = [0u8; 95];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = KEEP_ALIVE;
    p[0x0c..0x0c + BRIDGE_NAME.len()].copy_from_slice(BRIDGE_NAME.as_bytes());
    p[0x20] = 0x01;
    p[0x21] = 0x01;
    p[0x23] = 0x36;
    p[0x24] = number;
    p[0x26..0x2c].copy_from_slice(&mac);
    p[0x2c..0x30].copy_from_slice(&ip.octets());
    p[0x35] = 0x20;
    p[54..54 + 15].copy_from_slice(b"PIONEER DJ CORP");
    p[74..74 + 16].copy_from_slice(b"PRODJLINK BRIDGE");
    p[94] = b'C';
    p
}

/// The 40-byte VU subscribe (type 0x57), unicast to the DJM's UDP 50001 from source port 50006, every second.
/// Byte 0x21 = 98 as the real Bridge sends it (other values got no answer).
/// Byte 0x21: 98 in STC's captures, d4 in ours of the real Bridge with the DJM-V10 (2026-12-31).
pub fn subscribe(b21: u8) -> [u8; 40] {
    let mut p = [0u8; 40];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = SUBSCRIBE;
    p[0x0b..0x0b + BRIDGE_NAME.len()].copy_from_slice(BRIDGE_NAME.as_bytes());
    p[0x1f] = 0x01;
    p[0x21] = b21;
    p[0x23] = 0x04;
    p[0x24] = 0x01;
    p
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeepAlive {
    pub name: String,
    pub number: u8,
    pub ip: Ipv4Addr,
    pub b30: u8,
    pub device_type: u8,
    pub b35: u8,
}

pub fn keep_alive(b: &[u8]) -> Option<KeepAlive> {
    if kind(b)? != KEEP_ALIVE || b.len() < 0x36 {
        return None;
    }
    Some(KeepAlive {
        name: name_at(b, 0x0c),
        number: b[0x24],
        ip: Ipv4Addr::new(b[0x2c], b[0x2d], b[0x2e], b[0x2f]),
        b30: b[0x30],
        device_type: b[0x34],
        b35: b[0x35],
    })
}

/// Per-channel blocks of the 0x39 mixer state (24 bytes each).
pub const CHANNEL_BASE: [usize; 6] = [0x24, 0x3c, 0x54, 0x6c, 0x84, 0x9c];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mixer {
    /// Channel faders 0 (closed) ..255 (open), one per channel in the packet (4 or 6).
    pub faders: Vec<u8>,
    pub trims: Vec<u8>,
    pub xf_assign: Vec<u8>,
    pub crossfader: u8,
    pub fader_curve: u8,
    pub master: u8,
}

pub fn mixer_state(b: &[u8]) -> Option<Mixer> {
    if kind(b)? != MIXER_STATE || b.len() < 0xb8 {
        return None;
    }
    let mut m = Mixer {
        crossfader: b[0xb4],
        fader_curve: b[0xb5],
        master: b[0xb7],
        ..Mixer::default()
    };
    for base in CHANNEL_BASE {
        if base + 13 > b.len() {
            break;
        }
        m.trims.push(b[base + 1]);
        m.faders.push(b[base + 11]);
        m.xf_assign.push(b[base + 12]);
    }
    Some(m)
}

/// VU meters of 0x58: 15 big-endian u16 segment values each (0 silent .. 32767 clip). Names and offsets.
pub const VU_METERS: [(&str, usize); 8] = [
    ("CH1", 0x2c),
    ("CH2", 0x68),
    ("CH3", 0xa4),
    ("CH4", 0xe0),
    ("ML", 0x11c),
    ("MR", 0x158),
    ("CH5", 0x194),
    ("CH6", 0x1d0),
];

/// Per meter present in the packet: (name, number of segments above zero, highest value).
pub fn vu(b: &[u8]) -> Option<Vec<(&'static str, usize, u16)>> {
    if kind(b)? != VU {
        return None;
    }
    let mut v = Vec::new();
    for (name, at) in VU_METERS {
        if at + 30 > b.len() {
            continue;
        }
        let seg: Vec<u16> = (0..15)
            .map(|i| u16::from_be_bytes([b[at + 2 * i], b[at + 2 * i + 1]]))
            .collect();
        let lit = seg.iter().filter(|&&s| s > 0).count();
        v.push((name, lit, seg.iter().copied().max().unwrap_or(0)));
    }
    Some(v)
}

/// Channels on air (type 0x03): 1–4 at 0x24..0x27; the 6-channel form (subtype 03) has 5 and 6 at 0x2d/0x2e.
pub fn on_air(b: &[u8]) -> Option<Vec<u8>> {
    if kind(b)? != ON_AIR || b.len() < 0x28 {
        return None;
    }
    let mut v = b[0x24..0x28].to_vec();
    if b.get(0x20) == Some(&0x03) && b.len() >= 0x2f {
        v.extend_from_slice(&b[0x2d..0x2f]);
    }
    Some(v)
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 3);
    for (i, x) in b.iter().enumerate() {
        if i > 0 {
            s.push(if i % 16 == 0 { '|' } else { ' ' });
        }
        s.push_str(&format!("{x:02x}"));
    }
    s
}

pub fn changes(old: &[u8], new: &[u8]) -> String {
    let mut v = Vec::new();
    for i in 0..old.len().max(new.len()) {
        match (old.get(i), new.get(i)) {
            (Some(a), Some(b)) if a != b => v.push(format!("0x{i:02x} {a:02x}→{b:02x}")),
            (None, Some(b)) => v.push(format!("0x{i:02x} +{b:02x}")),
            (Some(a), None) => v.push(format!("0x{i:02x} {a:02x}→gone")),
            _ => {}
        }
    }
    v.join(", ")
}

// ---- Fake DJM (for testing without hardware) ----

/// A DJM keep-alive (device 33, mixer type 02), as the fake mixer announces itself.
pub fn djm_keep_alive(name: &str, ip: Ipv4Addr, b30: u8) -> [u8; 54] {
    let mut p = [0u8; 54];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = KEEP_ALIVE;
    p[0x0c..0x0c + name.len().min(20)].copy_from_slice(&name.as_bytes()[..name.len().min(20)]);
    p[0x20] = 0x01;
    p[0x21] = 0x02;
    p[0x23] = 0x36;
    p[0x24] = 33;
    p[0x25] = 0x01;
    p[0x2c..0x30].copy_from_slice(&ip.octets());
    p[0x30] = b30;
    p[0x34] = 0x02;
    p
}

/// A 248-byte 0x39 like a 6-channel DJM sends it.
pub fn fake_mixer_state(faders: &[u8; 6], master: u8) -> Vec<u8> {
    let mut p = vec![0u8; 248];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = MIXER_STATE;
    p[0x0b..0x15].copy_from_slice(b"DJM-V10-LF");
    p[0x21] = 33;
    for (i, base) in CHANNEL_BASE.iter().enumerate() {
        p[base + 1] = 128; // trim
        p[base + 11] = faders[i];
    }
    p[0xb7] = master;
    p
}

/// A 524-byte 0x58 with `lit[i]` segments lit per meter (order of [`VU_METERS`]).
pub fn fake_vu(lit: &[usize; 8]) -> Vec<u8> {
    let mut p = vec![0u8; 524];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = VU;
    p[0x0b..0x15].copy_from_slice(b"DJM-V10-LF");
    for ((_, at), n) in VU_METERS.iter().zip(lit) {
        for s in 0..(*n).min(15) {
            let v = (32767 * (s as u32 + 1) / 15) as u16;
            p[at + 2 * s..at + 2 * s + 2].copy_from_slice(&v.to_be_bytes());
        }
    }
    p
}

/// A player keep-alive (type 01), as the fake players announce themselves.
pub fn cdj_keep_alive(name: &str, number: u8, ip: Ipv4Addr) -> [u8; 54] {
    let mut p = djm_keep_alive(name, ip, 5);
    p[0x24] = number;
    p[0x34] = 0x01;
    p[0x35] = 0x64;
    p
}

/// A 512-byte CDJ status (type 0x0a): rekordbox track `id` from its own USB, play state, tempo ×100, beat.
pub fn fake_cdj_status(
    name: &str,
    number: u8,
    id: u32,
    playing: bool,
    bpm100: u16,
    beat: u32,
) -> Vec<u8> {
    let mut p = vec![0u8; 0x200];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = CDJ_STATUS;
    p[0x0b..0x0b + name.len().min(20)].copy_from_slice(&name.as_bytes()[..name.len().min(20)]);
    p[0x21] = number;
    p[0x24] = number;
    p[0x28] = number; // loaded from itself
    p[0x29] = 3; // USB
    p[0x2a] = 1; // rekordbox
    p[0x2c..0x30].copy_from_slice(&id.to_be_bytes());
    p[0x7b] = if playing { 3 } else { 5 };
    p[0x89] = if playing { 0x40 | 0x08 } else { 0 };
    p[0x8d..0x90].copy_from_slice(&[0x10, 0x00, 0x00]); // pitch 1.0
    p[0x92..0x94].copy_from_slice(&bpm100.to_be_bytes());
    p[0xa0..0xa4].copy_from_slice(&beat.to_be_bytes());
    p
}

/// A CDJ-3000 precise position (type 0x0b, 0x3c bytes).
pub fn fake_position(name: &str, number: u8, length_s: u32, ms: u32, bpm10: u32) -> Vec<u8> {
    let mut p = vec![0u8; 0x3c];
    p[..10].copy_from_slice(MAGIC);
    p[0x0a] = 0x0b;
    p[0x0b..0x0b + name.len().min(20)].copy_from_slice(&name.as_bytes()[..name.len().min(20)]);
    p[0x21] = number;
    p[0x24..0x28].copy_from_slice(&length_s.to_be_bytes());
    p[0x28..0x2c].copy_from_slice(&ms.to_be_bytes());
    p[0x38..0x3c].copy_from_slice(&bpm10.to_be_bytes());
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_keep_alive_layout() {
        let p = bridge_keep_alive(
            0xe4,
            5,
            [1, 2, 3, 4, 5, 6],
            Ipv4Addr::new(192, 168, 178, 37),
        );
        let k = keep_alive(&p).unwrap();
        assert_eq!(k.name, BRIDGE_NAME);
        assert_eq!((k.number, k.b30, k.device_type, k.b35), (0xe4, 5, 5, 0x20));
        assert_eq!(k.ip, Ipv4Addr::new(192, 168, 178, 37));
        assert_eq!(
            (p[0x20], p[0x21], p[0x22], p[0x23], p[0x25]),
            (1, 1, 0, 0x36, 0)
        );
        assert_eq!(&p[0x26..0x2c], &[1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn subscribe_layout() {
        let p = subscribe(0x98);
        assert_eq!(kind(&p), Some(SUBSCRIBE));
        assert_eq!(name_at(&p, 0x0b), BRIDGE_NAME);
        assert_eq!(&p[0x1f..0x25], &[1, 0, 0x98, 0, 4, 1]);
    }

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Byte for byte as the real Bridge sent them in our capture (2026-12-31), from 192.168.178.38.
    #[test]
    fn the_bridges_join_as_captured() {
        let (ip, mac) = (
            Ipv4Addr::new(192, 168, 178, 38),
            [0x9c, 0x69, 0xd3, 0xbf, 0x81, 0x42],
        );
        let name = "5173707431576d4a4f4c";
        let tcs = "5443532d53484f574b4f4e54524f4c";
        assert_eq!(
            bridge_hello().to_vec(),
            unhex(&format!("{name} 0a 00 {tcs} 0000000000 01 01 00 25 05"))
        );
        assert_eq!(
            bridge_claim(ip, mac, BRIDGE_CLAIMS[0], 1).to_vec(),
            unhex(&format!(
                "{name} 02 00 {tcs} 0000000000 01 01 00 32 c0a8b226 9c69d3bf8142 ed 01 05 00"
            ))
        );
        assert_eq!(
            bridge_claim(ip, mac, BRIDGE_CLAIMS[10], 11)[0x2e..],
            [0xd3, 0x0b, 0x05, 0x00]
        );
        assert_eq!(
            bridge_keep_alive(0xbe, 0x06, mac, ip).to_vec(),
            unhex(&format!("{name} 06 00 {tcs} 0000000000 01 01 00 36 be 00 9c69d3bf8142 c0a8b226 06 000000 05 20"))
        );
        assert_eq!(
            subscribe(0xd4).to_vec(),
            unhex(&format!(
                "{name} 57 {tcs} 0000000000 01 00 d4 00 04 01 000000"
            ))
        );
    }

    #[test]
    fn mixer_and_vu_round_trip() {
        let m = mixer_state(&fake_mixer_state(&[0, 50, 100, 150, 200, 255], 77)).unwrap();
        assert_eq!(m.faders, [0, 50, 100, 150, 200, 255]);
        assert_eq!(m.master, 77);
        let v = vu(&fake_vu(&[0, 3, 15, 1, 2, 2, 7, 0])).unwrap();
        assert_eq!(v.len(), 8);
        assert_eq!((v[1].0, v[1].1), ("CH2", 3));
        assert_eq!(v[2].2, 32767);
        assert_eq!((v[6].0, v[6].1), ("CH5", 7));
    }

    #[test]
    fn fake_players_read_back_with_the_apps_parsers() {
        use deck_link::prolink::packets::{cdj_status, position};
        let s = cdj_status(&fake_cdj_status("CDJ-3000X", 3, 78, true, 12400, 17)).unwrap();
        assert_eq!((s.device, s.source, s.slot, s.rekordbox_id), (3, 3, 3, 78));
        assert!(s.playing && s.on_air && s.loaded());
        assert_eq!((s.bpm, s.pitch, s.beat), (Some(124.0), 1.0, Some(17)));
        let p = position(&fake_position("CDJ-3000X", 3, 398, 61_500, 1240)).unwrap();
        assert_eq!(
            (p.device, p.length_s, p.ms, p.tempo),
            (3, 398, 61_500, Some(124.0))
        );
    }

    #[test]
    fn unicast_keep_alive_as_stc_builds_it() {
        let p = bridge_unicast_keep_alive(5, [1, 2, 3, 4, 5, 6], Ipv4Addr::new(192, 168, 178, 38));
        assert_eq!(&p[..11], b"Qspt1WmJOL\x06");
        assert_eq!(&p[12..27], b"TCS-SHOWKONTROL");
        assert_eq!(
            (p[0x20], p[0x21], p[0x23], p[0x24], p[0x30], p[0x34], p[0x35]),
            (1, 1, 0x36, 5, 0, 0, 0x20)
        );
        assert_eq!(&p[0x2c..0x30], &[192, 168, 178, 38]);
        assert_eq!(&p[54..69], b"PIONEER DJ CORP");
        assert_eq!(&p[74..90], b"PRODJLINK BRIDGE");
        assert_eq!(p[94], b'C');
    }

    #[test]
    fn on_air_four_and_six() {
        let mut b = vec![0u8; 0x2f];
        b[..10].copy_from_slice(MAGIC);
        b[0x0a] = ON_AIR;
        b[0x24] = 1;
        assert_eq!(on_air(&b[..0x28]).unwrap(), [1, 0, 0, 0]);
        b[0x20] = 3;
        b[0x2e] = 1;
        assert_eq!(on_air(&b).unwrap(), [1, 0, 0, 0, 0, 1]);
    }
}
