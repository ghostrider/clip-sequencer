//! TCNet packet layouts. Every offset is from the published "TCNet Link Specification V3.5.1B" (summary and open
//! points: `docs/tcnet-notes.md`). Little endian throughout. Pure: building and parsing only. Not yet verified
//! against a real PRO DJ LINK Bridge (tested against `tools/deck-view/sources/tcnet/simulate.mjs`).

pub mod msg {
    pub const OPT_IN: u8 = 2;
    pub const OPT_OUT: u8 = 3;
    pub const STATUS: u8 = 5;
    pub const TIME_SYNC: u8 = 10;
    pub const ERROR: u8 = 13;
    pub const REQUEST: u8 = 20;
    pub const DATA: u8 = 200;
    pub const TIME: u8 = 254;
}
pub mod data {
    pub const METRICS: u8 = 2;
    pub const METADATA: u8 = 4;
    pub const BEAT_GRID: u8 = 8;
    pub const SMALL_WAVE: u8 = 16;
    pub const BIG_WAVE: u8 = 32;
}
pub const NODE_SLAVE: u8 = 4;
pub const OPTION_NEED_AUTH: u16 = 1;
pub const STATE_PLAYING: u8 = 3;
pub const STATE_LOOPING: u8 = 4;
pub const CODE_OK: u16 = 255;
/// Layers in time and status packets: 1..4 decks, then A, B, master, C.
pub const LAYERS: usize = 8;
pub const HEADER: usize = 24;

/// Data types that come split over several packets.
pub fn is_split(data_type: u8) -> bool {
    matches!(
        data_type,
        data::BEAT_GRID | data::SMALL_WAVE | data::BIG_WAVE
    )
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2)
        .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32le(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4)
        .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn latin1(b: &[u8], o: usize, n: usize) -> String {
    let s = b.get(o..(o + n).min(b.len())).unwrap_or_default();
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    s[..end]
        .iter()
        .map(|&c| c as char)
        .collect::<String>()
        .trim()
        .to_owned()
}
fn put(b: &mut [u8], o: usize, n: usize, s: &str) {
    for (i, c) in s.chars().take(n).enumerate() {
        b[o + i] = if (c as u32) < 256 { c as u8 } else { b'?' };
    }
}

/// Who we are on the network.
#[derive(Debug, Clone)]
pub struct Me {
    pub node_id: u16,
    pub name: String,
    pub node_type: u8,
    pub options: u16,
    pub vendor: String,
    pub app: String,
    pub version: [u8; 3],
    pub major: u8,
    pub minor: u8,
    pub seq: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub node_id: u16,
    pub major: u8,
    pub minor: u8,
    pub kind: u8,
    pub name: String,
    pub seq: u8,
    pub node_type: u8,
    pub options: u16,
    pub timestamp: u32,
}

/// New packet of `size` bytes with our header; `micros`: our timer (µs within the second).
pub fn header(me: &mut Me, kind: u8, size: usize, micros: u32) -> Vec<u8> {
    let mut b = vec![0u8; size];
    b[0..2].copy_from_slice(&me.node_id.to_le_bytes());
    b[2] = me.major;
    b[3] = me.minor;
    b[4..7].copy_from_slice(b"TCN");
    b[7] = kind;
    put(&mut b, 8, 8, &me.name);
    me.seq = me.seq.wrapping_add(1);
    b[16] = me.seq;
    b[17] = me.node_type;
    b[18..20].copy_from_slice(&me.options.to_le_bytes());
    b[20..24].copy_from_slice(&micros.to_le_bytes());
    b
}

pub fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() < HEADER || &b[4..7] != b"TCN" {
        return None;
    }
    Some(Header {
        node_id: u16le(b, 0),
        major: b[2],
        minor: b[3],
        kind: b[7],
        name: latin1(b, 8, 8),
        seq: b[16],
        node_type: b[17],
        options: u16le(b, 18),
        timestamp: u32le(b, 20),
    })
}

