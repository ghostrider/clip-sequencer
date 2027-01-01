//! The Pro DJ Link packets the direct source reads (layouts from Deep Symmetry's DJ Link analysis and Beat Link,
//! `docs/prodjlink-notes.md`). Numbers are big-endian. Common header: `Qspt1WmJOL`, type at 0x0a, device name at
//! 0x0b (20 bytes), device number at 0x21 (in a CDJ status at 0x24 too, the one to trust: see [`cdj_status`]).

use super::MAGIC;

/// Ports: beats, positions and on-air go to 50001 (broadcast); status to 50002 (to every announced device).
pub const BEAT_PORT: u16 = 50001;
pub const STATUS_PORT: u16 = 50002;

const CDJ_STATUS: u8 = 0x0a;
const PRECISE_POSITION: u8 = 0x0b;
const ON_AIR: u8 = 0x03;
const BEAT: u8 = 0x28;
const MIXER_STATUS: u8 = 0x29;
const MIXER_STATE: u8 = 0x39;

/// Pitch as the players send it: 0x100000 is normal speed.
const PITCH_ONE: f64 = 1_048_576.0;

fn be(b: &[u8], at: usize, n: usize) -> u32 {
    b[at..at + n].iter().fold(0, |v, &x| (v << 8) | x as u32)
}

fn kind(b: &[u8]) -> Option<u8> {
    (b.len() > 0x24 && &b[..10] == MAGIC).then(|| b[0x0a])
}

/// A player's status (type 0x0a on port 50002, about 5 times a second).
#[derive(Debug, Clone, PartialEq)]
pub struct CdjStatus {
    pub device: u8,
    /// The player the track was loaded from (its own number if local; 0: no track).
    pub source: u8,
    /// 0 none, 1 CD, 2 SD, 3 USB, 4 rekordbox collection, 6/9 streaming, …
    pub slot: u8,
    /// 0 none, 1 rekordbox, 2 unanalysed, 5 audio CD, 6 streaming.
    pub track_type: u8,
    pub rekordbox_id: u32,
    /// P1: 0 no track, 2 loading, 3 playing, 4 looping, 5 paused, 6 cued, 7 cue play, 8 cue scratch, 9 searching,
    /// 0x11 ended, 0x12 emergency loop.
    pub play_mode: u8,
    pub playing: bool,
    pub master: bool,
    pub on_air: bool,
    /// Track tempo without pitch (None: no track).
    pub bpm: Option<f64>,
    /// Speed factor (1.0 = normal).
    pub pitch: f64,
    /// Beat counter in the track (None: no analysed track).
    pub beat: Option<u32>,
}

impl CdjStatus {
    pub fn loaded(&self) -> bool {
        self.track_type != 0 && self.play_mode != 0
    }
    /// The tempo on the deck (with pitch).
    pub fn tempo(&self) -> Option<f64> {
        self.bpm.map(|b| b * self.pitch)
    }
}

/// Status: shortest packets are 0xcc bytes; the play flag is there from 0xd4 on (else P1 tells).
pub fn cdj_status(b: &[u8]) -> Option<CdjStatus> {
    if kind(b)? != CDJ_STATUS || b.len() < 0xcc {
        return None;
    }
    let flags = b[0x89];
    let play_mode = b[0x7b];
    let bpm = be(b, 0x92, 2);
    let beat = be(b, 0xa0, 4);
    Some(CdjStatus {
        // 0x24: in the 292-byte status the players send the Bridge, 0x21 holds other values (cb, ee, 89, f5 at
        // the venue, 2026-12-31); in the 1152-byte one to a player both are the player's number.
        device: b[0x24],
        source: b[0x28],
        slot: b[0x29],
        track_type: b[0x2a],
        rekordbox_id: be(b, 0x2c, 4),
        play_mode,
        playing: if b.len() >= 0xd4 {
            flags & 0x40 != 0
        } else {
            matches!(play_mode, 3 | 4 | 7 | 9)
        },
        master: flags & 0x20 != 0,
        on_air: flags & 0x08 != 0,
        bpm: (bpm != 0xffff && bpm != 0).then(|| bpm as f64 / 100.0),
        pitch: be(b, 0x8d, 3) as f64 / PITCH_ONE,
        beat: (beat != 0xffff_ffff).then_some(beat),
    })
}

/// CDJ-3000 playhead (type 0x0b on port 50001, 0x3c bytes, every 30 ms while a track is loaded).
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub device: u8,
    /// Whole seconds.
    pub length_s: u32,
    pub ms: u32,
    /// Speed factor (1.0 = normal).
    pub pitch: f64,
    /// Tempo on the deck (with pitch); None if unknown.
    pub tempo: Option<f64>,
}

