//! The stem tagger's files (`<name>.labels.json`, `<name>.detected.json`, tools/stem-tagger/README.md) into an entry.

use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

use crate::model::*;

/// `<name>.labels.json` (version 1), the parts the library keeps.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Labels {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub audio: Option<Audio>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub grid: Option<TaggerGrid>,
    #[serde(default)]
    pub lanes: serde_json::Map<String, Value>,
    #[serde(default)]
    pub structure: Option<Vec<TaggerSection>>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Audio {
    #[serde(default)]
    pub duration_s: f64,
}

/// The tagger's grid: `beat_s` is the time of a downbeat.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TaggerGrid {
    pub bpm: f64,
    pub beat_s: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaggerSection {
    pub start_s: f64,
    pub end_s: f64,
    pub label: String,
    #[serde(default)]
    pub kicks: Option<bool>,
    #[serde(default)]
    pub kick_pattern: Option<String>,
}

/// `<name>.detected.json` (version 1), the parts the library uses.
#[derive(Debug, Clone, Deserialize)]
pub struct Detected {
    pub bpm: f64,
    pub beat_s: f64,
    #[serde(default)]
    pub structure: Vec<TaggerSection>,
}

impl Detected {
    pub fn grid(&self) -> Grid {
        Grid {
            bpm: self.bpm,
            beat0_s: self.beat_s,
        }
    }
    /// The detected structure in beats of `grid`.
    pub fn sections(&self, grid: Grid) -> Vec<Section> {
        sections(&self.structure, grid)
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum ImportError {
    #[error("labels.json version {0} is not supported (1 is)")]
    Version(u32),
    #[error("no beat grid: neither the labels nor a detected.json have one")]
    NoGrid,
    #[error("{0}")]
    Invalid(#[from] EntryError),
}

/// Beats of a time: on the nearest 1/8 note (the tagger's step) when within 0.01 beats of it (the files keep
/// seconds to 0.1 ms, which leaves 256.001 and the like), else rounded to 1/1000 (the track start, say).
fn beats(grid: Grid, s: f64) -> f64 {
    let b = grid.beat_at(s);
    let eighth = (b * 2.0).round() / 2.0;
    if (b - eighth).abs() < 0.01 {
        eighth
    } else {
        (b * 1000.0).round() / 1000.0
    }
}

fn sections(st: &[TaggerSection], grid: Grid) -> Vec<Section> {
    st.iter()
        .map(|s| Section {
            start: beats(grid, s.start_s),
            end: beats(grid, s.end_s),
            label: s.label.clone(),
            kicks: s.kicks,
            kick_pattern: s.kick_pattern.clone(),
        })
        .collect()
}

/// "Artist - Title" from a file name without extension (the first " - " splits; none: all title).
pub fn names_from_file(stem: &str) -> (String, String) {
    match stem.split_once(" - ") {
        Some((a, t)) => (a.trim().to_owned(), t.trim().to_owned()),
        None => (String::new(), stem.trim().to_owned()),
    }
}

/// An entry from a tagged (or only detected) track. `path`: the audio file; `stem`: its file name without
/// extension (title and artist come from it); `hash`: of the audio content.
pub fn from_tagger(
    id: Uuid,
    path: &str,
    stem: &str,
    hash: Option<String>,
    labels: Option<&Labels>,
    detected: Option<&Detected>,
) -> Result<Entry, ImportError> {
    if let Some(l) = labels {
        if l.version != 1 {
            return Err(ImportError::Version(l.version));
        }
    }
    let grid = labels
        .and_then(|l| l.grid)
        .map(|g| Grid {
            bpm: g.bpm,
            beat0_s: g.beat_s,
        })
        .or(detected.map(Detected::grid))
        .ok_or(ImportError::NoGrid)?;
    let (artist, title) = names_from_file(stem);
    let mut e = Entry::new(id);
    e.title = title;
    e.artist = artist;
    e.duration_s = labels
        .and_then(|l| l.audio.as_ref())
        .map(|a| a.duration_s)
        .unwrap_or(0.0);
    e.grid = Some(grid);
    e.sources.push(Source::File {
        path: path.to_owned(),
        hash,
        beat_offset: 0,
    });
    if let Some(l) = labels {
        e.sections = l.structure.as_deref().map(|st| sections(st, grid));
        e.lanes = l.lanes.clone();
        e.status = if l.status.as_deref() == Some("done") {
            Status::Done
        } else {
            Status::Draft
        };
        e.notes = l.notes.clone();
    }
    e.validate()?;
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn labels() -> Labels {
        serde_json::from_value(json!({
            "version": 1,
            "audio": { "file": "x.wav", "duration_s": 217.57, "sample_rate": 44100, "channels": 2 },
            "status": "done",
            "grid": null,
            "lanes": { "kick": { "base": "reference_kicks", "add": [], "remove": [123.7771], "complete": true } },
            "sections": [],
            "notes": "",
            "structure": [
                { "start_s": 0, "end_s": 31.3577, "bars": 16.25, "label": "intro" },
                { "start_s": 31.3577, "end_s": 93.2932, "bars": 32, "label": "main", "kicks": false,
                  "kick_pattern": "x...x..." }
            ]
        }))
        .unwrap()
    }

    fn detected() -> Detected {
        serde_json::from_value(json!({
            "version": 1, "bpm": 124, "beat_s": 0.39, "delay_s": {}, "reference_kicks": [],
            "structure": [ { "start_s": 0.39, "end_s": 15.874, "bars": 8, "label": "intro" } ]
        }))
        .unwrap()
    }

    #[test]
    fn tagged_track() {
        let e = from_tagger(
            Uuid::nil(),
            "C:/m/DVWLX - House Call.wav",
            "DVWLX - House Call - Instrumental version",
            Some("sha256:ab".into()),
            Some(&labels()),
            Some(&detected()),
        )
        .unwrap();
        assert_eq!(e.artist, "DVWLX");
        assert_eq!(e.title, "House Call - Instrumental version");
        assert_eq!(e.duration_s, 217.57);
        assert_eq!(e.status, Status::Done);
        let g = e.grid.unwrap();
        assert_eq!((g.bpm, g.beat0_s), (124.0, 0.39));
        let s = e.sections.as_ref().unwrap();
        assert_eq!(s[0].start, -0.806); // 0.39 s before beat 0 at 124 BPM
        assert_eq!(s[1].start, 64.0); // 31.3577 s = 16 bars after 0.39 s, ~0.0003 beats off
        assert_eq!(s[1].kicks, Some(false));
        assert_eq!(s[1].kick_pattern.as_deref(), Some("x...x..."));
        assert!(e.lanes.contains_key("kick"));
        assert!(matches!(&e.sources[0], Source::File { hash: Some(h), .. } if h == "sha256:ab"));
    }

    #[test]
    fn user_grid_wins_and_untagged_uses_detected() {
        let mut l = labels();
        l.grid = Some(TaggerGrid {
            bpm: 120.0,
            beat_s: 1.0,
        });
        let e = from_tagger(Uuid::nil(), "p", "t", None, Some(&l), Some(&detected())).unwrap();
        assert_eq!(e.grid.unwrap().beat0_s, 1.0);
        let e = from_tagger(
            Uuid::nil(),
            "p",
            "Only Title",
            None,
            None,
            Some(&detected()),
        )
        .unwrap();
        assert_eq!((e.artist.as_str(), e.title.as_str()), ("", "Only Title"));
        assert_eq!(e.sections, None, "untagged: the detected structure is used");
        assert_eq!(detected().sections(e.grid.unwrap())[0].start, 0.0);
    }

    #[test]
    fn snaps_noise_to_eighths() {
        let g = Grid {
            bpm: 126.0,
            beat0_s: 0.159,
        };
        assert_eq!(beats(g, g.time_of(256.0) + 0.0004), 256.0);
        assert_eq!(beats(g, g.time_of(10.5) - 0.0004), 10.5);
        assert_eq!(beats(g, 0.0), -0.334);
    }

    #[test]
    fn errors() {
        assert_eq!(
            from_tagger(Uuid::nil(), "p", "t", None, Some(&labels()), None).unwrap_err(),
            ImportError::NoGrid
        );
        let mut l = labels();
        l.version = 2;
        assert_eq!(
            from_tagger(Uuid::nil(), "p", "t", None, Some(&l), Some(&detected())).unwrap_err(),
            ImportError::Version(2)
        );
        let mut l = labels();
        l.structure.as_mut().unwrap()[0].label = "drop".into();
        assert!(matches!(
            from_tagger(Uuid::nil(), "p", "t", None, Some(&l), Some(&detected())),
            Err(ImportError::Invalid(EntryError::Label(0, _)))
        ));
    }
}