/// Opt-in (68 bytes): node count 24, listener port 26, uptime 28 (s, rolls over every 12 h), vendor 32 (16),
/// application 48 (16), version 64..66.
pub fn opt_in(
    me: &mut Me,
    node_count: u16,
    listener_port: u16,
    uptime_s: u64,
    micros: u32,
) -> Vec<u8> {
    let mut b = header(me, msg::OPT_IN, 68, micros);
    b[24..26].copy_from_slice(&node_count.to_le_bytes());
    b[26..28].copy_from_slice(&listener_port.to_le_bytes());
    b[28..30].copy_from_slice(&((uptime_s % 43200) as u16).to_le_bytes());
    let (vendor, app) = (me.vendor.clone(), me.app.clone());
    put(&mut b, 32, 16, &vendor);
    put(&mut b, 48, 16, &app);
    b[64..67].copy_from_slice(&me.version);
    b
}

#[derive(Debug, Clone, PartialEq)]
pub struct OptIn {
    pub node_count: u16,
    pub listener_port: u16,
    pub vendor: String,
    pub app: String,
    pub version: [u8; 3],
}

pub fn parse_opt_in(b: &[u8]) -> Option<OptIn> {
    (b.len() >= 68).then(|| OptIn {
        node_count: u16le(b, 24),
        listener_port: u16le(b, 26),
        vendor: latin1(b, 32, 16),
        app: latin1(b, 48, 16),
        version: [b[64], b[65], b[66]],
    })
}

/// Opt-out (28 bytes): node count 24, listener port 26.
pub fn opt_out(me: &mut Me, node_count: u16, listener_port: u16, micros: u32) -> Vec<u8> {
    let mut b = header(me, msg::OPT_OUT, 28, micros);
    b[24..26].copy_from_slice(&node_count.to_le_bytes());
    b[26..28].copy_from_slice(&listener_port.to_le_bytes());
    b
}

/// Request (26 bytes): data type 24, layer 25. By the spec unicast to the master's listener port; the Bridge
/// wants it broadcast to 60000.
pub fn request(me: &mut Me, data_type: u8, layer: u8, micros: u32) -> Vec<u8> {
    let mut b = header(me, msg::REQUEST, 26, micros);
    b[24] = data_type;
    b[25] = layer;
    b
}

/// Time sync (32 bytes): step 24 (0 = initialise, 1 = response), listener port 26, remote timestamp 28.
pub fn time_sync(
    me: &mut Me,
    step: u8,
    listener_port: u16,
    remote_timestamp: u32,
    micros: u32,
) -> Vec<u8> {
    let mut b = header(me, msg::TIME_SYNC, 32, micros);
    b[24] = step;
    b[26..28].copy_from_slice(&listener_port.to_le_bytes());
    b[28..32].copy_from_slice(&remote_timestamp.to_le_bytes());
    b
}

/// Time sync: (step, listener port).
pub fn parse_time_sync(b: &[u8]) -> Option<(u8, u16)> {
    (b.len() >= 32).then(|| (b[24], u16le(b, 26)))
}

/// Error / notification (30 bytes): data type 24, layer 25, code 26 (u16), message type of the request 28.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErrorNote {
    pub data_type: u8,
    pub layer: u8,
    pub code: u16,
}

pub fn parse_error(b: &[u8]) -> Option<ErrorNote> {
    (b.len() >= 30).then(|| ErrorNote {
        data_type: b[24],
        layer: b[25],
        code: u16le(b, 26),
    })
}

/// Status (300 bytes): track IDs of the layers at 50..81 (u32 each).
pub fn parse_status_track_ids(b: &[u8]) -> Option<[u32; LAYERS]> {
    if b.len() < 85 {
        return None;
    }
    let mut ids = [0; LAYERS];
    for (i, id) in ids.iter_mut().enumerate() {
        *id = u32le(b, 50 + i * 4);
    }
    Some(ids)
}

