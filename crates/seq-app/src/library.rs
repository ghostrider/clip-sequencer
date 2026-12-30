//! Track library (SPEC §17): entries in `<data-dir>/library/<id>/` (`entry.json`, the user's work; `detected.json`,
//! the automatic annotation). The model, the tagger import and matching are in `track-lib`; this is storage and the
//! glue to the Decks tab.
//!
//! The library lives in memory behind a mutex; every change bumps a revision that the UI sessions watch. Files are
//! written by one writer task (temp file + rename), never on the engine task; imports (hashing audio) run on the
//! blocking pool.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use deck_link::DeckState;
use serde::Serialize;
use stems_core::waveform::Waveform;
use tokio::sync::{mpsc, watch};
use track_lib::{align, DeckTrack, Detected, Entry, Labels, Match, Section, Source};
use uuid::Uuid;

/// At most this many entries.
pub const MAX_ENTRIES: usize = 5000;

struct Item {
    entry: Entry,
    /// The detected structure in beats (from `detected.json`), shown while `entry.sections` is `None`.
    detected: Option<Vec<Section>>,
    /// Counts the analyses of this run (the Library tab reloads `detected.json` when it changes).
    detected_rev: u32,
}

pub struct Library {
    dir: PathBuf,
    items: Mutex<BTreeMap<Uuid, Item>>,
    changed: watch::Sender<u64>,
    writer: mpsc::UnboundedSender<Write>,
    /// One import or analysis at a time (two imports at once could both find a track new and add it twice;
    /// analyses are heavy).
    importing: Mutex<()>,
}

enum Write {
    Entry(Uuid),
    /// Move the entry's folder to `.trash`.
    Trash(Uuid),
    /// A new `detected.json` (its text) for the entry.
    Detected(Uuid, String),
    /// Answers when everything before it is written.
    Flush(tokio::sync::oneshot::Sender<()>),
}

/// What the UI gets in a `library` message: every entry without its kick/snare overrides (`lanes`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LibraryView {
    pub dir: String,
    pub entries: Vec<EntryView>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EntryView {
    #[serde(flatten)]
    pub entry: Entry,
    /// The detected structure, when the entry has no sections of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_sections: Option<Vec<Section>>,
    /// Bumped by every analysis in this run.
    pub detected_rev: u32,
}

/// Which entry a deck plays (in the `decks` message).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DeckMatch {
    pub entry: Uuid,
    /// `source`, `file_name` or `names`.
    pub by: &'static str,
    /// Entry beat = the deck's beat + this.
    pub beat_offset: i64,
}

