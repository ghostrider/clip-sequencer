//! The facade: what any DJ system reports, and how adapters report it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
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
    /// Beat at the playhead as the device counts it (StageLinQ sends it; else it comes from the track's grid).
    #[serde(skip)]
    pub beat: Option<f64>,
    /// When it was received.
    #[serde(skip)]
    pub at: Option<std::time::Instant>,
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
    /// The deck the device calls its tempo master.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<u8>,
}

impl Mixer {
    /// How audible a deck is (0..1), None if the device doesn't say: its on-air value, or the channel fader times
    /// the crossfader where the deck's side is known. The Decks tab works it out the same way.
    pub fn level(&self, deck: u8) -> Option<f64> {
        if !self.on_air.is_empty() {
            return Some(self.on_air.get(&deck).copied().unwrap_or(0.0));
        }
        let gain = match (self.crossfader, self.sides.get(&deck)) {
            // Full up to the middle, then down to 0 at the far side.
            (Some(x), Some(side)) if *side != 0 => {
                let away = if *side < 0 { x } else { 1.0 - x };
                (2.0 * (1.0 - away)).min(1.0)
            }
            _ => 1.0,
        };
        self.faders.get(&deck).map(|f| f * gain)
    }
    /// A deck says whether it is the tempo master. Returns whether that is news.
    pub(crate) fn set_master(&mut self, deck: u8, on: bool) -> bool {
        let new = match (on, self.master) {
            (true, _) => Some(deck),
            (false, Some(m)) if m == deck => None,
            (false, m) => m,
        };
        std::mem::replace(&mut self.master, new) != new
    }
}

/// A waveform of the whole track: `points` columns, `bands.len()` values per column (0..255, interleaved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub seconds: f64,
    /// Beat number as the device counts it (multiples of 4 are taken as downbeats).
    pub beat: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub markers: Vec<Marker>,
}

impl Grid {
    /// The beat at a track time; the tempo of the first and last part goes on outside the markers.
    pub fn beat_at(&self, seconds: f64) -> Option<f64> {
        let m = &self.markers;
        if m.len() < 2 {
            return None;
        }
        let i = m[1..m.len() - 1]
            .iter()
            .take_while(|x| seconds >= x.seconds)
            .count();
        let (a, b) = (m[i], m[i + 1]);
        let bps = (b.beat - a.beat) as f64 / (b.seconds - a.seconds);
        bps.is_finite()
            .then_some(a.beat as f64 + (seconds - a.seconds) * bps)
    }
}

/// Analysis of a track, as far as the device offers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_from_the_grid() {
        let m = |seconds, beat| Marker { seconds, beat };
        let g = Grid {
            markers: vec![m(0.5, 0), m(2.5, 4), m(3.5, 8)],
        };
        assert_eq!(g.beat_at(0.0), Some(-1.0));
        assert_eq!(g.beat_at(1.5), Some(2.0));
        assert_eq!(g.beat_at(3.0), Some(6.0));
        assert_eq!(g.beat_at(4.5), Some(12.0));
        assert_eq!(Grid { markers: vec![] }.beat_at(1.0), None);
    }

    #[test]
    fn levels_and_master() {
        let mut m = Mixer {
            crossfader: Some(0.75),
            sides: BTreeMap::from([(1, -1), (2, 1)]),
            faders: BTreeMap::from([(1, 1.0), (2, 0.8), (3, 0.4)]),
            ..Mixer::default()
        };
        assert_eq!(
            [1, 2, 3, 4].map(|d| m.level(d)),
            [Some(0.5), Some(0.8), Some(0.4), None]
        );
        assert!(m.set_master(2, true));
        assert!(!m.set_master(1, false));
        assert!(m.set_master(2, false));
        assert_eq!(m.master, None);
        m.on_air.insert(1, 0.3);
        assert_eq!((m.level(1), m.level(2)), (Some(0.3), Some(0.0)));
    }
}
