//! `entry.json` (version 1, SPEC §17).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

pub const VERSION: u32 = 1;

/// Section labels (the stem tagger's).
pub const LABELS: [&str; 6] = ["intro", "main", "groove", "break", "build", "outro"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub version: u32,
    pub id: Uuid,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    /// 0 if unknown.
    #[serde(default)]
    pub duration_s: f64,
    /// The entry's own grid (entries with audio); `None`: beats are those of the first device source.
    #[serde(default)]
    pub grid: Option<Grid>,
    #[serde(default)]
    pub sources: Vec<Source>,
    /// `None`: the detected structure (entries with audio, until the first edit).
    #[serde(default)]
    pub sections: Option<Vec<Section>>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// The tagger's kick/snare overrides, in seconds of the file (kept as written).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub lanes: serde_json::Map<String, Value>,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub notes: String,
}

/// Constant-tempo grid of a file: beat 0 (a downbeat) at `beat0_s`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub bpm: f64,
    pub beat0_s: f64,
}

impl Grid {
    pub fn beat_at(&self, seconds: f64) -> f64 {
        (seconds - self.beat0_s) * self.bpm / 60.0
    }
    pub fn time_of(&self, beat: f64) -> f64 {
        self.beat0_s + beat * 60.0 / self.bpm
    }
}

/// A way the track is recognised; entry beat = source beat + `beat_offset`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    File {
        path: String,
        /// `sha256:<hex>` of the file's content; finds a moved file.
        #[serde(default)]
        hash: Option<String>,
        #[serde(default)]
        beat_offset: i64,
    },
    /// Denon Engine OS: the track URI as the player reports it.
    Engine {
        uri: String,
        #[serde(default)]
        beat_offset: i64,
    },
    /// Pioneer over TCNet: the track ID, meaningful only with the media it came from (`None`: not known yet;
    /// matched only through this exact source, i.e. a link made by hand).
    Tcnet {
        #[serde(default)]
        media: Option<String>,
        track_id: u32,
        #[serde(default)]
        beat_offset: i64,
    },
}

