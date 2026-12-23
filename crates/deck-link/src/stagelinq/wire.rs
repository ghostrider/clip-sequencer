//! StageLinQ messages as observed on a Prime GO+ (`docs/stagelinq-notes.md`). Big endian; strings are a u32 byte
//! length followed by UTF-16BE. Pure: building and parsing only.

pub const DISCOVERY_PORT: u16 = 51337;
/// Same as the probe that was tested on the GO+ (`tools/deck-view`).
pub const SOFTWARE: &str = "clip-sequencer deck view";
pub const VERSION: &str = "0.1.0";
pub const OUR_NAME: &str = "clip-sequencer";
pub const HOWDY: &str = "DISCOVERER_HOWDY_";
pub const EXIT: &str = "DISCOVERER_EXIT_";
/// Peers that are not players.
pub const NOT_PLAYERS: [&str; 3] = ["OfflineAnalyzer", "Resolume Arena", SOFTWARE];

pub type Token = [u8; 16];

pub fn u32be(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A string on the wire: u32 byte length, UTF-16BE.
pub fn put_str(out: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&u32be(units.len() as u32 * 2));
    for u in units {
        out.extend_from_slice(&u.to_be_bytes());
    }
}

/// Reads a string at `o`; returns it and the offset after it.
pub fn read_str(b: &[u8], o: usize) -> Option<(String, usize)> {
    let n = rd_u32(b, o)? as usize;
    let s = b.get(o + 4..o + 4 + n)?;
    let units: Vec<u16> = s
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    Some((String::from_utf16_lossy(&units), o + 4 + n))
}

