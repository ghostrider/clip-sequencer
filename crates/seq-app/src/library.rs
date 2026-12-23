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
use tokio::sync::{mpsc, watch};
use track_lib::{DeckTrack, Detected, Entry, Labels, Match, Section, Source};
use uuid::Uuid;

/// At most this many entries.
pub const MAX_ENTRIES: usize = 5000;

struct Item {
    entry: Entry,
    /// The detected structure in beats (from `detected.json`), shown while `entry.sections` is `None`.
    detected: Option<Vec<Section>>,
}

pub struct Library {
    dir: PathBuf,
    items: Mutex<BTreeMap<Uuid, Item>>,
    changed: watch::Sender<u64>,
    writer: mpsc::UnboundedSender<Write>,
    /// One import at a time (two at once could both find a track new and add it twice).
    importing: Mutex<()>,
}

enum Write {
    Entry(Uuid),
    /// Move the entry's folder to `.trash`.
    Trash(Uuid),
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
            let detected = items.remove(&id).and_then(|it| it.detected);
            items.insert(id, Item { entry, detected });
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
                },
            );
        }
        let _ = self.writer.send(Write::Entry(id));
        self.bump();
        Ok(true)
    }

    /// Waits until every change so far is on disk.
    pub async fn flush(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.writer.send(Write::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }
}

/// The source a deck's track would be in an entry. StageLinQ track keys are the Engine URI. TCNet track IDs are
/// only meaningful with their media, which isn't known yet (`docs/tcnet-notes.md` point 8), so TCNet tracks have
/// no source and match by title, artist and length only.
fn deck_source(d: &DeckState) -> Option<Source> {
    let key = d.track_key.as_ref()?;
    if key.starts_with("tcnet:") {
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
        out.insert(id, Item { entry, detected });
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
}