/// `/api/library/align`: an entry compared with a deck's track (`track_lib::align`).
#[derive(Debug, Clone, Serialize)]
pub struct AlignView {
    /// Score at least `track_lib::align::SAME_TRACK`: the same recording.
    pub same: bool,
    /// The entry's time = the deck track's time + this.
    pub offset_s: f64,
    pub score: f64,
    pub margin: f64,
    /// The deck source's beat offset that puts the entry's grid on the deck's (None without an entry grid).
    pub beat_offset: Option<i64>,
    /// How far the grids are apart beyond whole beats (−0.5..0.5).
    pub beat_phase: Option<f64>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum LibraryError {
    #[error("there is no library entry {0}")]
    NotFound(Uuid),
    #[error("library entry: {0}")]
    Invalid(String),
    #[error("the library is full ({MAX_ENTRIES} entries)")]
    Full,
    #[error("deck {0} has no track that can be linked")]
    NoDeckTrack(u8),
}

/// What an import did.
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct ImportReport {
    pub imported: Vec<String>,
    /// Already in the library (same audio hash).
    pub skipped: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl Library {
    /// Opens the library in `<data_dir>/library` (created if missing) and loads every entry.
    pub fn open(data_dir: &Path) -> Arc<Library> {
        let dir = std::path::absolute(data_dir.join("library"))
            .unwrap_or_else(|_| data_dir.join("library"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("library folder {}: {e}", dir.display());
        }
        let items = load_all(&dir);
        log::info!("track library {}: {} entries", dir.display(), items.len());
        let (writer, rx) = mpsc::unbounded_channel();
        let lib = Arc::new(Library {
            dir,
            items: Mutex::new(items),
            changed: watch::channel(0).0,
            writer,
            importing: Mutex::new(()),
        });
        tokio::spawn(writer_task(Arc::downgrade(&lib), rx));
        lib
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Bumped on every change.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    fn bump(&self) {
        self.changed.send_modify(|r| *r += 1);
    }

    pub fn view(&self) -> LibraryView {
        let items = self.items.lock().unwrap();
        let mut entries: Vec<EntryView> = items
            .values()
            .map(|it| {
                let mut entry = it.entry.clone();
                entry.lanes.clear();
                EntryView {
                    detected_sections: entry
                        .sections
                        .is_none()
                        .then(|| it.detected.clone())
                        .flatten(),
                    detected_rev: it.detected_rev,
                    entry,
                }
            })
            .collect();
        entries.sort_by_cached_key(|e| {
            (
                track_lib::normalise(&e.entry.artist),
                track_lib::normalise(&e.entry.title),
            )
        });
        LibraryView {
            dir: self.dir.display().to_string(),
            entries,
        }
    }

    pub fn get(&self, id: Uuid) -> Option<Entry> {
        self.items
            .lock()
            .unwrap()
            .get(&id)
            .map(|it| it.entry.clone())
    }

    /// Adds or replaces an entry from a UI: the UIs don't get the kick/snare overrides (`library` leaves them out),
    /// so an entry without `lanes` keeps the stored ones.
    pub fn save_from_ui(&self, mut entry: Entry) -> Result<(), LibraryError> {
        if entry.lanes.is_empty() {
            if let Some(old) = self.get(entry.id) {
                entry.lanes = old.lanes;
            }
        }
        self.save(entry)
    }

    /// Adds or replaces an entry (validated first).
    pub fn save(&self, entry: Entry) -> Result<(), LibraryError> {
        entry
            .validate()
            .map_err(|e| LibraryError::Invalid(e.to_string()))?;
        let id = entry.id;
        {
            let mut items = self.items.lock().unwrap();
            if !items.contains_key(&id) && items.len() >= MAX_ENTRIES {
                return Err(LibraryError::Full);
            }
            let (detected, detected_rev) = items
                .remove(&id)
                .map(|it| (it.detected, it.detected_rev))
                .unwrap_or_default();
            items.insert(
                id,
                Item {
                    entry,
                    detected,
                    detected_rev,
                },
            );
        }
        let _ = self.writer.send(Write::Entry(id));
        self.bump();
        Ok(())
    }

    /// Removes an entry; its folder goes to `library/.trash/` (not deleted).
    pub fn delete(&self, id: Uuid) -> Result<(), LibraryError> {
        if self.items.lock().unwrap().remove(&id).is_none() {
            return Err(LibraryError::NotFound(id));
        }
        let _ = self.writer.send(Write::Trash(id));
        self.bump();
        Ok(())
    }

    /// Changes an entry in place (validated; nothing changes on an error).
    fn edit(&self, id: Uuid, f: impl FnOnce(&mut Entry)) -> Result<(), LibraryError> {
        let mut e = self.get(id).ok_or(LibraryError::NotFound(id))?;
        f(&mut e);
        self.save(e)
    }

    /// Links the track on a deck to an entry: the deck's source is added (or its offset kept if already there).
    pub fn link(&self, id: Uuid, deck: &DeckState) -> Result<(), LibraryError> {
        let src = deck_source(deck).ok_or(LibraryError::NoDeckTrack(deck.deck))?;
        self.edit(id, |e| {
            if !e.sources.iter().any(|s| same_key(s, &src)) {
                e.sources.push(src);
            }
        })
    }

    /// Undoes a link: removes the deck's source from the entry.
    pub fn unlink(&self, id: Uuid, deck: &DeckState) -> Result<(), LibraryError> {
        let src = deck_source(deck).ok_or(LibraryError::NoDeckTrack(deck.deck))?;
        self.edit(id, |e| e.sources.retain(|s| !same_key(s, &src)))
    }

    /// Sets the beat offset of the deck's track in its matched entry. A match by file name or names gets the deck's
    /// source added, so the match is remembered.
    pub fn set_offset(&self, deck: &DeckState, offset: i64) -> Result<(), LibraryError> {
        let src = deck_source(deck).ok_or(LibraryError::NoDeckTrack(deck.deck))?;
        let (id, _) = self
            .find(deck)
            .ok_or(LibraryError::NoDeckTrack(deck.deck))?;
        self.edit(id, |e| {
            match e.sources.iter_mut().find(|s| same_key(s, &src)) {
                Some(s) => s.set_beat_offset(offset),
                None => {
                    let mut s = src;
                    s.set_beat_offset(offset);
                    e.sources.push(s);
                }
            }
        })
    }

    /// The entry a deck plays, and how it was found.
    fn find(&self, deck: &DeckState) -> Option<(Uuid, DeckMatch)> {
        if !deck.loaded {
            return None;
        }
        let t = deck_track(deck);
        let items = self.items.lock().unwrap();
        // In id order: stable, so a tie always picks the same entry.
        let (e, m) = track_lib::find(items.values().map(|it| &it.entry), &t)?;
        let by = match m {
            Match::Source => "source",
            Match::FileName => "file_name",
            Match::Names => "names",
        };
        let beat_offset = t
            .source
            .as_ref()
            .and_then(|src| e.sources.iter().find(|s| same_key(s, src)))
            .map(Source::beat_offset)
            .unwrap_or(0);
        Some((
            e.id,
            DeckMatch {
                entry: e.id,
                by,
                beat_offset,
            },
        ))
    }

    /// Matches for every deck that plays a library track.
    pub fn matches(&self, decks: &BTreeMap<u8, DeckState>) -> BTreeMap<u8, DeckMatch> {
        decks
            .values()
            .filter_map(|d| self.find(d).map(|(_, m)| (d.deck, m)))
            .collect()
    }

    /// Imports the stem tagger's folder (`<name>.wav` with `<name>.labels.json` / `<name>.detected.json`): one entry
    /// per WAV that has at least a `detected.json`. Tracks whose audio is already in the library are skipped.
    /// Blocking (hashes the audio): call it on the blocking pool.
    pub fn import_tagger(&self, folder: &Path) -> std::io::Result<ImportReport> {
        let _one = self.importing.lock().unwrap_or_else(|e| e.into_inner());
        let mut report = ImportReport::default();
        let mut wavs: Vec<PathBuf> = std::fs::read_dir(folder)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
            .collect();
        wavs.sort();
        for wav in wavs {
            let stem = wav
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            match self.import_one(&wav, &stem) {
                Ok(true) => report.imported.push(stem),
                Ok(false) => report.skipped.push(stem),
                Err(e) => report.failed.push((stem, e)),
            }
        }
        log::info!(
            "library import from {}: {} imported, {} already there, {} failed",
            folder.display(),
            report.imported.len(),
            report.skipped.len(),
            report.failed.len()
        );
        Ok(report)
    }

    /// Ok(false): already in the library.
    fn import_one(&self, wav: &Path, stem: &str) -> Result<bool, String> {
        let det_path = wav.with_file_name(format!("{stem}.detected.json"));
        let lab_path = wav.with_file_name(format!("{stem}.labels.json"));
        let det_text = std::fs::read_to_string(&det_path)
            .map_err(|_| "no detected.json (run the tune example first)".to_owned())?;
        let detected: Detected =
            serde_json::from_str(&det_text).map_err(|e| format!("detected.json: {e}"))?;
        let labels: Option<Labels> = match std::fs::read_to_string(&lab_path) {
            Ok(t) => Some(serde_json::from_str(&t).map_err(|e| format!("labels.json: {e}"))?),
            Err(_) => None,
        };
        let hash = format!(
            "sha256:{}",
            crate::update::sha256_file(wav).map_err(|e| format!("audio: {e}"))?
        );
        let known = self.items.lock().unwrap().values().any(|it| {
            it.entry
                .sources
                .iter()
                .any(|s| matches!(s, Source::File { hash: Some(h), .. } if *h == hash))
        });
        if known {
            return Ok(false);
        }
        let path = std::path::absolute(wav)
            .unwrap_or_else(|_| wav.to_owned())
            .to_string_lossy()
            .replace('\\', "/");
        let entry = track_lib::from_tagger(
            Uuid::new_v4(),
            &path,
            stem,
            Some(hash),
            labels.as_ref(),
            Some(&detected),
        )
        .map_err(|e| e.to_string())?;
        let id = entry.id;
        let folder = self.dir.join(id.to_string());
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        crate::luts::write_atomic(&folder.join("detected.json"), &det_text)
            .map_err(|e| e.to_string())?;
        let grid = entry.grid.expect("imported entries have a grid");
        {
            let mut items = self.items.lock().unwrap();
            if items.len() >= MAX_ENTRIES {
                return Err(LibraryError::Full.to_string());
            }
            items.insert(
                id,
                Item {
                    entry,
                    detected: Some(detected.sections(grid)),
                    detected_rev: 0,
                },
            );
        }
        let _ = self.writer.send(Write::Entry(id));
        self.bump();
        self.make_waveform(id);
        Ok(true)
    }

    /// The entry's audio file (its first `file` source), if it has one.
    pub fn audio_path(&self, id: Uuid) -> Option<PathBuf> {
        self.get(id)?.sources.iter().find_map(|s| match s {
            Source::File { path, .. } => Some(PathBuf::from(path)),
            _ => None,
        })
    }

    /// Where an entry's `detected.json` is (it may not exist).
    pub fn detected_path(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.to_string()).join("detected.json")
    }

    /// Where an entry's `waveform.bin` is (it may not exist).
    pub fn waveform_path(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.to_string()).join("waveform.bin")
    }

    /// The entry's `waveform.bin` (`stems_core::waveform`): read, or made from its WAV and stored when missing
    /// (entries imported before it existed get it on first use). Blocking.
    pub fn waveform(&self, id: Uuid) -> Result<Vec<u8>, String> {
        let path = self.waveform_path(id);
        if let Ok(b) = std::fs::read(&path) {
            if Waveform::from_bytes(&b).is_ok() {
                return Ok(b);
            }
        }
        let wav = self.audio_path(id).ok_or("the entry has no audio file")?;
        let (mono, sr) = read_mono(&wav)?;
        let bytes = Waveform::compute(&mono, sr).to_bytes();
        if self.get(id).is_some() {
            // Not when the entry was deleted meanwhile (a folder without entry.json).
            std::fs::create_dir_all(self.dir.join(id.to_string()))
                .and_then(|_| crate::luts::write_atomic(&path, &bytes))
                .map_err(|e| format!("waveform.bin: {e}"))?;
        }
        Ok(bytes)
    }

    fn make_waveform(&self, id: Uuid) {
        if let Err(e) = self.waveform(id) {
            log::warn!("library entry {id}: no waveform: {e}");
        }
    }

    /// Compares a deck's track (the player's overview) with the entry's waveform: are they the same recording, how
    /// far apart in time, and which beat offset puts the entry's grid on the deck's. Blocking.
    pub fn align(&self, id: Uuid, track: &deck_link::TrackInfo) -> Result<AlignView, String> {
        let entry = self.get(id).ok_or("no such entry")?;
        let ov = track
            .overview
            .as_ref()
            .ok_or("the player has no waveform of this track")?;
        let bytes = self.waveform(id)?;
        let own = Waveform::from_bytes(&bytes).map_err(|e| e.to_string())?;
        let a = align::align(
            align::DeviceWave {
                values: &ov.values,
                bands: ov.bands.len().max(1),
                seconds_per_point: ov.seconds_per_point,
            },
            align::OwnWave {
                frames: &own.frames,
                step_s: own.step_s as f64,
            },
        )
        .ok_or("the waveforms are too short to compare")?;
        let markers: Vec<(f64, f64)> = track
            .grid
            .iter()
            .flat_map(|g| g.markers.iter().map(|m| (m.seconds, m.beat as f64)))
            .collect();
        let beats = entry
            .grid
            .and_then(|g| align::beat_offset(&markers, track.length_s, g, a.offset_s));
        Ok(AlignView {
            same: a.score >= align::SAME_TRACK,
            offset_s: a.offset_s,
            score: (a.score * 1000.0).round() / 1000.0,
            margin: (a.margin * 1000.0).round() / 1000.0,
            beat_offset: beats.map(|b| b.0),
            beat_phase: beats.map(|b| (b.1 * 1000.0).round() / 1000.0),
        })
    }

    /// Adds a WAV file as a new entry (names from the file name, no grid until it is analysed). A file whose audio is
    /// already in the library gives that entry. Blocking (hashes the audio).
    pub fn add_file(&self, wav: &Path) -> Result<(Uuid, bool), String> {
        let _one = self.importing.lock().unwrap_or_else(|e| e.into_inner());
        if !wav
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wav"))
        {
            return Err("only WAV files can be added".into());
        }
        let reader = hound::WavReader::open(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
        let spec = reader.spec();
        let duration_s = reader.duration() as f64 / spec.sample_rate as f64;
        drop(reader);
        let hash = format!(
            "sha256:{}",
            crate::update::sha256_file(wav).map_err(|e| format!("audio: {e}"))?
        );
        let known = self.items.lock().unwrap().values().find_map(|it| {
            it.entry
                .sources
                .iter()
                .any(|s| matches!(s, Source::File { hash: Some(h), .. } if *h == hash))
                .then_some(it.entry.id)
        });
        if let Some(id) = known {
            return Ok((id, false));
        }
        let stem = wav
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (artist, title) = track_lib::names_from_file(&stem);
        let mut e = Entry::new(Uuid::new_v4());
        e.title = title;
        e.artist = artist;
        e.duration_s = duration_s;
        e.sources.push(Source::File {
            path: std::path::absolute(wav)
                .unwrap_or_else(|_| wav.to_owned())
                .to_string_lossy()
                .replace('\\', "/"),
            hash: Some(hash),
            beat_offset: 0,
        });
        let id = e.id;
        self.save(e).map_err(|e| e.to_string())?;
        self.make_waveform(id);
        Ok((id, true))
    }

    /// Auto annotation (`stems-core::detect`) of an entry's WAV at `bpm` (default: the entry's grid): writes
    /// `detected.json`. The grid becomes the detected one when the entry has none or `bpm` changes it; sections and
    /// markers keep their times then (their beats are converted). Blocking (reads and analyses the audio).
    pub fn analyse(&self, id: Uuid, bpm: Option<f64>) -> Result<String, String> {
        // One heavy job at a time (imports and analyses).
        let _one = self.importing.lock().unwrap_or_else(|e| e.into_inner());
        let wav = self
            .audio_path(id)
            .ok_or("the entry has no audio file to analyse")?;
        let old = self
            .get(id)
            .ok_or_else(|| LibraryError::NotFound(id).to_string())?;
        let bpm = bpm
            .or(old.grid.map(|g| g.bpm))
            .ok_or("set the BPM first (the analysis needs the tempo)")?;
        if !(bpm.is_finite() && (40.0..=250.0).contains(&bpm)) {
            return Err(format!("BPM {bpm} is out of range (40–250)"));
        }
        let (mono, sr) = read_mono(&wav)?;
        let det =
            stems_core::detect::detect(&mono, sr, bpm).map_err(|e| format!("analysis: {e}"))?;
        let text = det.to_json();
        let parsed: Detected =
            serde_json::from_str(&text).map_err(|e| format!("detected.json: {e}"))?;
        let length_s = mono.len() as f64 / sr as f64;
        drop(mono);
        let summary = det
            .structure
            .iter()
            .map(|s| format!("{} {}", s.label, s.bars))
            .collect::<Vec<_>>()
            .join(" | ");
        {
            // Applied to the entry as it is now (the UI may have changed it while the audio was analysed).
            let mut items = self.items.lock().unwrap();
            let Some(it) = items.get_mut(&id) else {
                return Err(LibraryError::NotFound(id).to_string());
            };
            let mut e = it.entry.clone();
            if e.grid.is_none_or(|g| (g.bpm - bpm).abs() > 1e-6) {
                let new = parsed.grid();
                if let Some(g) = e.grid {
                    let conv = |b: f64| new.beat_at(g.time_of(b));
                    for s in e.sections.iter_mut().flatten() {
                        s.start = conv(s.start);
                        s.end = conv(s.end);
                    }
                    for m in &mut e.markers {
                        m.beat = conv(m.beat);
                    }
                }
                e.grid = Some(new);
            }
            if e.duration_s <= 0.0 {
                e.duration_s = length_s;
            }
            e.validate().map_err(|e| e.to_string())?;
            let grid = e.grid.expect("set above");
            it.entry = e;
            it.detected = Some(parsed.sections(grid));
            it.detected_rev += 1;
        }
        let _ = self.writer.send(Write::Detected(id, text));
        let _ = self.writer.send(Write::Entry(id));
        self.bump();
        Ok(summary)
    }

    /// Waits until every change so far is on disk.
    pub async fn flush(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.writer.send(Write::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }
}

/// A WAV file's samples mixed to mono, and its sample rate.
fn read_mono(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
        }
    }
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let mono = samples
        .chunks(ch)
        .map(|c| c.iter().sum::<f32>() / ch as f32)
        .collect();
    Ok((mono, spec.sample_rate))
}

/// The source a deck's track would be in an entry. StageLinQ track keys are the Engine URI. TCNet track IDs are
/// only meaningful with their media, which isn't known yet (`docs/tcnet-notes.md` point 8), so TCNet tracks have
/// no source and match by title, artist and length only; Pro DJ Link direct tracks (`pdl:` keys) too.
fn deck_source(d: &DeckState) -> Option<Source> {
    let key = d.track_key.as_ref()?;
    if key.starts_with("tcnet:") || key.starts_with("pdl:") {
        return None;
    }
    Some(Source::Engine {
        uri: key.clone(),
        beat_offset: 0,
    })
}

fn deck_track(d: &DeckState) -> DeckTrack {
    DeckTrack {
        source: deck_source(d),
        title: d.title.clone(),
        artist: d.artist.clone(),
        length_s: d.length_s,
    }
}

/// Same key, whatever the offsets.
fn same_key(a: &Source, b: &Source) -> bool {
    let mut a = a.clone();
    a.set_beat_offset(b.beat_offset());
    a == *b
}

fn load_all(dir: &Path) -> BTreeMap<Uuid, Item> {
    let mut out = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for d in rd.flatten() {
        let folder = d.path();
        let Some(id) = folder
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| Uuid::parse_str(n).ok())
        else {
            continue; // .trash and anything else
        };
        let path = folder.join("entry.json");
        let entry = match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Entry>(&t).map_err(|e| e.to_string()))
            .and_then(|e| e.validate().map(|_| e).map_err(|e| e.to_string()))
        {
            Ok(e) if e.id == id => e,
            Ok(_) => {
                log::warn!("{}: id differs from its folder (skipped)", path.display());
                continue;
            }
            Err(e) => {
                log::warn!("{}: {e} (skipped)", path.display());
                continue;
            }
        };
        let detected = entry.grid.and_then(|g| {
            let t = std::fs::read_to_string(folder.join("detected.json")).ok()?;
            match serde_json::from_str::<Detected>(&t) {
                Ok(d) => Some(d.sections(g)),
                Err(e) => {
                    log::warn!("{}: detected.json: {e}", folder.display());
                    None
                }
            }
        });
        out.insert(
            id,
            Item {
                entry,
                detected,
                detected_rev: 0,
            },
        );
    }
    out
}

