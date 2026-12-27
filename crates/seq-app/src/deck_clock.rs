//! Feeds the clock from the DJ decks (SPEC §18): each playing deck's beat, its bar shift, how audible it is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use beat_clock::{BeatClock, Observation};
use deck_link::{DeckHub, DeckState, TrackInfo};
use tokio::sync::{mpsc, watch};

use crate::library::{DeckMatch, Library};

/// Bar shifts of deck tracks that are not in the library, by track key (`<data-dir>/deck-shifts.json`). For library
/// tracks the entry's beat offset says it.
pub struct DeckShifts {
    path: PathBuf,
    all: Mutex<BTreeMap<String, i64>>,
    changed: watch::Sender<()>,
}

/// Four beats are no shift: −1..=2.
fn normal(shift: i64) -> i64 {
    match shift.rem_euclid(4) {
        3 => -1,
        s => s,
    }
}

impl DeckShifts {
    pub fn open(data_dir: &Path) -> Arc<Self> {
        let path = data_dir.join("deck-shifts.json");
        let all = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                log::warn!("{}: {e}; no bar shifts", path.display());
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Arc::new(Self {
            path,
            all: Mutex::new(all),
            changed: watch::channel(()).0,
        })
    }
    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }
    fn change(&self, f: impl FnOnce(&mut BTreeMap<String, i64>)) -> std::io::Result<()> {
        let mut all = self.all.lock().unwrap();
        f(&mut all);
        all.retain(|_, s| *s != 0);
        self.changed.send_replace(());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&*all)?)?;
        std::fs::rename(tmp, &self.path)
    }
    /// Blocking (file IO), like [`DeckShifts::import`].
    pub fn set(&self, key: &str, shift: i64) -> std::io::Result<()> {
        self.change(|all| {
            all.insert(key.to_owned(), normal(shift));
        })
    }
    /// Takes over shifts from elsewhere; what is known here stays.
    pub fn import(&self, old: BTreeMap<String, i64>) -> std::io::Result<()> {
        self.change(|all| {
            for (k, s) in old {
                all.entry(k).or_insert(normal(s));
            }
        })
    }
    /// The bar shift of every deck's track.
    pub fn of(
        &self,
        decks: &BTreeMap<u8, DeckState>,
        matches: &BTreeMap<u8, DeckMatch>,
    ) -> BTreeMap<u8, i64> {
        let all = self.all.lock().unwrap();
        decks
            .values()
            .filter_map(|d| {
                let s = match matches.get(&d.deck) {
                    Some(m) => -m.beat_offset,
                    None => *all.get(d.track_key.as_ref()?)?,
                };
                Some((d.deck, s))
            })
            .collect()
    }
}

/// A track without a grid is asked for again after this long.
const RETRY: Duration = Duration::from_secs(10);

/// The analysis of the track on a deck, for devices that don't send the beat itself (TCNet).
struct Track {
    key: String,
    asked: Instant,
    info: Option<Arc<TrackInfo>>,
}

/// Runs as long as the app.
pub async fn follow(
    hub: Arc<DeckHub>,
    library: Arc<Library>,
    shifts: Arc<DeckShifts>,
    beat: Arc<BeatClock>,
) {
    let (mut decks, mut positions, mut mixer) = (hub.decks(), hub.positions(), hub.mixer());
    let (mut lib_changed, mut shift_changed) = (library.subscribe(), shifts.subscribe());
    let (track_tx, mut track_rx) =
        mpsc::unbounded_channel::<(u8, String, Option<Arc<TrackInfo>>)>();
    let mut tracks: BTreeMap<u8, Track> = BTreeMap::new();
    let mut states: BTreeMap<u8, DeckState> = BTreeMap::new();
    let mut shift: BTreeMap<u8, i64> = BTreeMap::new();
    let mut seen: BTreeMap<u8, Instant> = BTreeMap::new();
    let mut first = true;
    loop {
        let refresh = if std::mem::take(&mut first) {
            true
        } else {
            tokio::select! {
                r = positions.changed() => { if r.is_err() { return } false }
                r = decks.changed() => { if r.is_err() { return } true }
                r = lib_changed.changed() => { if r.is_err() { return } true }
                r = shift_changed.changed() => { if r.is_err() { return } true }
                r = mixer.changed() => {
                    if r.is_err() { return }
                    let m = mixer.borrow_and_update().clone();
                    let levels = (1..=8).filter_map(|d| Some((d, m.level(d)?))).collect();
                    beat.mixer(levels, m.master);
                    continue;
                }
                Some((d, key, info)) = track_rx.recv() => {
                    if let Some(t) = tracks.get_mut(&d).filter(|t| t.key == key) {
                        t.info = info;
                    }
                    continue;
                }
            }
        };
        if refresh {
            lib_changed.borrow_and_update();
            shift_changed.borrow_and_update();
            let now = decks.borrow_and_update().clone();
            shift = shifts.of(&now, &library.matches(&now));
            for d in states.keys().chain(now.keys()) {
                if !now.get(d).is_some_and(|s| s.loaded && s.playing) {
                    beat.observe(*d, None);
                }
            }
            states = now;
            continue;
        }
        let all = positions.borrow_and_update().clone();
        for (d, p) in all {
            let Some(s) = states.get(&d).filter(|s| s.loaded && s.playing) else {
                continue;
            };
            let Some(at) = p.at.filter(|t| seen.insert(d, *t) != Some(*t)) else {
                continue; // another deck's news
            };
            let mut n = p.beat;
            if let (None, Some(key)) = (n, &s.track_key) {
                let stale = tracks.get(&d).is_none_or(|t| {
                    t.key != *key
                        || (t.asked.elapsed() > RETRY
                            && t.info.as_ref().is_none_or(|i| i.grid.is_none()))
                });
                if stale {
                    let track = Track {
                        key: key.clone(),
                        asked: Instant::now(),
                        info: None,
                    };
                    tracks.insert(d, track);
                    let (hub, tx, key) = (hub.clone(), track_tx.clone(), key.clone());
                    tokio::spawn(async move {
                        let info = hub.track(&key).await;
                        let _ = tx.send((d, key, info));
                    });
                }
                n = tracks
                    .get(&d)
                    .and_then(|t| t.info.as_ref()?.grid.as_ref()?.beat_at(p.seconds));
            }
            beat.observe(
                d,
                n.map(|b| Observation {
                    beat: b,
                    shift: shift.get(&d).copied().unwrap_or(0),
                    bpm: p.bpm,
                    at,
                    exact: false,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_are_kept_per_track_and_library_offsets_win() {
        let dir = tempfile::tempdir().unwrap();
        let s = DeckShifts::open(dir.path());
        s.set("a", 3).unwrap();
        s.set("b", 4).unwrap();
        s.import(BTreeMap::from([("a".into(), 1), ("c".into(), 2)]))
            .unwrap();
        let s = DeckShifts::open(dir.path());
        assert_eq!(
            *s.all.lock().unwrap(),
            BTreeMap::from([("a".into(), -1), ("c".into(), 2)])
        );
        let deck = |deck, key: &str| {
            let d = DeckState {
                deck,
                track_key: Some(key.into()),
                ..DeckState::default()
            };
            (deck, d)
        };
        let decks = BTreeMap::from([deck(1, "a"), deck(2, "c"), deck(3, "x")]);
        let m = DeckMatch {
            entry: uuid::Uuid::nil(),
            by: "source",
            beat_offset: 5,
        };
        assert_eq!(
            s.of(&decks, &BTreeMap::from([(2, m)])),
            BTreeMap::from([(1, -1), (2, -5)])
        );
    }
}
