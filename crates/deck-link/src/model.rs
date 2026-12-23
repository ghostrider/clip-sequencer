//! The facade: what any DJ system reports, and how adapters report it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

/// Connection state of the adapter.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub connected: bool,
    /// The device (name, software, version), once connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub message: String,
}

/// What is on a deck (sent when it changes).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckState {
    /// 1-based.
    pub deck: u8,
    pub loaded: bool,
    pub playing: bool,
    /// Adapter-specific stable key for [`DeckHub::track`] (StageLinQ: the track URI; TCNet: master, layer, track ID).
    pub track_key: Option<String>,
    pub title: String,
    pub artist: String,
    /// Track length in seconds (0 if unknown).
    pub length_s: f64,
    /// Current tempo on the deck (with pitch).
    pub bpm: f64,
}

/// Where the playhead is (updated often, ~10–50 times a second).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeckPosition {
    pub deck: u8,
    /// Position in track time (not affected by pitch).
    pub seconds: f64,
    /// Current tempo on the deck.
    pub bpm: f64,
}

/// The DJ mixer, as far as the device reports it (sent when it changes). Values 0..1.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mixer {
    /// 0 = fully left, 1 = fully right; None: not reported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crossfader: Option<f64>,
    /// Which side of the crossfader each deck is on (-1 left, 1 right, 0 not on it); empty: not known, and the
    /// crossfader then doesn't count for on air.
    pub sides: BTreeMap<u8, i8>,
    /// Channel fader per deck (StageLinQ: mixer channel N taken as deck N).
    pub faders: BTreeMap<u8, f64>,
    /// How audible each deck is, as the device works it out (TCNet's on-air value); empty if not reported.
    pub on_air: BTreeMap<u8, f64>,
}

/// A waveform of the whole track: `points` columns, `bands.len()` values per column (0..255, interleaved).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waveform {
    pub bands: Vec<String>,
    pub points: usize,
    pub seconds_per_point: f64,
    pub values: Vec<u8>,
    /// Single-band waveforms: a colour value per column (0..255), drawn from blue (0) to white (255).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<Vec<u8>>,
}

/// One beat grid marker; the tempo is constant between neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Marker {
    pub seconds: f64,
    /// Beat number as the device counts it (multiples of 4 are taken as downbeats).
    pub beat: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Grid {
    pub markers: Vec<Marker>,
}

/// Analysis of a track, as far as the device offers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub length_s: f64,
    /// Analysed tempo (without pitch).
    pub bpm: f64,
    pub overview: Option<Waveform>,
    /// Optional finer waveform of the whole track; the zoom view uses it instead of the overview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<Waveform>,
    pub grid: Option<Grid>,
}

impl TrackInfo {
    /// Has everything the device can analyse (asked again later otherwise).
    pub fn complete(&self) -> bool {
        self.overview.is_some() && self.grid.is_some()
    }
}

/// An adapter is asked for a track's analysis; it answers on `reply` (None: the device has none).
pub struct TrackRequest {
    pub key: String,
    pub reply: oneshot::Sender<Option<TrackInfo>>,
}

/// Where an adapter reports to. Reports after the adapter was stopped are dropped.
#[derive(Clone)]
pub struct Events {
    pub(crate) status: Arc<watch::Sender<Status>>,
    pub(crate) decks: Arc<watch::Sender<BTreeMap<u8, DeckState>>>,
    pub(crate) positions: Arc<watch::Sender<BTreeMap<u8, DeckPosition>>>,
    pub(crate) mixer: Arc<watch::Sender<Mixer>>,
    pub(crate) prefetch: mpsc::UnboundedSender<String>,
    pub(crate) alive: CancellationToken,
}

impl Events {
    fn live(&self) -> bool {
        !self.alive.is_cancelled()
    }

    pub fn status(&self, connected: bool, device: Option<String>, message: impl Into<String>) {
        if !self.live() {
            return;
        }
        let s = Status {
            connected,
            device,
            message: message.into(),
        };
        log::info!(
            "decks: {}{}",
            s.message,
            s.device
                .as_ref()
                .map(|d| format!(": {d}"))
                .unwrap_or_default()
        );
        self.status.send_if_modified(|old| {
            let changed = *old != s;
            *old = s;
            changed
        });
    }

    /// A deck's state; only changes go out. A new track key is fetched ahead.
    pub fn deck(&self, d: DeckState) {
        if !self.live() {
            return;
        }
        let mut new_key = None;
        self.decks.send_if_modified(|all| {
            if all.get(&d.deck) == Some(&d) {
                return false;
            }
            if d.track_key.is_some() && all.get(&d.deck).map(|o| &o.track_key) != Some(&d.track_key)
            {
                new_key = d.track_key.clone();
            }
            all.insert(d.deck, d);
            true
        });
        if let Some(k) = new_key {
            let _ = self.prefetch.send(k);
        }
    }

    pub fn position(&self, p: DeckPosition) {
        if !self.live() {
            return;
        }
        self.positions.send_modify(|all| {
            all.insert(p.deck, p);
        });
    }

    /// Changes the mixer state; `f` says whether it changed anything (only changes go out).
    pub fn mixer(&self, f: impl FnOnce(&mut Mixer) -> bool) {
        if !self.live() {
            return;
        }
        self.mixer.send_if_modified(f);
    }

    /// Several positions at once (one change notification).
    pub fn positions(&self, ps: impl IntoIterator<Item = DeckPosition>) {
        if !self.live() {
            return;
        }
        self.positions.send_modify(|all| {
            for p in ps {
                all.insert(p.deck, p);
            }
        });
    }
}