/// Time packet (162 bytes), per layer i: current time ms 24+4i, total time ms 56+4i, beat marker 88+i,
/// layer state 96+i, on air 154+i.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayerTime {
    pub time_ms: u32,
    pub total_ms: u32,
    pub beat_marker: u8,
    pub state: u8,
    pub on_air: Option<u8>,
}

pub fn parse_time(b: &[u8]) -> Option<[LayerTime; LAYERS]> {
    if b.len() < 104 {
        return None;
    }
    let mut out = [LayerTime::default(); LAYERS];
    for (i, l) in out.iter_mut().enumerate() {
        *l = LayerTime {
            time_ms: u32le(b, 24 + i * 4),
            total_ms: u32le(b, 56 + i * 4),
            beat_marker: b[88 + i],
            state: b[96 + i],
            on_air: (b.len() >= 162).then(|| b[154 + i]),
        };
    }
    Some(out)
}

/// Metrics (122 bytes): layer 25, state 27, track length ms 32, position ms 36, speed 40 (32768 = 100 %),
/// beat number 57, BPM 112, pitch bend 116, track ID 118.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub layer: u8,
    pub state: u8,
    /// This layer is the sync master.
    pub sync_master: bool,
    pub length_ms: u32,
    pub position_ms: u32,
    pub speed: u32,
    pub bpm_raw: u32,
    pub track_id: u32,
}

pub fn parse_metrics(b: &[u8]) -> Option<Metrics> {
    (b.len() >= 122).then(|| Metrics {
        layer: b[25],
        state: b[27],
        sync_master: b[29] != 0,
        length_ms: u32le(b, 32),
        position_ms: u32le(b, 36),
        speed: u32le(b, 40),
        bpm_raw: u32le(b, 112),
        track_id: u32le(b, 118),
    })
}

/// BPM from the metrics value. The spec gives the range "0.01~999.99" for a u32 and no unit; hundredths is
/// assumed (docs/tcnet-notes.md, open point).
pub fn bpm_of(raw: u32) -> f64 {
    raw as f64 / 100.0
}

/// Text field of the metadata packet: UTF-8 before protocol 3.5, UTF-16 from 3.5 on (byte order not stated;
/// little endian like everything else, big endian if the bytes say so).
pub fn decode_text(b: &[u8], major: u8, minor: u8) -> String {
    let utf16 = major > 3 || (major == 3 && minor >= 5);
    let looks_le = b.len() > 1 && b[0] != 0 && b[1] == 0;
    let looks_be = b.len() > 1 && b[0] == 0 && b[1] != 0;
    let s = if looks_be || utf16 || looks_le {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if looks_be {
                    u16::from_be_bytes([c[0], c[1]])
                } else {
                    u16::from_le_bytes([c[0], c[1]])
                }
            })
            .take_while(|&u| u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    };
    s.trim().to_owned()
}

/// Metadata (548 bytes): artist 29 (256), title 285 (256), key 541, track ID 543.
#[derive(Debug, Clone, PartialEq)]
pub struct Metadata {
    pub layer: u8,
    pub artist: String,
    pub title: String,
    pub track_id: u32,
}

pub fn parse_metadata(b: &[u8], h: &Header) -> Option<Metadata> {
    (b.len() >= 547).then(|| Metadata {
        layer: b[25],
        artist: decode_text(&b[29..285], h.major, h.minor),
        title: decode_text(&b[285..541], h.major, h.minor),
        track_id: u32le(b, 543),
    })
}

/// One packet of split data: total size 26, total packets 30, packet number 34, payload 42+.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk<'a> {
    pub data_type: u8,
    pub layer: u8,
    pub size: u32,
    pub total: u32,
    pub packet_no: u32,
    pub payload: &'a [u8],
}

pub fn parse_chunk(b: &[u8]) -> Option<Chunk<'_>> {
    (b.len() >= 42).then(|| Chunk {
        data_type: b[24],
        layer: b[25],
        size: u32le(b, 26),
        total: u32le(b, 30),
        packet_no: u32le(b, 34),
        payload: &b[42..],
    })
}

