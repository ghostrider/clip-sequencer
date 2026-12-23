//! Engine DJ library files as found on the player's card (`docs/stagelinq-notes.md`): the SQLite database m.db,
//! overview waveforms `OverviewData/<library uuid>/<track id>.rgb`, beat grids in `PerformanceData.beatData`.

use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::wire::{rd_f64, rd_u64};

/// Qt qCompress: u32 BE uncompressed size, then zlib.
fn q_uncompress(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(b.get(4..)?)
        .take(256 << 20)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// A track row of the library.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: i64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub length: Option<f64>,
    pub bpm_analyzed: Option<f64>,
    pub beat_data: Option<Vec<u8>>,
}

pub struct Library {
    db: Connection,
    pub uuid: String,
}

const SELECT: &str =
    "select t.id, t.title, t.artist, t.length, t.bpmAnalyzed, p.beatData from Track t \
                      left join PerformanceData p on p.trackId = t.id where ";

impl Library {
    /// Opens a local copy of m.db (read-only).
    pub fn open(file: &Path) -> rusqlite::Result<Library> {
        let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let uuid: String = db.query_row("select uuid from Information", [], |r| r.get(0))?;
        Ok(Library { db, uuid })
    }

    /// Track row for a deck's track URI (streaming URI, or a file path at the end of it).
    pub fn find(&self, uri: &str) -> Option<Row> {
        let row = |r: &rusqlite::Row| {
            Ok(Row {
                id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                length: r.get(3)?,
                bpm_analyzed: r.get(4)?,
                beat_data: r.get(5)?,
            })
        };
        let by_uri = self
            .db
            .query_row(&format!("{SELECT}t.uri = ?"), [uri], row)
            .optional()
            .ok()
            .flatten();
        if by_uri.is_some() || uri.starts_with("streaming:") {
            return by_uri;
        }
        let file = uri.rsplit('/').next().unwrap_or(uri);
        self.db
            .query_row(&format!("{SELECT}t.path like ?"), [format!("%{file}")], row)
            .optional()
            .ok()
            .flatten()
    }

    /// Path of a track's overview file on a source, e.g. "/NO NAME (SD)".
    pub fn overview_path(&self, source: &str, id: i64) -> String {
        format!(
            "{source}/Engine Library/Database2/OverviewData/{}/{id}.rgb",
            self.uuid
        )
    }
}

/// An overview file: 3 values per point (low, mid, high), samples per point.
pub struct Overview {
    pub points: usize,
    pub samples_per_point: f64,
    /// Scaled to 0..255 by the largest value.
    pub values: Vec<u8>,
}

pub fn decode_overview(buf: &[u8]) -> Option<Overview> {
    let d = q_uncompress(buf)?;
    let n = rd_u64(&d, 0)? as usize;
    let samples_per_point = rd_f64(&d, 16)?;
    let data = d.get(24..24 + n.checked_mul(3)?)?;
    // The 3 trailing bytes are not the data maxima (the data goes higher): scale by the real maximum.
    let top = data.iter().copied().max().unwrap_or(1).max(1) as u32;
    Some(Overview {
        points: n,
        samples_per_point,
        values: data.iter().map(|&v| (v as u32 * 255 / top) as u8).collect(),
    })
}

/// The adjusted beat grid of `PerformanceData.beatData` (the default grid if there is no adjusted one).
pub struct BeatData {
    pub sample_rate: f64,
    /// (sample, beat number)
    pub markers: Vec<(f64, i64)>,
}

pub fn decode_beat_data(blob: &[u8]) -> Option<BeatData> {
    let b = q_uncompress(blob)?;
    let sample_rate = rd_f64(&b, 0)?;
    let mut o = 17; // sample rate, samples, "beat data set" flag
    let mut grid = || -> Option<Vec<(f64, i64)>> {
        let n = rd_u64(&b, o)? as usize;
        o += 8;
        let mut m = Vec::with_capacity(n.min(4096));
        for _ in 0..n {
            let e = b.get(o..o + 24)?;
            m.push((
                f64::from_le_bytes(e[..8].try_into().ok()?),
                i64::from_le_bytes(e[8..16].try_into().ok()?),
            ));
            o += 24;
        }
        Some(m)
    };
    let default = grid()?;
    let adjusted = grid().unwrap_or_default();
    Some(BeatData {
        sample_rate,
        markers: if adjusted.is_empty() {
            default
        } else {
            adjusted
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn q_compress(d: &[u8]) -> Vec<u8> {
        let mut out = (d.len() as u32).to_be_bytes().to_vec();
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(d).unwrap();
        out.extend(z.finish().unwrap());
        out
    }

    #[test]
    fn overview() {
        let mut d = 2u64.to_be_bytes().to_vec();
        d.extend([0; 8]);
        d.extend(441.0f64.to_be_bytes());
        d.extend([10, 20, 40, 0, 5, 20]);
        d.extend([1, 1, 1]);
        let o = decode_overview(&q_compress(&d)).unwrap();
        assert_eq!(o.points, 2);
        assert_eq!(o.samples_per_point, 441.0);
        assert_eq!(o.values, vec![63, 127, 255, 0, 31, 127]);
    }

    #[test]
    fn beat_data_prefers_the_adjusted_grid() {
        let mut d = 44100.0f64.to_be_bytes().to_vec();
        d.extend(1e7f64.to_be_bytes());
        d.push(1);
        for grid in [vec![(0.0f64, 0i64)], vec![(100.0, -1), (44100.0, 2)]] {
            d.extend((grid.len() as u64).to_be_bytes());
            for (s, beat) in grid {
                d.extend(s.to_le_bytes());
                d.extend(beat.to_le_bytes());
                d.extend([0; 8]);
            }
        }
        let g = decode_beat_data(&q_compress(&d)).unwrap();
        assert_eq!(g.sample_rate, 44100.0);
        assert_eq!(g.markers, vec![(100.0, -1), (44100.0, 2)]);
    }
}
