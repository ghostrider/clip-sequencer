//! Runs the chosen adapter, keeps the latest state, caches track analysis.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch, OnceCell};
use tokio_util::sync::CancellationToken;

use crate::model::*;

/// Which DJ system to follow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Not listening (nothing is sent on the network).
    #[default]
    Off,
    /// Denon Engine OS players.
    Stagelinq,
    /// Pioneer through PRO DJ LINK Bridge, ShowKontrol, …
    Tcnet,
    /// Pioneer players and mixer directly over Pro DJ Link, without the Bridge.
    Prolink,
}

/// A track without full analysis (or not found) is asked for again after this long.
const RETRY: Duration = Duration::from_secs(10);
/// At most this many tracks are kept.
const CACHE: usize = 64;

type Cell = Arc<OnceCell<Option<Arc<TrackInfo>>>>;

struct Running {
    kind: SourceKind,
    stop: CancellationToken,
    requests: Option<mpsc::Sender<TrackRequest>>,
    cache: HashMap<String, (Instant, Cell)>,
}

pub struct DeckHub {
    status: Arc<watch::Sender<Status>>,
    decks: Arc<watch::Sender<BTreeMap<u8, DeckState>>>,
    positions: Arc<watch::Sender<BTreeMap<u8, DeckPosition>>>,
    mixer: Arc<watch::Sender<Mixer>>,
    source: watch::Sender<SourceKind>,
    /// The kind [`DeckHub::connect`] starts (chosen in the Decks tab; one at a time).
    chosen: watch::Sender<SourceKind>,
    prefetch: mpsc::UnboundedSender<String>,
    running: Mutex<Running>,
    cache_dir: PathBuf,
    /// Analyses kept on disk (see [`DeckHub::keep_tracks_in`]).
    store: std::sync::OnceLock<Arc<crate::store::Store>>,
}

impl DeckHub {
    /// A hub with no source running. `cache_dir` holds downloaded files (StageLinQ's library copy).
    /// Needs a tokio runtime.
    pub fn new(cache_dir: PathBuf) -> Arc<DeckHub> {
        let (prefetch, mut prefetch_rx) = mpsc::unbounded_channel::<String>();
        let hub = Arc::new(DeckHub {
            status: Arc::new(watch::channel(off_status()).0),
            decks: Arc::new(watch::channel(BTreeMap::new()).0),
            positions: Arc::new(watch::channel(BTreeMap::new()).0),
            mixer: Arc::new(watch::channel(Mixer::default()).0),
            source: watch::channel(SourceKind::Off).0,
            chosen: watch::channel(SourceKind::Off).0,
            prefetch,
            running: Mutex::new(Running {
                kind: SourceKind::Off,
                stop: CancellationToken::new(),
                requests: None,
                cache: HashMap::new(),
            }),
            cache_dir,
            store: std::sync::OnceLock::new(),
        });
        // New tracks on a deck are fetched ahead, so the waveform is there when a UI asks.
        let weak: Weak<DeckHub> = Arc::downgrade(&hub);
        tokio::spawn(async move {
            while let Some(key) = prefetch_rx.recv().await {
                let Some(hub) = weak.upgrade() else { return };
                tokio::spawn(async move {
                    hub.track(&key).await;
                });
            }
        });
        hub
    }

    pub fn status(&self) -> watch::Receiver<Status> {
        self.status.subscribe()
    }
    pub fn decks(&self) -> watch::Receiver<BTreeMap<u8, DeckState>> {
        self.decks.subscribe()
    }
    pub fn positions(&self) -> watch::Receiver<BTreeMap<u8, DeckPosition>> {
        self.positions.subscribe()
    }
    pub fn mixer(&self) -> watch::Receiver<Mixer> {
        self.mixer.subscribe()
    }
    /// The running source (`Off`: not connected).
    pub fn source(&self) -> watch::Receiver<SourceKind> {
        self.source.subscribe()
    }
    /// The kind chosen for [`DeckHub::connect`].
    pub fn chosen(&self) -> watch::Receiver<SourceKind> {
        self.chosen.subscribe()
    }

    /// Chooses the kind [`DeckHub::connect`] starts. Only while not connected (false: refused).
    pub fn choose(&self, kind: SourceKind) -> bool {
        if *self.source.borrow() != SourceKind::Off {
            return false;
        }
        self.chosen.send_replace(kind);
        true
    }

    /// Starts the chosen source (nothing if `Off`).
    pub fn connect(&self) {
        let kind = *self.chosen.borrow(); // not held across set_source: it writes `chosen`
        self.set_source(kind);
    }

    /// Stops the running source; the choice stays.
    pub fn disconnect(&self) {
        self.set_source(SourceKind::Off);
    }