/// Beat grid entry: 8 bytes per beat at beat number × 8: beat number (u16), type (20 = downbeat, 10 = upbeat),
/// reserved, time in ms (u32). Empty slots are skipped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridBeat {
    pub beat: u16,
    pub downbeat: bool,
    pub ms: u32,
}

pub fn decode_beat_grid(d: &[u8]) -> Vec<GridBeat> {
    d.as_chunks::<8>()
        .0
        .iter()
        .filter_map(|e| {
            let (beat, kind, ms) = (u16le(e, 0), e[2], u32le(e, 4));
            (beat != 0 || kind != 0 || ms != 0).then_some(GridBeat {
                beat,
                downbeat: kind == 20,
                ms,
            })
        })
        .collect()
}

/// Waveform: pairs of bar colour and bar level -> (levels, colours). The spec's "odd bytes are levels, even bytes
/// colours" counts from 0; node-tcnet checked that on a real Bridge (docs/tcnet-notes.md).
pub fn decode_wave(d: &[u8]) -> (Vec<u8>, Vec<u8>) {
    d.as_chunks::<2>().0.iter().map(|p| (p[1], p[0])).unzip()
}

#[cfg(test)]
pub(crate) mod build {
    //! Packets a master sends, for the tests (the layouts are those of `simulate.mjs`).
    use super::*;

    pub fn time(me: &mut Me, layers: &[LayerTime]) -> Vec<u8> {
        let mut b = header(me, msg::TIME, 162, 0);
        for (i, l) in layers.iter().enumerate() {
            b[24 + i * 4..28 + i * 4].copy_from_slice(&l.time_ms.to_le_bytes());
            b[56 + i * 4..60 + i * 4].copy_from_slice(&l.total_ms.to_le_bytes());
            b[88 + i] = l.beat_marker;
            b[96 + i] = l.state;
            b[154 + i] = l.on_air.unwrap_or(0);
        }
        b
    }

    pub fn metrics(me: &mut Me, layer: u8, bpm: f64, track_id: u32) -> Vec<u8> {
        let mut b = header(me, msg::DATA, 122, 0);
        b[24] = data::METRICS;
        b[25] = layer;
        b[27] = STATE_PLAYING;
        b[40..44].copy_from_slice(&32768u32.to_le_bytes());
        b[112..116].copy_from_slice(&((bpm * 100.0).round() as u32).to_le_bytes());
        b[118..122].copy_from_slice(&track_id.to_le_bytes());
        b
    }

