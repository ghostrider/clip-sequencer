//! rekordbox analysis files (`ANLZ0000.DAT`, `.EXT`, `.2EX`; layout as in Deep Symmetry's crate-digger,
//! `docs/prodjlink-notes.md`): the beat grid and the waveforms. Big endian throughout.

use crate::model::Waveform;

/// Detail waveforms have 150 entries per second.
pub const DETAIL_PER_SECOND: f64 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// 1..4 within the bar.
    pub in_bar: u16,
    /// Tempo × 100.
    pub bpm100: u16,
    pub ms: u32,
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_be_bytes([x[0], x[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

/// One tagged section: the whole section (header included) and its header length.
#[derive(Clone, Copy)]
pub struct Section<'a> {
    pub tag: [u8; 4],
    pub header: usize,
    pub bytes: &'a [u8],
}

impl Section<'_> {
    fn body(&self) -> &[u8] {
        self.bytes.get(self.header..).unwrap_or_default()
    }
}

/// The sections of one file (`PMAI` header first).
pub fn sections(file: &[u8]) -> Vec<Section<'_>> {
    let mut out = Vec::new();
    if file.get(..4) != Some(b"PMAI") {
        return out;
    }
    let mut at = be32(file, 4).unwrap_or(0) as usize;
    while let (Some(tag), Some(header), Some(len)) =
        (file.get(at..at + 4), be32(file, at + 4), be32(file, at + 8))
    {
        let (header, len) = (header as usize, len as usize);
        if len < 12 || header > len || at + len > file.len() {
            break;
        }
        out.push(Section {
            tag: tag.try_into().unwrap(),
            header,
            bytes: &file[at..at + len],
        });
        at += len;
    }
    out
}

/// PQTZ: beats of 8 bytes (beat in bar, tempo × 100, time ms); the count at 20.
pub fn beat_grid(s: &Section) -> Vec<Beat> {
    let n = be32(s.bytes, 20).unwrap_or(0) as usize;
    s.body()
        .as_chunks::<8>()
        .0
        .iter()
        .take(n)
        .map(|e| Beat {
            in_bar: be16(e, 0).unwrap_or(0),
            bpm100: be16(e, 2).unwrap_or(0),
            ms: be32(e, 4).unwrap_or(0),
        })
        .collect()
}

/// PWV6 (preview, 1200 entries) and PWV7 (detail, 150 per second): 3 bytes per entry in the order mid, high,
/// low (bytes per entry at 12, entries at 16). Returned as low, mid, high, scaled so the loudest value is 255.
pub fn three_band(s: &Section, seconds_per_point: impl Fn(usize) -> f64) -> Option<Waveform> {
    if be32(s.bytes, 12)? != 3 {
        return None;
    }
    let n = be32(s.bytes, 16)? as usize;
    let raw: Vec<[u8; 3]> = s
        .body()
        .as_chunks::<3>()
        .0
        .iter()
        .take(n)
        .map(|e| [e[2], e[0], e[1]])
        .collect();
    if raw.is_empty() {
        return None;
    }
    let max = raw.iter().flatten().copied().max().unwrap_or(1).max(1) as u32;
    Some(Waveform {
        bands: vec!["low".into(), "mid".into(), "high".into()],
        points: raw.len(),
        seconds_per_point: seconds_per_point(raw.len()),
        values: raw
            .iter()
            .flatten()
            .map(|&v| (v as u32 * 255 / max) as u8)
            .collect(),
        tint: None,
    })
}

/// PWAV (preview, count at 12) and PWV3 (detail, count at 16): one byte per entry, height in the low 5 bits,
/// whiteness in the high 3 (0 blue … 7 white). One band, with the whiteness as tint.
pub fn blue(s: &Section, seconds_per_point: impl Fn(usize) -> f64) -> Option<Waveform> {
    let n = match &s.tag {
        b"PWAV" => be32(s.bytes, 12)?,
        b"PWV3" => be32(s.bytes, 16)?,
        _ => return None,
    } as usize;
    let d: Vec<u8> = s.body().iter().take(n).copied().collect();
    if d.is_empty() {
        return None;
    }
    let max = d.iter().map(|v| v & 31).max().unwrap_or(1).max(1) as u32;
    Some(Waveform {
        bands: vec!["level".into()],
        points: d.len(),
        seconds_per_point: seconds_per_point(d.len()),
        values: d
            .iter()
            .map(|v| ((v & 31) as u32 * 255 / max) as u8)
            .collect(),
        tint: Some(d.iter().map(|v| (v >> 5) * 36).collect()),
    })
}

/// What a track's analysis files hold.
#[derive(Debug, Default)]
pub struct Analysis {
    pub beats: Vec<Beat>,
    pub overview: Option<Waveform>,
    pub detail: Option<Waveform>,
}