    /// Stops the running adapter (if any) and starts `kind`.
    pub fn set_source(&self, kind: SourceKind) {
        let mut r = self.running.lock().unwrap();
        if r.kind == kind && (kind == SourceKind::Off || r.requests.is_some()) {
            return;
        }
        r.stop.cancel();
        r.cache.clear();
        r.requests = None;
        r.kind = kind;
        r.stop = CancellationToken::new();
        if kind != SourceKind::Off {
            self.chosen.send_replace(kind);
        }
        self.decks.send_replace(BTreeMap::new());
        self.positions.send_replace(BTreeMap::new());
        self.mixer.send_replace(Mixer::default());
        self.source.send_replace(kind);
        if kind == SourceKind::Off {
            self.status.send_replace(off_status());
            log::info!("decks: off");
            return;
        }
        let (tx, rx) = mpsc::channel(32);
        r.requests = Some(tx);
        let ev = Events {
            status: self.status.clone(),
            decks: self.decks.clone(),
            positions: self.positions.clone(),
            mixer: self.mixer.clone(),
            prefetch: self.prefetch.clone(),
            alive: r.stop.clone(),
        };
        let stop = r.stop.clone();
        match kind {
            SourceKind::Stagelinq => {
                tokio::spawn(crate::stagelinq::run(ev, rx, stop, self.cache_dir.clone()));
            }
            SourceKind::Tcnet => {
                tokio::spawn(crate::tcnet::run(ev, rx, stop));
            }
            SourceKind::Prolink => {
                tokio::spawn(crate::prolink::direct::run(ev, rx, stop));
            }
            SourceKind::Off => unreachable!(),
        }
    }

    /// Stops the adapter politely (it says goodbye on the network).
    pub fn stop(&self) {
        self.set_source(SourceKind::Off);
    }

    /// Keeps complete track analyses in `dir` and uses them for tracks seen before (found by artist, title and
    /// length), before asking the device. Set once, at start.
    pub fn keep_tracks_in(&self, dir: PathBuf) {
        let _ = self.store.set(Arc::new(crate::store::Store::new(dir)));
    }

    /// The device's analysis of a track (may take a few seconds: downloads), or None. With a store
    /// ([`DeckHub::keep_tracks_in`]), a track seen before comes from there, and new complete ones go there.
    pub async fn track(&self, key: &str) -> Option<Arc<TrackInfo>> {
        let (cell, requests, family) = {
            let mut r = self.running.lock().unwrap();
            let requests = r.requests.clone()?;
            let family = match r.kind {
                SourceKind::Stagelinq => Some(crate::store::Family::Engine),
                SourceKind::Tcnet | SourceKind::Prolink => Some(crate::store::Family::Rekordbox),
                SourceKind::Off => None,
            };
            let stale = |(at, c): &(Instant, Cell)| {
                at.elapsed() > RETRY
                    && c.get()
                        .is_some_and(|t| !t.as_ref().is_some_and(|t| t.complete()))
            };
            if r.cache.get(key).is_some_and(stale) {
                r.cache.remove(key);
            }
            if r.cache.len() >= CACHE && !r.cache.contains_key(key) {
                r.cache.retain(|_, (_, c)| c.get().is_none()); // keep only what is being fetched
            }
            let cell = r
                .cache
                .entry(key.to_owned())
                .or_insert_with(|| (Instant::now(), Arc::new(OnceCell::new())))
                .1
                .clone();
            (cell, requests, family)
        };
        let store = self.store.get().cloned().zip(family);
        cell.get_or_init(|| async {
            // The deck playing it says what it is (the title may come a moment after the key).
            let names = self
                .decks
                .borrow()
                .values()
                .find(|d| d.track_key.as_deref() == Some(key))
                .map(|d| (d.artist.clone(), d.title.clone(), d.length_s));
            if let (Some((store, family)), Some((artist, title, length_s))) = (&store, &names) {
                let (s, f, k) = (store.clone(), *family, key.to_owned());
                let (a, t, l) = (artist.clone(), title.clone(), *length_s);
                if let Ok(Some(found)) =
                    tokio::task::spawn_blocking(move || s.find(f, &k, &a, &t, l)).await
                {
                    log::info!("decks: {} – {}: waveform from the library (seen before)", found.artist, found.title);
                    return Some(Arc::new(found));
                }
            }
            let (reply, rx) = oneshot::channel();
            requests
                .send(TrackRequest {
                    key: key.to_owned(),
                    reply,
                })
                .await
                .ok()?;
            let got = rx.await.ok().flatten();
            let Some((store, family)) = store else {
                return got.map(Arc::new);
            };
            match got {
                Some(t) if t.complete() => {
                    let (s, kept) = (store.clone(), t.clone());
                    tokio::task::spawn_blocking(move || match s.keep(family, &kept) {
                        Ok(true) => log::info!("decks: {} – {}: waveform kept in the library", kept.artist, kept.title),
                        Ok(false) => {}
                        Err(e) => log::warn!("decks: could not keep the waveform of {}: {e}", kept.title),
                    });
                    Some(Arc::new(t))
                }
                // The device has nothing (complete) now: a copy from before, if there is one.
                got => {
                    let (artist, title, length_s) = got
                        .as_ref()
                        .map(|t| (t.artist.clone(), t.title.clone(), t.length_s))
                        .or_else(|| {
                            // Asked again now: the title may have come meanwhile.
                            self.decks
                                .borrow()
                                .values()
                                .find(|d| d.track_key.as_deref() == Some(key))
                                .map(|d| (d.artist.clone(), d.title.clone(), d.length_s))
                        })
                        .unwrap_or_default();
                    let k = key.to_owned();
                    let found = tokio::task::spawn_blocking(move || store.find(family, &k, &artist, &title, length_s))
                        .await
                        .ok()
                        .flatten();
                    if let Some(f) = &found {
                        log::info!("decks: {} – {}: the device sent no full analysis; waveform from the library", f.artist, f.title);
                    }
                    found.or(got).map(Arc::new)
                }
            }
        })
        .await
        .clone()
    }
}