    pub fn metadata(me: &mut Me, layer: u8, artist: &str, title: &str) -> Vec<u8> {
        let mut b = header(me, msg::DATA, 548, 0);
        b[24] = data::METADATA;
        b[25] = layer;
        for (o, s) in [(29, artist), (285, title)] {
            for (i, u) in s.encode_utf16().take(127).enumerate() {
                b[o + 2 * i..o + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
            }
        }
        b
    }

    pub fn chunks(me: &mut Me, data_type: u8, layer: u8, d: &[u8], per: usize) -> Vec<Vec<u8>> {
        let total = d.len().div_ceil(per).max(1);
        (0..total)
            .map(|i| {
                let part = &d[(i * per).min(d.len())..((i + 1) * per).min(d.len())];
                let mut b = header(me, msg::DATA, 42 + part.len(), 0);
                b[24] = data_type;
                b[25] = layer;
                b[26..30].copy_from_slice(&(d.len() as u32).to_le_bytes());
                b[30..34].copy_from_slice(&(total as u32).to_le_bytes());
                b[34..38].copy_from_slice(&(i as u32).to_le_bytes());
                b[42..].copy_from_slice(part);
                b
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn me(name: &str) -> Me {
        Me {
            node_id: 0x1234,
            name: name.into(),
            node_type: NODE_SLAVE,
            options: 0,
            vendor: "clip-sequencer".into(),
            app: "decks".into(),
            version: [0, 6, 0],
            major: 3,
            minor: 5,
            seq: 0,
        }
    }

    #[test]
    fn header_layout() {
        let mut m = me("DECKVIEW");
        let b = header(&mut m, msg::OPT_IN, 68, 999_999);
        assert_eq!(&b[0..2], &[0x34, 0x12]);
        assert_eq!((b[2], b[3]), (3, 5));
        assert_eq!(&b[4..8], b"TCN\x02");
        assert_eq!(&b[8..16], b"DECKVIEW");
        assert_eq!(b[16], 1);
        assert_eq!(b[17], NODE_SLAVE);
        assert_eq!(&b[20..24], &999_999u32.to_le_bytes());
        let h = parse_header(&b).unwrap();
        assert_eq!(
            (h.node_id, h.kind, h.name.as_str()),
            (0x1234, msg::OPT_IN, "DECKVIEW")
        );
    }

    #[test]
    fn opt_in_layout() {
        let mut m = me("DECKVIEW");
        let b = opt_in(&mut m, 2, 65023, 43201, 0);
        let o = parse_opt_in(&b).unwrap();
        assert_eq!(o.listener_port, 65023);
        assert_eq!(&b[28..30], &1u16.to_le_bytes()); // uptime rolls over after 12 h
        assert_eq!(
            (o.vendor.as_str(), o.app.as_str(), o.version),
            ("clip-sequencer", "decks", [0, 6, 0])
        );
    }

    #[test]
    fn time_and_metrics() {
        let mut m = me("TCNSIM");
        let layers = [LayerTime {
            time_ms: 61_500,
            total_ms: 300_000,
            beat_marker: 2,
            state: STATE_PLAYING,
            on_air: Some(255),
        }; 1];
        let t = parse_time(&build::time(&mut m, &layers)).unwrap();
        assert_eq!(t[0], layers[0]);
        assert_eq!(t[1].total_ms, 0);
        let x = parse_metrics(&build::metrics(&mut m, 2, 128.0, 77)).unwrap();
        assert_eq!(
            (x.layer, bpm_of(x.bpm_raw), x.track_id, x.speed),
            (2, 128.0, 77, 32768)
        );
    }

    #[test]
    fn metadata_text() {
        let mut m = me("TCNSIM");
        let b = build::metadata(&mut m, 1, "Ärtist", "Title");
        let h = parse_header(&b).unwrap();
        let x = parse_metadata(&b, &h).unwrap();
        assert_eq!((x.artist.as_str(), x.title.as_str()), ("Ärtist", "Title"));
        // UTF-8 before 3.5
        let mut raw = vec![0u8; 256];
        raw[..5].copy_from_slice(b"Hello");
        assert_eq!(decode_text(&raw, 3, 4), "Hello");
    }

    #[test]
    fn split_data_and_grid() {
        let mut m = me("TCNSIM");
        let mut grid = vec![0u8; 3 * 8];
        for (beat, kind, ms) in [(1u16, 20u8, 500u32), (2, 10, 969)] {
            let o = beat as usize * 8;
            grid[o..o + 2].copy_from_slice(&beat.to_le_bytes());
            grid[o + 2] = kind;
            grid[o + 4..o + 8].copy_from_slice(&ms.to_le_bytes());
        }
        let parts = build::chunks(&mut m, data::BEAT_GRID, 1, &grid, 10);
        assert_eq!(parts.len(), 3);
        let c = parse_chunk(&parts[2]).unwrap();
        assert_eq!(
            (c.size, c.total, c.packet_no, c.payload.len()),
            (24, 3, 2, 4)
        );
        let joined: Vec<u8> = parts
            .iter()
            .flat_map(|p| parse_chunk(p).unwrap().payload.to_vec())
            .collect();
        assert_eq!(
            decode_beat_grid(&joined),
            vec![
                GridBeat {
                    beat: 1,
                    downbeat: true,
                    ms: 500
                },
                GridBeat {
                    beat: 2,
                    downbeat: false,
                    ms: 969
                }
            ]
        );
        assert_eq!(
            decode_wave(&[10, 200, 20, 100]),
            (vec![200, 100], vec![10, 20])
        );
    }
}