/// Reads the files of one track (any may be missing). `length_s`: the track length (0 if unknown: then the
/// detail waveform's length counts, at 150 entries per second).
pub fn analyse(files: &[&[u8]], length_s: f64) -> Analysis {
    let all: Vec<Section> = files.iter().flat_map(|f| sections(f)).collect();
    let find = |tag: &[u8; 4]| all.iter().find(|s| &s.tag == tag);
    let detail_at = |_: usize| 1.0 / DETAIL_PER_SECOND;
    let detail = find(b"PWV7")
        .and_then(|s| three_band(s, detail_at))
        .or_else(|| find(b"PWV3").and_then(|s| blue(s, detail_at)));
    let length = if length_s > 0.0 {
        length_s
    } else {
        detail
            .as_ref()
            .map_or(0.0, |d| d.points as f64 / DETAIL_PER_SECOND)
    };
    let over_at = |n: usize| if n > 0 { length / n as f64 } else { 0.0 };
    // The preview of the same kind as the detail, so both views look alike.
    let three = detail.as_ref().is_some_and(|d| d.bands.len() == 3);
    let overview = if three {
        find(b"PWV6").and_then(|s| three_band(s, over_at))
    } else {
        None
    }
    .or_else(|| find(b"PWAV").and_then(|s| blue(s, over_at)))
    .or_else(|| find(b"PWV6").and_then(|s| three_band(s, over_at)));
    Analysis {
        beats: find(b"PQTZ").map(beat_grid).unwrap_or_default(),
        overview: if length > 0.0 { overview } else { None },
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(tag: &[u8; 4], head: &[u32], body: &[u8]) -> Vec<u8> {
        let header = 12 + head.len() * 4;
        let mut v = tag.to_vec();
        v.extend_from_slice(&(header as u32).to_be_bytes());
        v.extend_from_slice(&((header + body.len()) as u32).to_be_bytes());
        for h in head {
            v.extend_from_slice(&h.to_be_bytes());
        }
        v.extend_from_slice(body);
        v
    }

    fn file(secs: &[Vec<u8>]) -> Vec<u8> {
        let mut v = b"PMAI".to_vec();
        v.extend_from_slice(&28u32.to_be_bytes());
        let total = 28 + secs.iter().map(Vec::len).sum::<usize>();
        v.extend_from_slice(&(total as u32).to_be_bytes());
        v.resize(28, 0);
        for s in secs {
            v.extend_from_slice(s);
        }
        v
    }

    #[test]
    fn beat_grid_entries() {
        let mut body = Vec::new();
        for (n, ms) in [(1u16, 26u32), (2, 518), (3, 1009)] {
            body.extend_from_slice(&n.to_be_bytes());
            body.extend_from_slice(&12200u16.to_be_bytes());
            body.extend_from_slice(&ms.to_be_bytes());
        }
        let f = file(&[section(b"PQTZ", &[0, 0x80000, 3], &body)]);
        let a = analyse(&[&f], 10.0);
        assert_eq!(a.beats.len(), 3);
        assert_eq!(
            a.beats[1],
            Beat {
                in_bar: 2,
                bpm100: 12200,
                ms: 518
            }
        );
    }

    #[test]
    fn three_band_waveforms_come_as_low_mid_high() {
        // Entries: mid, high, low.
        let detail = section(b"PWV7", &[3, 2, 0x960000], &[10, 20, 40, 5, 5, 0]);
        let preview = section(b"PWV6", &[3, 1], &[1, 2, 4]);
        let blue = section(b"PWAV", &[1, 0x10000], &[0xff]);
        let f = file(&[detail, preview]);
        let dat = file(&[blue]);
        let a = analyse(&[&dat, &f], 0.0);
        let d = a.detail.unwrap();
        assert_eq!(d.bands, ["low", "mid", "high"]);
        assert_eq!(d.points, 2);
        assert_eq!(d.values, vec![255, 63, 127, 0, 31, 31]);
        assert!((d.seconds_per_point - 1.0 / 150.0).abs() < 1e-12);
        // The 3-band preview wins over the blue one; the length comes from the detail (2 / 150 s).
        let o = a.overview.unwrap();
        assert_eq!(o.bands.len(), 3);
        assert_eq!(o.values, vec![255, 63, 127]);
        assert!((o.seconds_per_point - 2.0 / 150.0).abs() < 1e-12);
    }

    #[test]
    fn blue_waveforms_without_three_bands() {
        let pwav = section(b"PWAV", &[2, 0x10000], &[0b111_11111, 0b000_01111]);
        let pwv3 = section(b"PWV3", &[1, 3, 0x960000], &[31, 0, 0b010_00001]);
        let f = file(&[pwav, pwv3]);
        let a = analyse(&[&f], 4.0);
        let o = a.overview.unwrap();
        assert_eq!(o.bands, ["level"]);
        assert_eq!(o.values, vec![255, 123]);
        assert_eq!(o.tint.as_deref(), Some(&[252, 0][..]));
        assert_eq!(o.seconds_per_point, 2.0);
        assert_eq!(a.detail.unwrap().points, 3);
    }

    #[test]
    fn broken_files_give_nothing() {
        assert!(sections(b"PMAI").is_empty());
        assert!(sections(b"nope and more bytes").is_empty());
        let mut f = file(&[section(b"PQTZ", &[0, 0, 1], &[0; 8])]);
        f.truncate(f.len() - 3);
        assert!(analyse(&[&f], 1.0).beats.is_empty());
    }
}
