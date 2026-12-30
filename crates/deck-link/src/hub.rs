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

    /// The device's analysis of a track (may take a few seconds: downloads), or None.
    pub async fn track(&self, key: &str) -> Option<Arc<TrackInfo>> {
        let (cell, requests) = {
            let mut r = self.running.lock().unwrap();
            let requests = r.requests.clone()?;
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
            (cell, requests)
        };
        cell.get_or_init(|| async {
            let (reply, rx) = oneshot::channel();
            requests
                .send(TrackRequest {
                    key: key.to_owned(),
                    reply,
                })
                .await
                .ok()?;
            rx.await.ok().flatten().map(Arc::new)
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
}