pub fn position(b: &[u8]) -> Option<Position> {
    if kind(b)? != PRECISE_POSITION || b.len() < 0x3c {
        return None;
    }
    // Hundredths of a percent, signed.
    let pitch = be(b, 0x2c, 4) as i32 as f64 / 10_000.0;
    let bpm = be(b, 0x38, 4);
    Some(Position {
        device: b[0x21],
        length_s: be(b, 0x24, 4),
        ms: be(b, 0x28, 4),
        pitch: 1.0 + pitch,
        tempo: (bpm != 0xffff_ffff && bpm != 0).then(|| bpm as f64 / 10.0),
    })
}

/// A beat (type 0x28 on port 50001, 0x60 bytes): sent by a playing player on each beat.
#[derive(Debug, Clone, PartialEq)]
pub struct Beat {
    pub device: u8,
    /// 1..4.
    pub in_bar: u8,
    /// Tempo on the deck (with pitch).
    pub tempo: f64,
}

pub fn beat(b: &[u8]) -> Option<Beat> {
    if kind(b)? != BEAT || b.len() < 0x60 {
        return None;
    }
    let pitch = be(b, 0x55, 3) as f64 / PITCH_ONE;
    Some(Beat {
        device: b[0x21],
        in_bar: b[0x5c],
        tempo: be(b, 0x5a, 2) as f64 / 100.0 * pitch,
    })
}

/// Which mixer channels are on air (type 0x03 on port 50001): channels 1–4 at 0x24..0x27; the 6-channel packet
/// (0x35 bytes, DJM-V10) has 5 and 6 at 0x2d, 0x2e.
pub fn on_air(b: &[u8]) -> Option<Vec<(u8, bool)>> {
    if kind(b)? != ON_AIR || b.len() < 0x2d {
        return None;
    }
    let mut v: Vec<(u8, bool)> = (1..=4).map(|c| (c, b[0x23 + c as usize] != 0)).collect();
    if b.len() >= 0x35 {
        v.extend((5..=6).map(|c| (c, b[0x28 + c as usize] != 0)));
    }
    Some(v)
}

/// A DJM's channel faders, from its mixer state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixerState {
    /// Channels 1..6, 0..255.
    pub faders: [u8; 6],
    pub master: u8,
}

/// A DJM's full mixer state (type 0x39; 248 bytes on a DJM-V10), sent about 4 times a second, and as the faders
/// move, only to the PRO DJ LINK Bridge (`super::bridge`), on port 50002. Six channel blocks of 0x18 bytes from
/// 0x24 (trim at +1, fader at +11), crossfader at 0xb4, master at 0xb7 (layout per SuperTimecodeConverter; the
/// fader and master bytes checked against our capture of a DJM-V10, 2026-12-31).
pub fn mixer_state(b: &[u8]) -> Option<MixerState> {
    if kind(b)? != MIXER_STATE || b.len() < 0xb8 {
        return None;
    }
    let mut faders = [0u8; 6];
    for (i, f) in faders.iter_mut().enumerate() {
        *f = b[0x24 + 0x18 * i + 11];
    }
    Some(MixerState {
        faders,
        master: b[0xb7],
    })
}