pub fn rd_u16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
pub fn rd_u64(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(o..o + 8)?.try_into().ok()?))
}
pub fn rd_f64(b: &[u8], o: usize) -> Option<f64> {
    Some(f64::from_be_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// The device ignores peers with random tokens; this form (like Resolume's) is accepted.
pub fn make_token(random: [u8; 4]) -> Token {
    let mut t = [0u8; 16];
    t[6] = 0x40;
    t[8] = 0x80;
    t[12..16].copy_from_slice(&random);
    t
}

#[derive(Debug, Clone, PartialEq)]
pub struct Discovery {
    pub token: Token,
    pub name: String,
    pub action: String,
    pub software: String,
    pub version: String,
    pub port: u16,
}

impl Discovery {
    pub fn is_player(&self) -> bool {
        self.action == HOWDY && !NOT_PLAYERS.contains(&self.software.as_str())
    }
}

pub fn parse_discovery(m: &[u8]) -> Option<Discovery> {
    if m.len() < 20 || &m[..4] != b"airD" {
        return None;
    }
    let token: Token = m[4..20].try_into().ok()?;
    let (name, o) = read_str(m, 20)?;
    let (action, o) = read_str(m, o)?;
    let (software, o) = read_str(m, o)?;
    let (version, o) = read_str(m, o)?;
    Some(Discovery {
        token,
        name,
        action,
        software,
        version,
        port: rd_u16(m, o)?,
    })
}

pub fn discovery(token: &Token, action: &str, port: u16) -> Vec<u8> {
    let mut b = b"airD".to_vec();
    b.extend_from_slice(token);
    put_str(&mut b, OUR_NAME);
    put_str(&mut b, action);
    put_str(&mut b, SOFTWARE);
    put_str(&mut b, VERSION);
    b.extend_from_slice(&port.to_be_bytes());
    b
}

/// Directory protocol messages.
#[derive(Debug, Clone, PartialEq)]
pub enum Dir {
    /// 0: a service and its port.
    Service { name: String, port: u16 },
    /// 1: timestamp (sender's token, then ours, then a u64).
    Timestamp { from: Token, ts: u64 },
    /// 2: "which services do you have?"
    ServicesRequest { from: Token },
}

/// Parses the next directory message from the start of `b`: `Ok(Some((msg, length)))`, `Ok(None)` if more
/// bytes are needed, `Err(())` for an unknown message (drop the buffer).
#[allow(clippy::result_unit_err)]
pub fn parse_dir(b: &[u8]) -> Result<Option<(Dir, usize)>, ()> {
    let Some(id) = rd_u32(b, 0) else {
        return Ok(None);
    };
    let token = |o: usize| -> Token { b[o..o + 16].try_into().unwrap() };
    match id {
        2 if b.len() >= 20 => Ok(Some((Dir::ServicesRequest { from: token(4) }, 20))),
        1 if b.len() >= 44 => Ok(Some((
            Dir::Timestamp {
                from: token(4),
                ts: rd_u64(b, 36).unwrap(),
            },
            44,
        ))),
        0 if b.len() >= 24 => {
            let n = rd_u32(b, 20).unwrap() as usize;
            if b.len() < 26 + n {
                return Ok(None);
            }
            let (name, o) = read_str(b, 20).ok_or(())?;
            Ok(Some((
                Dir::Service {
                    name,
                    port: rd_u16(b, o).ok_or(())?,
                },
                o + 2,
            )))
        }
        0..=2 => Ok(None),
        _ => Err(()),
    }
}

pub fn dir_service(token: &Token, name: &str, port: u16) -> Vec<u8> {
    let mut b = u32be(0).to_vec();
    b.extend_from_slice(token);
    put_str(&mut b, name);
    b.extend_from_slice(&port.to_be_bytes());
    b
}

pub fn dir_timestamp(token: &Token, to: &Token, ts: u64) -> Vec<u8> {
    let mut b = u32be(1).to_vec();
    b.extend_from_slice(token);
    b.extend_from_slice(to);
    b.extend_from_slice(&ts.to_be_bytes());
    b
}

pub fn dir_services_request(token: &Token) -> Vec<u8> {
    let mut b = u32be(2).to_vec();
    b.extend_from_slice(token);
    b
}

/// First message on a service connection (not framed).
pub fn service_intro(token: &Token, name: &str) -> Vec<u8> {
    dir_service(token, name, 0)
}

/// Service messages are framed with a u32 length.
pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut b = u32be(body.len() as u32).to_vec();
    b.extend_from_slice(body);
    b
}

/// StateMap: subscribe to a path (to be framed).
pub fn smaa_subscribe(path: &str) -> Vec<u8> {
    let mut b = b"smaa".to_vec();
    b.extend_from_slice(&u32be(0x7d2));
    put_str(&mut b, path);
    b.extend_from_slice(&u32be(0));
    b
}

/// StateMap value: path and the JSON (`{"string": …}`, `{"value": …}` or `{"state": …}`), reduced to the value.
pub fn parse_smaa(m: &[u8]) -> Option<(String, serde_json::Value)> {
    if m.get(..4)? != b"smaa" || rd_u32(m, 4)? != 0 {
        return None;
    }
    let (path, o) = read_str(m, 8)?;
    let (json, _) = read_str(m, o)?;
    let v: serde_json::Value = serde_json::from_str(&json).ok()?;
    let inner = ["string", "value", "state"]
        .iter()
        .find_map(|k| v.get(*k).cloned())
        .unwrap_or(serde_json::Value::Null);
    Some((path, inner))
}

/// BeatInfo per deck: beat, total beats, BPM, playhead in samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub beat: f64,
    pub total_beats: f64,
    pub bpm: f64,
    pub samples: f64,
}

pub fn parse_beat_info(m: &[u8]) -> Option<Vec<Beat>> {
    if rd_u32(m, 0)? != 2 {
        return None;
    }
    let n = rd_u32(m, 12)? as usize;
    if n > 16 {
        return None;
    }
    (0..n)
        .map(|i| {
            let o = 16 + i * 24;
            Some(Beat {
                beat: rd_f64(m, o)?,
                total_beats: rd_f64(m, o + 8)?,
                bpm: rd_f64(m, o + 16)?,
                samples: rd_f64(m, 16 + n * 24 + i * 8)?,
            })
        })
        .collect()
}

// ---- FileTransfer -------------------------------------------------------------------------------------------