fn off_status() -> Status {
    Status {
        connected: false,
        device: None,
        message: "not connected".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_choice_changes_only_while_not_connected() {
        let hub = DeckHub::new(std::env::temp_dir());
        assert!(hub.choose(SourceKind::Prolink));
        assert_eq!(*hub.chosen().borrow(), SourceKind::Prolink);
        assert_eq!(
            *hub.source().borrow(),
            SourceKind::Off,
            "choosing doesn't connect"
        );
        hub.running.lock().unwrap().kind = SourceKind::Prolink; // as if connected (no network in tests)
        hub.source.send_replace(SourceKind::Prolink);
        assert!(!hub.choose(SourceKind::Tcnet));
        assert_eq!(*hub.chosen().borrow(), SourceKind::Prolink);
        hub.disconnect();
        assert!(hub.choose(SourceKind::Tcnet));
        assert_eq!(*hub.chosen().borrow(), SourceKind::Tcnet);
    }

    /// A fake device: answers every track request with `info` (None: it has nothing).
    fn fake_device(hub: &DeckHub, info: Option<TrackInfo>) {
        let (tx, mut rx) = mpsc::channel::<TrackRequest>(4);
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                let mut i = info.clone();
                if let Some(i) = i.as_mut() {
                    i.key = r.key.clone();
                }
                let _ = r.reply.send(i);
            }
        });
        let mut r = hub.running.lock().unwrap();
        r.kind = SourceKind::Prolink;
        r.requests = Some(tx);
        r.cache.clear();
    }

    fn deck_playing(hub: &DeckHub, key: &str) {
        let d = DeckState {
            deck: 4,
            loaded: true,
            track_key: Some(key.into()),
            title: "Coaster (Durante Remix)".into(),
            artist: "Anonimat".into(),
            length_s: 398.0,
            ..DeckState::default()
        };
        hub.decks.send_replace(BTreeMap::from([(4, d)]));
    }

    fn analysis() -> TrackInfo {
        TrackInfo {
            key: String::new(),
            title: "Coaster (Durante Remix)".into(),
            artist: "Anonimat".into(),
            length_s: 398.0,
            bpm: 124.0,
            overview: Some(Waveform {
                bands: vec!["low".into()],
                points: 1,
                seconds_per_point: 1.0,
                values: vec![9],
                tint: None,
            }),
            detail: None,
            grid: Some(Grid {
                markers: vec![
                    Marker {
                        seconds: 0.0,
                        beat: 1,
                    },
                    Marker {
                        seconds: 0.5,
                        beat: 2,
                    },
                ],
            }),
        }
    }

    #[tokio::test]
    async fn a_track_seen_before_comes_from_the_store() {
        let dir = std::env::temp_dir().join(format!("deck-hub-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hub = DeckHub::new(std::env::temp_dir());
        hub.keep_tracks_in(dir.clone());

        // Seen once: the device's analysis is kept.
        fake_device(&hub, Some(analysis()));
        deck_playing(&hub, "pdl:3:3:78");
        assert!(hub.track("pdl:3:3:78").await.unwrap().complete());
        let kept = dir.join("rekordbox");
        for _ in 0..50 {
            if kept.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1);

        // Another day, another player and stick (another key), and the device sends nothing: the kept one.
        fake_device(&hub, None);
        deck_playing(&hub, "pdl:1:2:5");
        let t = hub.track("pdl:1:2:5").await.unwrap();
        assert_eq!(
            (t.key.as_str(), t.grid.clone()),
            ("pdl:1:2:5", analysis().grid)
        );

        // An unknown track still asks the device (which has nothing): none.
        hub.decks.send_replace(BTreeMap::new());
        assert!(hub.track("pdl:1:2:6").await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