/// A mixer's status (type 0x29 on port 50002): whether it is the tempo master.
pub fn mixer_master(b: &[u8]) -> Option<(u8, bool)> {
    if kind(b)? != MIXER_STATUS || b.len() < 0x38 {
        return None;
    }
    Some((b[0x21], b[0x27] & 0x20 != 0))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A packet of `len` bytes with the header, type `t` and device `d`.
    pub(crate) fn packet(t: u8, d: u8, len: usize) -> Vec<u8> {
        let mut b = vec![0u8; len];
        b[..10].copy_from_slice(MAGIC);
        b[0x0a] = t;
        b[0x0b..0x14].copy_from_slice(b"CDJ-3000X");
        b[0x1f] = 1;
        b[0x21] = d;
        b[0x22..0x24].copy_from_slice(&((len - 0x24) as u16).to_be_bytes());
        b
    }

    fn put(b: &mut [u8], at: usize, v: u32, n: usize) {
        b[at..at + n].copy_from_slice(&v.to_be_bytes()[4 - n..]);
    }

    /// A CDJ-3000 status: player 2 plays track 78 from player 3's USB at +3 %, beat 33, master.
    pub(crate) fn status(device: u8, source: u8, id: u32, playing: bool) -> Vec<u8> {
        let mut b = packet(CDJ_STATUS, device, 0x200);
        b[0x24] = device;
        b[0x28] = source;
        b[0x29] = 3;
        b[0x2a] = 1;
        put(&mut b, 0x2c, id, 4);
        b[0x7b] = if playing { 3 } else { 5 };
        b[0x89] = if playing { 0x40 } else { 0 } | 0x20 | 0x08;
        put(&mut b, 0x8d, (1.03 * PITCH_ONE) as u32, 3);
        put(&mut b, 0x92, 12200, 2);
        put(&mut b, 0xa0, 33, 4);
        b
    }

    #[test]
    fn the_device_number_of_the_status_to_the_bridge() {
        let mut b = status(3, 3, 66, false);
        b[0x21] = 0xcb;
        assert_eq!(cdj_status(&b).unwrap().device, 3);
    }

    #[test]
    fn a_djms_faders() {
        let mut b = packet(MIXER_STATE, 0x21, 248);
        for (i, v) in [0u8, 12, 255, 1, 0, 61].iter().enumerate() {
            b[0x24 + 0x18 * i + 11] = *v;
        }
        b[0xb7] = 53;
        let m = mixer_state(&b).unwrap();
        assert_eq!((m.faders, m.master), ([0, 12, 255, 1, 0, 61], 53));
        assert_eq!(mixer_state(&b[..0xb0]), None);
    }

    #[test]
    fn a_players_status() {
        let s = cdj_status(&status(2, 3, 78, true)).unwrap();
        assert_eq!(
            (s.device, s.source, s.slot, s.track_type, s.rekordbox_id),
            (2, 3, 3, 1, 78)
        );
        assert!(s.loaded() && s.playing && s.master && s.on_air);
        assert_eq!((s.bpm, s.beat), (Some(122.0), Some(33)));
        assert!((s.tempo().unwrap() - 125.66).abs() < 0.01);
        let s = cdj_status(&status(2, 3, 78, false)).unwrap();
        assert!(!s.playing);
        // No track: BPM ffff, beat ffffffff.
        let mut b = packet(CDJ_STATUS, 1, 0xd4);
        put(&mut b, 0x92, 0xffff, 2);
        put(&mut b, 0xa0, 0xffff_ffff, 4);
        let s = cdj_status(&b).unwrap();
        assert!(!s.loaded());
        assert_eq!((s.bpm, s.beat), (None, None));
        assert!(cdj_status(&b[..0xc0]).is_none(), "too short");
    }

    #[test]
    fn older_players_say_playing_in_the_play_mode() {
        let mut b = packet(CDJ_STATUS, 1, 0xd0);
        b[0x7b] = 4; // looping
        assert!(cdj_status(&b).unwrap().playing);
    }

    #[test]
    fn a_precise_position() {
        let mut b = packet(PRECISE_POSITION, 3, 0x3c);
        put(&mut b, 0x24, 479, 4);
        put(&mut b, 0x28, 33_500, 4);
        put(&mut b, 0x2c, (-326i32) as u32, 4); // −3.26 %
        put(&mut b, 0x38, 1180, 4); // 118.0 BPM
        let p = position(&b).unwrap();
        assert_eq!((p.device, p.length_s, p.ms), (3, 479, 33_500));
        assert!((p.pitch - 0.9674).abs() < 1e-9);
        assert_eq!(p.tempo, Some(118.0));
        put(&mut b, 0x38, 0xffff_ffff, 4);
        assert_eq!(position(&b).unwrap().tempo, None);
    }

    #[test]
    fn a_beat() {
        let mut b = packet(BEAT, 4, 0x60);
        put(&mut b, 0x55, PITCH_ONE as u32, 3);
        put(&mut b, 0x5a, 12500, 2);
        b[0x5c] = 3;
        assert_eq!(
            beat(&b),
            Some(Beat {
                device: 4,
                in_bar: 3,
                tempo: 125.0
            })
        );
    }

    #[test]
    fn channels_on_air() {
        let mut b = packet(ON_AIR, 33, 0x2d);
        b[0x24] = 1;
        b[0x26] = 1;
        assert_eq!(
            on_air(&b).unwrap(),
            vec![(1, true), (2, false), (3, true), (4, false)]
        );
        let mut b = packet(ON_AIR, 33, 0x35);
        b[0x25] = 1;
        b[0x2e] = 1;
        let v = on_air(&b).unwrap();
        assert_eq!(v.len(), 6);
        assert_eq!((v[1], v[4], v[5]), ((2, true), (5, false), (6, true)));
    }

    #[test]
    fn a_mixer_that_is_master() {
        let mut b = packet(MIXER_STATUS, 33, 0x38);
        b[0x27] = 0xf0;
        assert_eq!(mixer_master(&b), Some((33, true)));
        b[0x27] = 0xd0;
        assert_eq!(mixer_master(&b), Some((33, false)));
    }

    #[test]
    fn other_packets_are_not_taken() {
        let b = packet(BEAT, 1, 0x60);
        assert!(cdj_status(&b).is_none() && position(&b).is_none() && on_air(&b).is_none());
        let mut b = status(1, 1, 1, true);
        b[0] = b'X';
        assert!(cdj_status(&b).is_none());
    }
}