/// "fltx", request number, then the parts.
pub fn fltx(req: u32, parts: &[&[u8]]) -> Vec<u8> {
    let mut b = b"fltx".to_vec();
    b.extend_from_slice(&u32be(req));
    for p in parts {
        b.extend_from_slice(p);
    }
    b
}

pub fn str_bytes(s: &str) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, s);
    b
}

/// An answer: request number and message id, if it is one.
pub fn fltx_answer(m: &[u8]) -> Option<(u32, u32)> {
    if m.get(..4)? != b"fltx" {
        return None;
    }
    Some((rd_u32(m, 4)?, rd_u32(m, 8)?))
}

/// Names in a listing answer (id 3).
pub fn fltx_names(m: &[u8]) -> Vec<String> {
    let n = rd_u32(m, 12).unwrap_or(0).min(10_000);
    let mut o = 16;
    let mut out = Vec::new();
    for _ in 0..n {
        let Some((s, oo)) = read_str(m, o) else { break };
        out.push(s);
        o = oo;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_round_trip() {
        let mut b = Vec::new();
        put_str(&mut b, "Deck1 ä");
        assert_eq!(&b[..4], &[0, 0, 0, 14]);
        assert_eq!(read_str(&b, 0), Some(("Deck1 ä".into(), 18)));
        assert_eq!(read_str(&b[..10], 0), None);
    }

    #[test]
    fn discovery_round_trip() {
        let t = make_token([1, 2, 3, 4]);
        let m = discovery(&t, HOWDY, 4242);
        let d = parse_discovery(&m).unwrap();
        assert_eq!(d.token, t);
        assert_eq!(d.action, HOWDY);
        assert_eq!(d.software, SOFTWARE);
        assert_eq!(d.port, 4242);
        assert!(!d.is_player());
    }

    #[test]
    fn directory_messages() {
        let t = make_token([9, 9, 9, 9]);
        let mut b = dir_service(&t, "StateMap", 50010);
        b.extend(dir_timestamp(&t, &t, 77));
        b.extend(dir_services_request(&t));
        let (m, n) = parse_dir(&b).unwrap().unwrap();
        assert_eq!(
            m,
            Dir::Service {
                name: "StateMap".into(),
                port: 50010
            }
        );
        let (m, n2) = parse_dir(&b[n..]).unwrap().unwrap();
        assert_eq!(m, Dir::Timestamp { from: t, ts: 77 });
        let (m, _) = parse_dir(&b[n + n2..]).unwrap().unwrap();
        assert_eq!(m, Dir::ServicesRequest { from: t });
        assert_eq!(parse_dir(&b[..10]), Ok(None));
        assert_eq!(parse_dir(&[0, 0, 0, 9, 1]), Err(()));
    }

    #[test]
    fn state_map_value() {
        let mut m = b"smaa".to_vec();
        m.extend_from_slice(&u32be(0));
        put_str(&mut m, "/Engine/Deck1/Track/SongName");
        put_str(&mut m, r#"{"string":"Staub","type":8}"#);
        assert_eq!(
            parse_smaa(&m),
            Some((
                "/Engine/Deck1/Track/SongName".into(),
                serde_json::json!("Staub")
            ))
        );
    }

    #[test]
    fn beat_info() {
        let mut m = u32be(2).to_vec();
        m.extend_from_slice(&123u64.to_be_bytes());
        m.extend_from_slice(&u32be(2));
        for (beat, bpm) in [(1.5, 128.0), (7.0, 140.0)] {
            m.extend_from_slice(&f64::to_be_bytes(beat));
            m.extend_from_slice(&f64::to_be_bytes(400.0));
            m.extend_from_slice(&f64::to_be_bytes(bpm));
        }
        m.extend_from_slice(&f64::to_be_bytes(44100.0));
        m.extend_from_slice(&f64::to_be_bytes(88200.0));
        let d = parse_beat_info(&m).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].bpm, 140.0);
        assert_eq!(d[1].samples, 88200.0);
    }
}