impl Source {
    pub fn beat_offset(&self) -> i64 {
        match self {
            Source::File { beat_offset, .. }
            | Source::Engine { beat_offset, .. }
            | Source::Tcnet { beat_offset, .. } => *beat_offset,
        }
    }
    pub fn set_beat_offset(&mut self, v: i64) {
        match self {
            Source::File { beat_offset, .. }
            | Source::Engine { beat_offset, .. }
            | Source::Tcnet { beat_offset, .. } => *beat_offset = v,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// Beats of the entry; `start < end`.
    pub start: f64,
    pub end: f64,
    pub label: String,
    /// Absent: a `break` has no kicks, every other label has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kicks: Option<bool>,
    /// The tagger's kick pattern (`x`/`.` per eighth note), kept to edit it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kick_pattern: Option<String>,
}

impl Section {
    pub fn has_kicks(&self) -> bool {
        self.kicks.unwrap_or(self.label != "break")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub beat: f64,
    #[serde(default)]
    pub label: String,
    /// `#rrggbb`.
    pub colour: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Draft,
    Done,
}

#[derive(Debug, Error, PartialEq)]
pub enum EntryError {
    #[error("unsupported entry version {0} (this app reads version {VERSION})")]
    Version(u32),
    #[error("grid tempo must be above 0 (got {0})")]
    Bpm(f64),
    #[error("section {0}: unknown label {1:?}")]
    Label(usize, String),
    #[error("section {0}: start {1} is not before end {2}")]
    Range(usize, f64, f64),
    #[error("section {0}: kick pattern must be x and . only")]
    Pattern(usize),
    #[error("marker {0}: colour {1:?} is not #rrggbb")]
    Colour(usize, String),
    #[error("{0} is not a finite number")]
    NotFinite(&'static str),
}

impl Entry {
    /// An empty entry (no sources, no annotations).
    pub fn new(id: Uuid) -> Entry {
        Entry {
            version: VERSION,
            id,
            title: String::new(),
            artist: String::new(),
            duration_s: 0.0,
            grid: None,
            sources: Vec::new(),
            sections: None,
            markers: Vec::new(),
            lanes: Default::default(),
            status: Status::Draft,
            notes: String::new(),
        }
    }

    pub fn validate(&self) -> Result<(), EntryError> {
        if self.version != VERSION {
            return Err(EntryError::Version(self.version));
        }
        if !self.duration_s.is_finite() {
            return Err(EntryError::NotFinite("duration_s"));
        }
        if let Some(g) = self.grid {
            if !(g.bpm.is_finite() && g.bpm > 0.0) {
                return Err(EntryError::Bpm(g.bpm));
            }
            if !g.beat0_s.is_finite() {
                return Err(EntryError::NotFinite("grid.beat0_s"));
            }
        }
        for (i, s) in self.sections.iter().flatten().enumerate() {
            if !LABELS.contains(&s.label.as_str()) {
                return Err(EntryError::Label(i, s.label.clone()));
            }
            if !(s.start.is_finite() && s.end.is_finite() && s.start < s.end) {
                return Err(EntryError::Range(i, s.start, s.end));
            }
            if s.kick_pattern
                .as_ref()
                .is_some_and(|p| p.is_empty() || p.chars().any(|c| c != 'x' && c != '.'))
            {
                return Err(EntryError::Pattern(i));
            }
        }
        for (i, m) in self.markers.iter().enumerate() {
            if !m.beat.is_finite() {
                return Err(EntryError::NotFinite("marker beat"));
            }
            if !is_colour(&m.colour) {
                return Err(EntryError::Colour(i, m.colour.clone()));
            }
        }
        Ok(())
    }

    /// Entry beat of a beat counted on `source`'s grid.
    pub fn beat_from(&self, source: &Source, source_beat: f64) -> f64 {
        source_beat + source.beat_offset() as f64
    }
    /// Beat on `source`'s grid of an entry beat.
    pub fn beat_on(&self, source: &Source, entry_beat: f64) -> f64 {
        entry_beat - source.beat_offset() as f64
    }

    /// The `file` source, if the entry has audio.
    pub fn file(&self) -> Option<&Source> {
        self.sources
            .iter()
            .find(|s| matches!(s, Source::File { .. }))
    }
}

fn is_colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        let mut e = Entry::new(Uuid::nil());
        e.title = "Move".into();
        e.grid = Some(Grid {
            bpm: 120.0,
            beat0_s: 0.5,
        });
        e.sources.push(Source::Engine {
            uri: "x".into(),
            beat_offset: -4,
        });
        e.sections = Some(vec![Section {
            start: 0.0,
            end: 64.0,
            label: "break".into(),
            kicks: None,
            kick_pattern: Some("x...x...".into()),
        }]);
        e.markers.push(Marker {
            beat: 12.5,
            label: "vocal".into(),
            colour: "#d0a040".into(),
        });
        e
    }

    #[test]
    fn round_trip_and_validate() {
        let e = entry();
        e.validate().unwrap();
        let j = serde_json::to_string_pretty(&e).unwrap();
        assert!(j.contains("\"kind\": \"engine\""), "{j}");
        assert!(!j.contains("lanes"), "empty lanes are left out");
        let back: Entry = serde_json::from_str(&j).unwrap();
        assert_eq!(back, e);
        assert!(!e.sections.as_ref().unwrap()[0].has_kicks());
    }

    #[test]
    fn minimal_file_reads() {
        let e: Entry =
            serde_json::from_str(r#"{"version":1,"id":"00000000-0000-0000-0000-000000000000"}"#)
                .unwrap();
        assert_eq!(e, Entry::new(Uuid::nil()));
    }

    #[test]
    fn grid_and_offsets() {
        let e = entry();
        let g = e.grid.unwrap();
        assert_eq!(g.beat_at(0.5), 0.0);
        assert_eq!(g.beat_at(2.5), 4.0);
        assert_eq!(g.time_of(-1.0), 0.0);
        let src = &e.sources[0];
        assert_eq!(e.beat_from(src, 10.0), 6.0);
        assert_eq!(e.beat_on(src, 6.0), 10.0);
    }

    #[test]
    fn rejects_bad_values() {
        let mut e = entry();
        e.version = 2;
        assert_eq!(e.validate(), Err(EntryError::Version(2)));
        let mut e = entry();
        e.sections.as_mut().unwrap()[0].label = "drop".into();
        assert!(matches!(e.validate(), Err(EntryError::Label(0, _))));
        let mut e = entry();
        e.sections.as_mut().unwrap()[0].end = 0.0;
        assert!(matches!(e.validate(), Err(EntryError::Range(0, ..))));
        let mut e = entry();
        e.sections.as_mut().unwrap()[0].kick_pattern = Some("x-x".into());
        assert_eq!(e.validate(), Err(EntryError::Pattern(0)));
        let mut e = entry();
        e.markers[0].colour = "red".into();
        assert!(matches!(e.validate(), Err(EntryError::Colour(0, _))));
        let mut e = entry();
        e.grid = Some(Grid {
            bpm: 0.0,
            beat0_s: 0.0,
        });
        assert_eq!(e.validate(), Err(EntryError::Bpm(0.0)));
    }
}
