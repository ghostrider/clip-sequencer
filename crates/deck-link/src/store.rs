//! Track analyses (waveforms, beat grid) kept on disk, so a track seen before has its waveform at once the next time
//! a DJ plays it, from any player or medium, also when the device can't deliver it then. Found by artist, title and
//! length (device keys change with the player and the medium), per analysis family: rekordbox (Pro DJ Link, TCNet)
//! and Engine DJ (StageLinQ) analyse differently, so their grids are not mixed.

use std::path::{Path, PathBuf};

use crate::model::TrackInfo;

/// Lengths within this many seconds count as the same track.
const LENGTH_TOLERANCE_S: f64 = 2.0;

/// Which analyses can stand in for each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Rekordbox,
    Engine,
}

impl Family {
    fn name(self) -> &'static str {
        match self {
            Family::Rekordbox => "rekordbox",
            Family::Engine => "engine",
        }
    }
}

pub struct Store {
    dir: PathBuf,
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// FNV-1a: a stable file name for an artist and title.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    /// The file for an artist and title (None without a title: nothing to know the track by).
    fn file(&self, family: Family, artist: &str, title: &str) -> Option<PathBuf> {
        let title = norm(title);
        if title.is_empty() {
            return None;
        }
        let id = format!("{}\u{1f}{title}", norm(artist));
        Some(
            self.dir
                .join(family.name())
                .join(format!("{:016x}.json", fnv(&id))),
        )
    }

    fn read(path: &Path) -> Vec<TrackInfo> {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// A complete analysis of this track, with `key` put in; `length_s` 0 (unknown) matches any length.
    pub fn find(
        &self,
        family: Family,
        key: &str,
        artist: &str,
        title: &str,
        length_s: f64,
    ) -> Option<TrackInfo> {
        let path = self.file(family, artist, title)?;
        let (a, t) = (norm(artist), norm(title));
        Store::read(&path)
            .into_iter()
            .filter(|x| norm(&x.artist) == a && norm(&x.title) == t && x.complete())
            .filter(|x| {
                length_s <= 0.0
                    || x.length_s <= 0.0
                    || (x.length_s - length_s).abs() <= LENGTH_TOLERANCE_S
            })
            .min_by(|x, y| {
                let d = |v: &TrackInfo| (v.length_s - length_s).abs();
                d(x).total_cmp(&d(y))
            })
            .map(|mut x| {
                x.key = key.to_owned();
                x
            })
    }

    /// Keeps a complete analysis, unless one of the same track is there already. True if written.
    pub fn keep(&self, family: Family, t: &TrackInfo) -> std::io::Result<bool> {
        if !t.complete() || t.length_s <= 0.0 {
            return Ok(false);
        }
        let Some(path) = self.file(family, &t.artist, &t.title) else {
            return Ok(false);
        };
        if self
            .find(family, &t.key, &t.artist, &t.title, t.length_s)
            .is_some()
        {
            return Ok(false);
        }
        let mut all = Store::read(&path);
        all.push(t.clone());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written aside and renamed: a crash never leaves half a file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(&all).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Grid, Marker, Waveform};

    fn track(key: &str, artist: &str, title: &str, length_s: f64) -> TrackInfo {
        TrackInfo {
            key: key.into(),
            title: title.into(),
            artist: artist.into(),
            length_s,
            bpm: 124.0,
            overview: Some(Waveform {
                bands: vec!["low".into()],
                points: 2,
                seconds_per_point: 1.0,
                values: vec![1, 2],
                tint: None,
            }),
            detail: None,
            grid: Some(Grid {
                markers: vec![
                    Marker {
                        seconds: 0.1,
                        beat: 1,
                    },
                    Marker {
                        seconds: 0.6,
                        beat: 2,
                    },
                ],
            }),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deck-store-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn keeps_once_and_finds_by_names_and_length() {
        let d = dir("keep");
        let s = Store::new(d.clone());
        let t = track("pdl:3:3:78", "Durante", "Coaster (Durante Remix)", 398.0);
        assert!(s.keep(Family::Rekordbox, &t).unwrap());
        // There already (also from another player or medium): not written again.
        assert!(!s
            .keep(
                Family::Rekordbox,
                &track("pdl:1:2:5", "Durante", "Coaster (Durante Remix)", 399.0)
            )
            .unwrap());
        let f = s
            .find(
                Family::Rekordbox,
                "pdl:4:3:9",
                " durante ",
                "COASTER  (Durante Remix)",
                397.0,
            )
            .unwrap();
        assert_eq!(f.key, "pdl:4:3:9");
        assert_eq!(f.grid, t.grid);
        // Unknown length matches; another length, another family or another title doesn't.
        assert!(s
            .find(
                Family::Rekordbox,
                "k",
                "Durante",
                "Coaster (Durante Remix)",
                0.0
            )
            .is_some());
        assert!(s
            .find(
                Family::Rekordbox,
                "k",
                "Durante",
                "Coaster (Durante Remix)",
                420.0
            )
            .is_none());
        assert!(s
            .find(
                Family::Engine,
                "k",
                "Durante",
                "Coaster (Durante Remix)",
                398.0
            )
            .is_none());
        assert!(s
            .find(Family::Rekordbox, "k", "Durante", "Coaster", 398.0)
            .is_none());
        // Another edit of the same title (other length) is kept beside it.
        assert!(s
            .keep(
                Family::Rekordbox,
                &track("k2", "Durante", "Coaster (Durante Remix)", 240.0)
            )
            .unwrap());
        assert_eq!(
            s.find(
                Family::Rekordbox,
                "k",
                "Durante",
                "Coaster (Durante Remix)",
                241.0
            )
            .unwrap()
            .length_s,
            240.0
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn incomplete_or_untitled_is_not_kept() {
        let d = dir("skip");
        let s = Store::new(d.clone());
        let mut t = track("k", "A", "B", 100.0);
        t.grid = None;
        assert!(!s.keep(Family::Engine, &t).unwrap());
        assert!(!s
            .keep(Family::Engine, &track("k", "A", "  ", 100.0))
            .unwrap());
        assert!(!d.exists());
    }
}