async fn writer_task(lib: std::sync::Weak<Library>, mut rx: mpsc::UnboundedReceiver<Write>) {
    while let Some(w) = rx.recv().await {
        let Some(lib) = lib.upgrade() else { return };
        match w {
            Write::Flush(done) => {
                let _ = done.send(());
            }
            Write::Entry(id) => {
                let Some(text) = lib
                    .items
                    .lock()
                    .unwrap()
                    .get(&id)
                    .and_then(|it| serde_json::to_string_pretty(&it.entry).ok())
                else {
                    continue; // deleted since
                };
                let folder = lib.dir.join(id.to_string());
                let r = tokio::task::spawn_blocking(move || {
                    std::fs::create_dir_all(&folder)?;
                    crate::luts::write_atomic(&folder.join("entry.json"), &text)
                })
                .await;
                if let Ok(Err(e)) = r {
                    log::error!("library entry {id}: could not save: {e}");
                }
            }
            Write::Detected(id, text) => {
                let folder = lib.dir.join(id.to_string());
                let r = tokio::task::spawn_blocking(move || {
                    std::fs::create_dir_all(&folder)?;
                    crate::luts::write_atomic(&folder.join("detected.json"), &text)
                })
                .await;
                if let Ok(Err(e)) = r {
                    log::error!("library entry {id}: could not save detected.json: {e}");
                }
            }
            Write::Trash(id) => {
                let dir = lib.dir.clone();
                let r = tokio::task::spawn_blocking(move || {
                    let from = dir.join(id.to_string());
                    if !from.exists() {
                        return Ok(());
                    }
                    let trash = dir.join(".trash");
                    std::fs::create_dir_all(&trash)?;
                    let to = trash.join(id.to_string());
                    if to.exists() {
                        std::fs::remove_dir_all(&to)?;
                    }
                    std::fs::rename(from, to)
                })
                .await;
                if let Ok(Err(e)) = r {
                    log::error!("library entry {id}: could not move to the trash: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(key: &str, title: &str) -> DeckState {
        DeckState {
            deck: 1,
            loaded: true,
            playing: true,
            track_key: Some(key.into()),
            title: title.into(),
            artist: "A".into(),
            length_s: 100.0,
            bpm: 120.0,
        }
    }

    fn entry(title: &str) -> Entry {
        let mut e = Entry::new(Uuid::new_v4());
        e.title = title.into();
        e.artist = "A".into();
        e.duration_s = 100.4;
        e
    }

    fn write_tagger_folder(dir: &Path) {
        std::fs::write(dir.join("Five Seven - Move.wav"), b"RIFF fake audio").unwrap();
        std::fs::write(
            dir.join("Five Seven - Move.detected.json"),
            r#"{"version":1,"bpm":120,"beat_s":0.5,"structure":[{"start_s":0.5,"end_s":16.5,"bars":8,"label":"intro"}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("No Detection.wav"), b"RIFF other").unwrap();
    }

    #[tokio::test]
    async fn save_reload_delete() {
        let data = tempfile::tempdir().unwrap();
        let lib = Library::open(data.path());
        let e = entry("Move");
        lib.save(e.clone()).unwrap();
        let mut bad = entry("x");
        bad.version = 9;
        assert!(matches!(lib.save(bad), Err(LibraryError::Invalid(_))));
        lib.flush().await;
        let folder = data.path().join("library").join(e.id.to_string());
        assert!(folder.join("entry.json").exists());

        let again = Library::open(data.path());
        assert_eq!(again.get(e.id), Some(e.clone()));
        again.delete(e.id).unwrap();
        again.flush().await;
        assert!(!folder.exists());
        assert!(data
            .path()
            .join("library/.trash")
            .join(e.id.to_string())
            .join("entry.json")
            .exists());
        assert_eq!(Library::open(data.path()).view().entries.len(), 0);
    }

    #[tokio::test]
    async fn import_link_and_offset() {
        let data = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        write_tagger_folder(music.path());
        let lib = Library::open(data.path());
        let lib2 = lib.clone();
        let dir = music.path().to_owned();
        let r = tokio::task::spawn_blocking(move || lib2.import_tagger(&dir))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r.imported, vec!["Five Seven - Move"]);
        assert_eq!(r.failed.len(), 1, "{r:?}");
        let again = lib.import_tagger(music.path()).unwrap();
        assert_eq!(again.skipped, vec!["Five Seven - Move"]);

        let v = lib.view();
        assert_eq!(v.entries.len(), 1);
        let ev = &v.entries[0];
        assert_eq!(ev.entry.title, "Move");
        assert_eq!(ev.detected_sections.as_ref().unwrap()[0].end, 32.0);
        let id = ev.entry.id;
        lib.flush().await;
        assert!(data
            .path()
            .join("library")
            .join(id.to_string())
            .join("detected.json")
            .exists());

        // A Beatport stream on the deck: no match until linked; then by source, and the offset sticks.
        let d = deck("streaming://Beatport%20LINK/Track/1", "Move (Original Mix)");
        let decks = BTreeMap::from([(1, d.clone())]);
        assert!(lib.matches(&decks).is_empty());
        assert!(matches!(
            lib.set_offset(&d, 1),
            Err(LibraryError::NoDeckTrack(1))
        ));
        lib.link(id, &d).unwrap();
        lib.set_offset(&d, -1).unwrap();
        let m = lib.matches(&decks);
        assert_eq!(
            m.get(&1),
            Some(&DeckMatch {
                entry: id,
                by: "source",
                beat_offset: -1
            })
        );
        assert_eq!(lib.get(id).unwrap().sources.len(), 2, "linked once");

        // A save from a UI (no lanes in it) keeps the lanes; unlink removes only the deck's source.
        let mut e = lib.get(id).unwrap();
        e.lanes.insert(
            "kick".into(),
            serde_json::json!({"base": "reference_kicks"}),
        );
        lib.save(e.clone()).unwrap();
        let mut from_ui = e.clone();
        from_ui.lanes.clear();
        from_ui.notes = "checked".into();
        lib.save_from_ui(from_ui).unwrap();
        assert_eq!(lib.get(id).unwrap().lanes, e.lanes);
        lib.unlink(id, &d).unwrap();
        let after = lib.get(id).unwrap();
        assert_eq!(after.sources.len(), 1);
        assert_eq!(after.lanes, e.lanes);
        assert!(lib.matches(&decks).is_empty());
    }

    #[tokio::test]
    async fn names_match_gets_remembered_by_offset() {
        let data = tempfile::tempdir().unwrap();
        let lib = Library::open(data.path());
        let e = entry("Move");
        lib.save(e.clone()).unwrap();
        let d = deck("streaming://x/1", "move");
        let decks = BTreeMap::from([(1, d.clone())]);
        assert_eq!(lib.matches(&decks)[&1].by, "names");
        lib.set_offset(&d, 2).unwrap();
        assert_eq!(lib.matches(&decks)[&1].by, "source");
        assert_eq!(lib.matches(&decks)[&1].beat_offset, 2);
        // TCNet tracks have no source: names only, and they can't be linked.
        let tc = deck("tcnet:1.2.3.4:5:1:77", "Move");
        assert!(matches!(
            lib.link(e.id, &tc),
            Err(LibraryError::NoDeckTrack(1))
        ));
    }
    /// 12 s of 60 Hz kick-like bursts at 120 BPM (beat 0 at 0.25 s), 16-bit mono.
    fn write_kick_wav(path: &Path) {
        let sr = 22050u32;
        let mut w = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 1,
                sample_rate: sr,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        let mut x = vec![0f32; sr as usize * 12];
        let mut t = 0.25;
        while t < 11.5 {
            let s0 = (t * sr as f64) as usize;
            for k in 0..(0.06 * sr as f64) as usize {
                let a = (-(k as f32) / (0.015 * sr as f32)).exp();
                x[s0 + k] += 0.8 * a * (std::f32::consts::TAU * 60.0 * k as f32 / sr as f32).sin();
            }
            t += 0.5;
        }
        for v in x {
            w.write_sample((v * 32000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }

    #[tokio::test]
    async fn add_file_and_analyse() {
        let data = tempfile::tempdir().unwrap();
        let lib = Library::open(data.path());
        let wav = data.path().join("Five Seven - Move.wav");
        write_kick_wav(&wav);
        let (id, new) = lib.add_file(&wav).unwrap();
        assert!(new);
        assert_eq!(
            lib.add_file(&wav).unwrap(),
            (id, false),
            "same audio: same entry"
        );
        let e = lib.get(id).unwrap();
        assert_eq!(
            (e.artist.as_str(), e.title.as_str(), e.grid),
            ("Five Seven", "Move", None)
        );
        assert!((e.duration_s - 12.0).abs() < 0.01);
        // The waveform is made with the entry: 12 s in frames of 221 samples (~10 ms).
        let w = Waveform::from_bytes(&std::fs::read(lib.waveform_path(id)).unwrap()).unwrap();
        assert_eq!(w.frames.len(), (12.0 * 22050.0 / 221.0_f64).ceil() as usize);
        assert!((w.duration_s() - 12.0).abs() < 0.011);
        assert!(
            w.frames.iter().any(|f| f[0] > 100),
            "the kicks are in the bass"
        );
        assert_eq!(lib.waveform(id).unwrap(), w.to_bytes());
        assert!(
            lib.analyse(id, None).unwrap_err().contains("BPM"),
            "no grid, no tempo: refused"
        );

        // A marker at 4.25 s; analysing at 120 BPM sets the grid and keeps the marker's time.
        let mut e = lib.get(id).unwrap();
        e.grid = Some(track_lib::Grid {
            bpm: 60.0,
            beat0_s: 0.25,
        });
        e.markers.push(track_lib::Marker {
            beat: 4.0,
            label: "x".into(),
            colour: "#ffffff".into(),
        });
        lib.save(e).unwrap();
        lib.analyse(id, Some(120.0)).unwrap();
        let e = lib.get(id).unwrap();
        let g = e.grid.unwrap();
        assert_eq!(g.bpm, 120.0);
        assert!(
            (g.time_of(e.markers[0].beat) - 4.25).abs() < 1e-9,
            "marker time kept"
        );
        assert!(lib.view().entries[0].detected_sections.is_some());
        lib.flush().await;
        let det = std::fs::read_to_string(lib.detected_path(id)).unwrap();
        assert!(
            det.starts_with("{\n  \"version\": 1,\n  \"bpm\": 120,"),
            "{det}"
        );
        assert!(lib
            .audio_path(id)
            .unwrap()
            .ends_with("Five Seven - Move.wav"));
    }
}
