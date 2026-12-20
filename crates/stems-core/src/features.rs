//! Per-stem control signals on top of [`Hpss`]: band envelopes, onset triggers, brightness and a rolling
//! normaliser that maps every envelope to 0..1.
//!
//! One [`StemFrame`] comes out per STFT hop (187.5 per second at the defaults). Percussive stems (kick, snare,
//! hats) come from the fast path and so describe the newest frame; harmonic and residual stems (bass, melodic,
//! texture) and brightness come from the centred split, `Hpss::lookahead()` frames (about 43 ms) older.

use std::collections::VecDeque;

use crate::hpss::{Hpss, HpssEvent, ParamError};
use crate::sorted::{sorted_insert, sorted_remove};
use crate::{default_bands, Component, HpssParams, Stem, StemBand, STEM_COUNT};

/// Onset (trigger) detection for one stem.
#[derive(Debug, Clone, PartialEq)]
pub struct OnsetParams {
    /// No second trigger within this time.
    pub min_gap_ms: f32,
    /// If set, a trigger only counts when this stem's band energy (in the peak frame) is at least this many dB
    /// relative to the strongest other percussive band. Keeps kick and hat transients, which leak into every band,
    /// from firing the snare: a real clap sits within a few dB of a kick hitting with it; leakage is 15–30 dB below.
    pub dominance_db: Option<f32>,
    /// Whether the beat gate ([`StemAnalyser::set_beat_gate`]) applies to this stem. Default: kick only; snares
    /// and hats often fall between the beats.
    pub beat_gated: bool,
}

/// Where the beats are, in the analyser's own time (seconds from the first sample, like [`StemFrame::time_s`]).
/// The app derives it from the MIDI clock; mapping clock time to audio time is the app's job.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    /// Time of any one beat.
    pub beat_s: f64,
    /// Time between beats (60 / BPM for quarter notes; half that to also allow kicks on the eighths).
    pub period_s: f64,
}

/// Settings of one stem.
#[derive(Debug, Clone, PartialEq)]
pub struct StemSettings {
    pub band: StemBand,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// Only percussive stems can trigger.
    pub onset: Option<OnsetParams>,
    /// After a kick trigger, hold this stem's envelope at its pre-kick value for this long, so the kick's tonal
    /// tail (which HPSS counts as harmonic) doesn't read as bass.
    pub duck_after_kick_ms: Option<f32>,
}

/// Everything the feature layer can be tuned with. Defaults are the design's starting values.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureParams {
    pub hpss: HpssParams,
    /// One entry per [`Stem`], in [`Stem::ALL`] order.
    pub stems: Vec<StemSettings>,
    /// Log compression of magnitudes before spectral flux: log(1 + γ·m).
    pub flux_compression: f32,
    /// Adaptive onset threshold: `k × median(flux over window) + delta`.
    pub onset_window_ms: f32,
    pub onset_k: f32,
    pub onset_delta: f32,
    /// A trigger's peak frame must reach within this many dB of the stem's recent peak level (the normaliser's
    /// upper bound). Log-compressed flux reacts to very quiet leakage (a hat in the kick band sits 60–80 dB below
    /// a kick) and to bass notes in the kick band; this keeps those from firing. 12 dB from five real tracks
    /// (2026-12-20, `examples/tune`): 18 dB let too many bass notes through. Not a decaying maximum of the band
    /// energy: when everything starts at once (a drop) the fast path counts the whole frame as percussive, 15 dB
    /// above the kicks that follow, and a maximum gates those out for seconds.
    pub onset_floor_db: f32,
    /// Beat gate, off by default (a toggle for the user): while it is on and a [`BeatGrid`] is set, stems with
    /// [`OnsetParams::beat_gated`] only trigger within `beat_window_ms` of a beat. Bass notes between the beats
    /// share the kick's band and can't be told apart from kicks by the spectrum alone (five real tracks,
    /// 2026-12-20); the clock can. Without a grid (no clock) the gate stays open.
    pub beat_gate: bool,
    /// Half-width of the window around each beat.
    pub beat_window_ms: f32,
    /// Where in the window a trigger's peak frame is expected, after the beat: the detector's own delay (the
    /// peak frame's time is the end of its STFT window, after the attack). The app adds its audio latency
    /// to the grid, not here. 15 ms from five real tracks (2026-12-20, `examples/tune`, the `beat` variants).
    pub beat_offset_ms: f32,
    /// Normaliser: percentiles over this much history, sampled this often.
    pub norm_window_s: f32,
    pub norm_rate_hz: f32,
    /// How fast the range narrows again (time constant); it widens at once.
    pub norm_narrow_s: f32,
    /// Envelopes below this level count as silence: output 0, kept out of the normaliser's history.
    pub gate_db: f32,
    /// The normalised range never gets narrower than this, so a quiet section isn't stretched to full scale.
    pub min_range_db: f32,
    /// A stem more than this many dB below the loudest stem (by their recent peak levels) reads 0, and its scale
    /// starts there. Leakage of absent instruments into a band sits 30–50 dB below the mix; without this the
    /// per-stem normaliser would stretch it to full scale.
    pub presence_db: f32,
    /// Brightness: harmonic centroid between these frequencies, mapped log-linearly to 0..1.
    pub brightness_low_hz: f32,
    pub brightness_high_hz: f32,
    pub brightness_smooth_ms: f32,
}

impl Default for FeatureParams {
    fn default() -> Self {
        let settings = |band: StemBand| {
            let onset = |min_gap_ms, dominance_db, beat_gated| {
                Some(OnsetParams {
                    min_gap_ms,
                    dominance_db,
                    beat_gated,
                })
            };
            let (attack_ms, release_ms, onset) = match band.stem {
                Stem::Kick => (5.0, 80.0, onset(100.0, None, true)),
                Stem::Snare => (5.0, 120.0, onset(100.0, Some(-10.0), false)),
                Stem::Hats => (5.0, 60.0, onset(50.0, None, false)),
                Stem::Bass => (10.0, 300.0, None),
                Stem::Melodic => (20.0, 400.0, None),
                Stem::Texture => (20.0, 500.0, None),
            };
            let duck_after_kick_ms = (band.stem == Stem::Bass).then_some(250.0);
            StemSettings {
                band,
                attack_ms,
                release_ms,
                onset,
                duck_after_kick_ms,
            }
        };
        Self {
            hpss: HpssParams::default(),
            stems: default_bands().into_iter().map(settings).collect(),
            flux_compression: 100.0,
            onset_window_ms: 500.0,
            onset_k: 1.5,
            onset_delta: 0.05,
            onset_floor_db: 12.0,
            beat_gate: false,
            beat_window_ms: 40.0,
            beat_offset_ms: 15.0,
            norm_window_s: 30.0,
            norm_rate_hz: 10.0,
            norm_narrow_s: 10.0,
            gate_db: -70.0,
            min_range_db: 12.0,
            presence_db: 30.0,
            brightness_low_hz: 200.0,
            brightness_high_hz: 8_000.0,
            brightness_smooth_ms: 150.0,
        }
    }
}

/// What the analyser reports per hop.
#[derive(Debug, Clone, PartialEq)]
pub struct StemFrame {
    /// Fast-path frame number.
    pub index: u64,
    /// Time of the end of the newest frame's window in seconds from the first sample (what has been heard).
    pub time_s: f64,
    /// Normalised level per stem, 0..1, in [`Stem::ALL`] order.
    pub level: [f32; STEM_COUNT],
    /// Envelope per stem in dB (amplitude-normalised: a full-scale sine is about 0 dB).
    pub env_db: [f32; STEM_COUNT],
    /// Trigger velocity (0..1) where a stem fired in this frame. The peak was one frame earlier.
    pub onset: [Option<f32>; STEM_COUNT],
    /// Brightness of the harmonic part, 0 (dark) .. 1 (bright).
    pub brightness: f32,
}

/// Streaming stem analyser: samples in, one [`StemFrame`] per hop out.
pub struct StemAnalyser {
    hpss: Hpss,
    state: State,
}

impl StemAnalyser {
    pub fn new(params: FeatureParams) -> Result<Self, ParamError> {
        assert_eq!(params.stems.len(), STEM_COUNT, "one StemSettings per Stem");
        for (s, stem) in params.stems.iter().zip(Stem::ALL) {
            assert_eq!(s.band.stem, stem, "stems in Stem::ALL order");
        }
        let hpss = Hpss::new(params.hpss.clone())?;
        let state = State::new(&params);
        Ok(Self { hpss, state })
    }

    /// Frames of delay of the harmonic stems behind the percussive ones.
    pub fn lookahead(&self) -> usize {
        self.hpss.lookahead()
    }

    /// Turns the beat gate on or off (see [`FeatureParams::beat_gate`]); takes effect with the next frame.
    pub fn set_beat_gate(&mut self, on: bool) {
        self.state.beat.on = on;
    }

    pub fn beat_gate(&self) -> bool {
        self.state.beat.on
    }

    /// Sets or clears the beat grid. `None` (no clock) leaves the gate open even when it is on.
    pub fn set_beat_grid(&mut self, grid: Option<BeatGrid>) {
        self.state.beat.grid = grid.filter(|g| g.period_s > 0.0 && g.period_s.is_finite());
    }

    /// Feeds mono samples; calls `on_frame` once per completed hop.
    pub fn push(&mut self, samples: &[f32], mut on_frame: impl FnMut(&StemFrame)) {
        let Self { hpss, state } = self;
        hpss.push(samples, |e| match e {
            HpssEvent::Centred(c) => state.centred(c.harmonic, c.residual),
            HpssEvent::Fast(f) => {
                state.fast(f.index, f.percussive);
                on_frame(&state.frame);
            }
        });
    }
}

struct State {
    onset_floor_db: f32,
    beat: BeatGate,
    presence_db: f32,
    fft_size: usize,
    hop: usize,
    sample_rate: u32,
    stems: Vec<StemState>,
    brightness: Brightness,
    frame: StemFrame,
}

struct StemState {
    component: Component,
    bins: std::ops::Range<usize>,
    attack: f32,
    release: f32,
    env: f32,
    norm: Normaliser,
    onset: Option<Onset>,
    /// Dominance factor (linear energy ratio) for triggers, see [`OnsetParams::dominance_db`].
    dominance: Option<f32>,
    beat_gated: bool,
    /// Band energy of this and the previous frame (the onset peak is one frame back).
    energy: f32,
    prev_energy: f32,
    /// Kick ducking: frames to hold for after a kick trigger (0 = off), frames left, and the held envelope.
    duck_frames: usize,
    duck_left: usize,
    duck_env: f32,
}

impl State {
    fn new(p: &FeatureParams) -> Self {
        let h = &p.hpss;
        let fps = h.frame_rate();
        let bin_hz = h.bin_hz();
        let nbins = h.bins();
        let bins_of = |lo: f32, hi: f32| {
            let a = ((lo / bin_hz).ceil() as usize).min(nbins);
            let b = ((hi / bin_hz).floor() as usize + 1).clamp(a, nbins);
            a..b
        };
        let coef = |ms: f32| (-1.0 / (ms / 1000.0 * fps).max(1e-3)).exp();
        let stems = p
            .stems
            .iter()
            .map(|s| {
                let bins = bins_of(s.band.low_hz, s.band.high_hz);
                StemState {
                    component: s.band.component,
                    attack: coef(s.attack_ms),
                    release: coef(s.release_ms),
                    env: 0.0,
                    dominance: s
                        .onset
                        .as_ref()
                        .and_then(|o| o.dominance_db)
                        .map(db_to_energy),
                    beat_gated: s.onset.as_ref().is_some_and(|o| o.beat_gated),
                    energy: 0.0,
                    prev_energy: 0.0,
                    // The centred (harmonic) path trails the kick trigger by the HPSS lookahead: hold that much longer.
                    duck_frames: s.duck_after_kick_ms.map_or(0, |ms| {
                        (ms / 1000.0 * fps).round() as usize + h.harmonic_len / 2
                    }),
                    duck_left: 0,
                    duck_env: 0.0,
                    norm: Normaliser::new(p, fps),
                    onset: s
                        .onset
                        .as_ref()
                        .filter(|_| s.band.component == Component::Percussive)
                        .map(|o| Onset::new(bins.len(), p, fps, o)),
                    bins,
                }
            })
            .collect();
        Self {
            onset_floor_db: p.onset_floor_db,
            beat: BeatGate {
                on: p.beat_gate,
                grid: None,
                window_s: p.beat_window_ms as f64 / 1000.0,
                offset_s: p.beat_offset_ms as f64 / 1000.0,
            },
            presence_db: p.presence_db,
            fft_size: h.fft_size,
            hop: h.hop,
            sample_rate: h.sample_rate,
            stems,
            brightness: Brightness {
                bins: bins_of(p.brightness_low_hz, p.brightness_high_hz),
                bin_hz,
                low_hz: p.brightness_low_hz,
                span: (p.brightness_high_hz / p.brightness_low_hz).ln(),
                coef: coef(p.brightness_smooth_ms),
                gate: db_to_energy(p.gate_db),
                value: 0.0,
            },
            frame: StemFrame {
                index: 0,
                time_s: 0.0,
                level: [0.0; STEM_COUNT],
                env_db: [-120.0; STEM_COUNT],
                onset: [None; STEM_COUNT],
                brightness: 0.0,
            },
        }
    }

    fn centred(&mut self, harmonic: &[f32], residual: &[f32]) {
        for (i, s) in self.stems.iter_mut().enumerate() {
            let spec = match s.component {
                Component::Harmonic => harmonic,
                Component::Residual => residual,
                Component::Percussive => continue,
            };
            self.frame.env_db[i] = s.step(spec);
        }
        self.map_levels(|c| c != Component::Percussive);
        self.frame.brightness = self.brightness.step(harmonic);
    }

    /// Normalised levels for the stems `which` selects, against the presence floor (loudest stem − presence_db).
    fn map_levels(&mut self, which: impl Fn(Component) -> bool) {
        let loudest = self
            .stems
            .iter()
            .filter(|s| s.norm.ready)
            .map(|s| s.norm.hi)
            .fold(f32::NEG_INFINITY, f32::max);
        let floor = loudest - self.presence_db;
        for (i, s) in self.stems.iter_mut().enumerate() {
            if which(s.component) {
                self.frame.level[i] = s.norm.step(self.frame.env_db[i], floor);
            }
        }
    }

    fn fast(&mut self, index: u64, percussive: &[f32]) {
        let time_of =
            |i: u64| (self.fft_size as f64 + i as f64 * self.hop as f64) / self.sample_rate as f64;
        let time_s = time_of(index);
        // The beat gate looks at the peak frame, one back.
        let near_beat = self.beat.open_at(time_of(index.saturating_sub(1)));
        // Envelopes and band energies of all percussive stems first: the gates below compare them.
        for (i, s) in self.stems.iter_mut().enumerate() {
            if s.component != Component::Percussive {
                continue;
            }
            self.frame.env_db[i] = s.step(percussive);
        }
        // Gates, checked before a peak may fire: a peak that fails them must not start the minimum gap, or a quiet
        // bass attack just before the beat blocks the kick (measured on real tracks, 2026-12-20).
        // - Level: the peak frame or the reporting frame (the kick is often still rising at the flux peak) must be
        //   near the stem's recent peak level.
        // - Dominance: the peak frame (the previous one) against the other percussive bands.
        // - Beat (if on, with a grid, for gated stems): the peak frame near a beat.
        for i in 0..self.stems.len() {
            if self.stems[i].component != Component::Percussive {
                continue;
            }
            let s = &self.stems[i];
            let level = energy_to_db(s.prev_energy.max(s.energy));
            let mut open = level >= s.norm.hi - self.onset_floor_db;
            if s.beat_gated {
                open &= near_beat;
            }
            if let Some(factor) = s.dominance {
                let others = self
                    .stems
                    .iter()
                    .enumerate()
                    .filter(|(j, o)| *j != i && o.component == Component::Percussive)
                    .map(|(_, o)| o.prev_energy)
                    .fold(0.0f32, f32::max);
                open &= s.prev_energy >= others * factor;
            }
            let s = &mut self.stems[i];
            self.frame.onset[i] = s
                .onset
                .as_mut()
                .and_then(|o| o.step(&percussive[s.bins.clone()], open));
        }
        self.map_levels(|c| c == Component::Percussive);
        // A kick trigger starts the hold on stems that duck after kicks.
        if self.frame.onset[Stem::Kick.index()].is_some() {
            for s in &mut self.stems {
                if s.duck_frames > 0 {
                    if s.duck_left == 0 {
                        s.duck_env = s.env;
                    }
                    s.duck_left = s.duck_frames;
                }
            }
        }
        self.frame.index = index;
        self.frame.time_s = time_s;
    }
}

/// Runtime state of the beat gate.
struct BeatGate {
    on: bool,
    grid: Option<BeatGrid>,
    window_s: f64,
    offset_s: f64,
}

impl BeatGate {
    /// Whether a trigger whose peak frame ends at `t` may fire: always when the gate is off or there is no grid.
    fn open_at(&self, t: f64) -> bool {
        match (self.on, self.grid) {
            (true, Some(g)) => {
                let r = (t - self.offset_s - g.beat_s).rem_euclid(g.period_s);
                r.min(g.period_s - r) <= self.window_s
            }
            _ => true,
        }
    }
}

impl StemState {
    /// Updates the envelope from this stem's band of `spec`; returns it in dB.
    fn step(&mut self, spec: &[f32]) -> f32 {
        let energy: f32 = spec[self.bins.clone()].iter().map(|m| m * m).sum();
        self.prev_energy = self.energy;
        self.energy = energy;
        let amp = energy.sqrt();
        let a = if amp > self.env {
            self.attack
        } else {
            self.release
        };
        self.env = a * self.env + (1.0 - a) * amp;
        if self.duck_left > 0 {
            // Ducked after a kick: may fall, may not rise above the pre-kick value.
            self.duck_left -= 1;
            self.env = self.env.min(self.duck_env);
        }
        amp_to_db(self.env)
    }
}

/// Spectral-flux onset detector with an adaptive median threshold and peak picking.
struct Onset {
    prev: Vec<f32>,
    compression: f32,
    k: f32,
    delta: f32,
    /// Flux history (ring, oldest first) and the same values sorted, for the median.
    hist: VecDeque<f32>,
    sorted: Vec<f32>,
    cap: usize,
    /// Flux and threshold one and two frames back.
    f1: f32,
    f2: f32,
    thr1: f32,
    since: usize,
    min_gap: usize,
    /// Running maximum of trigger peaks (decaying), for velocity.
    peak_max: f32,
    peak_decay: f32,
}

impl Onset {
    fn new(nbins: usize, p: &FeatureParams, fps: f32, o: &OnsetParams) -> Self {
        let cap = ((p.onset_window_ms / 1000.0 * fps).round() as usize).max(3);
        Self {
            prev: vec![0.0; nbins],
            compression: p.flux_compression,
            k: p.onset_k,
            delta: p.onset_delta,
            hist: VecDeque::with_capacity(cap),
            sorted: vec![0.0; cap],
            cap,
            f1: 0.0,
            f2: 0.0,
            thr1: f32::INFINITY,
            since: usize::MAX / 2,
            min_gap: (o.min_gap_ms / 1000.0 * fps).round() as usize,
            peak_max: 0.0,
            peak_decay: (-1.0 / (8.0 * fps)).exp(),
        }
    }

    /// `band` = this frame's percussive magnitudes in the stem's band. Returns a velocity when the previous frame
    /// was a peak above the threshold and `open` (the caller's level and dominance gates) holds.
    fn step(&mut self, band: &[f32], open: bool) -> Option<f32> {
        let mut flux = 0.0;
        for (p, m) in self.prev.iter_mut().zip(band) {
            let c = (1.0 + self.compression * m).ln();
            flux += (c - *p).max(0.0);
            *p = c;
        }
        if !band.is_empty() {
            flux /= band.len() as f32;
        }

        // Peak picking on the previous frame: higher than its neighbours and than its threshold.
        self.since = self.since.saturating_add(1);
        self.peak_max *= self.peak_decay;
        let mut fired = None;
        if open
            && self.f1 > self.f2
            && self.f1 >= flux
            && self.f1 > self.thr1
            && self.since > self.min_gap
        {
            self.peak_max = self.peak_max.max(self.f1);
            fired = Some((self.f1 / self.peak_max).clamp(0.0, 1.0));
            self.since = 0;
        }

        // Threshold for this frame from the flux history including it.
        let len = self.hist.len();
        if len == self.cap {
            let old = self.hist.pop_front().expect("full");
            sorted_remove(&mut self.sorted[..len], old);
        }
        let len = self.hist.len();
        sorted_insert(&mut self.sorted[..len + 1], flux);
        self.hist.push_back(flux);
        let n = len + 1;
        let median = self.sorted[n / 2];

        self.f2 = self.f1;
        self.f1 = flux;
        self.thr1 = self.k * median + self.delta;
        fired
    }
}

/// Maps a level in dB to 0..1 against rolling 5th/95th percentiles of the recent non-silent history.
struct Normaliser {
    hist: VecDeque<f32>,
    sorted: Vec<f32>,
    cap: usize,
    every: usize,
    count: usize,
    narrow: f32,
    gate_db: f32,
    min_range: f32,
    lo: f32,
    hi: f32,
    ready: bool,
}

impl Normaliser {
    fn new(p: &FeatureParams, fps: f32) -> Self {
        let cap = ((p.norm_window_s * p.norm_rate_hz).round() as usize).max(2);
        let every = ((fps / p.norm_rate_hz).round() as usize).max(1);
        let update_dt = every as f32 / fps;
        Self {
            hist: VecDeque::with_capacity(cap),
            sorted: vec![0.0; cap],
            cap,
            every,
            count: 0,
            narrow: 1.0 - (-update_dt / p.norm_narrow_s.max(1e-3)).exp(),
            gate_db: p.gate_db,
            min_range: p.min_range_db,
            lo: 0.0,
            hi: 0.0,
            ready: false,
        }
    }

    /// Records `db` and maps it to 0..1. Below `floor_db` (the presence floor) or the gate it reads 0, and the
    /// scale starts at the floor.
    fn step(&mut self, db: f32, floor_db: f32) -> f32 {
        if db < self.gate_db {
            return 0.0;
        }
        self.count += 1;
        if !self.ready || self.count >= self.every {
            self.count = 0;
            self.sample(db);
        }
        if db < floor_db {
            return 0.0;
        }
        let lo = self.lo.max(floor_db);
        let hi = self.hi.max(lo + self.min_range);
        ((db - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    fn sample(&mut self, db: f32) {
        let len = self.hist.len();
        if len == self.cap {
            let old = self.hist.pop_front().expect("full");
            sorted_remove(&mut self.sorted[..len], old);
        }
        let len = self.hist.len();
        sorted_insert(&mut self.sorted[..len + 1], db);
        self.hist.push_back(db);
        let n = len + 1;
        let p05 = self.sorted[(n - 1) * 5 / 100];
        let p95 = self.sorted[(n - 1) * 95 / 100];
        if !self.ready {
            (self.lo, self.hi, self.ready) = (p05, p95, true);
        } else {
            // Widen at once, narrow slowly.
            self.hi = if p95 > self.hi {
                p95
            } else {
                self.hi + (p95 - self.hi) * self.narrow
            };
            self.lo = if p05 < self.lo {
                p05
            } else {
                self.lo + (p05 - self.lo) * self.narrow
            };
        }
        self.lo = self.lo.min(self.hi - self.min_range);
    }
}

/// Spectral centroid of the harmonic part, log-mapped and smoothed.
struct Brightness {
    bins: std::ops::Range<usize>,
    bin_hz: f32,
    low_hz: f32,
    span: f32,
    coef: f32,
    gate: f32,
    value: f32,
}

impl Brightness {
    fn step(&mut self, harmonic: &[f32]) -> f32 {
        let (mut sum, mut weighted, mut energy) = (0.0f32, 0.0f32, 0.0f32);
        for b in self.bins.clone() {
            let m = harmonic[b];
            sum += m;
            weighted += m * b as f32 * self.bin_hz;
            energy += m * m;
        }
        // In silence, hold the last value.
        if energy > self.gate && sum > 0.0 {
            let centroid = weighted / sum;
            let target = ((centroid / self.low_hz).ln() / self.span).clamp(0.0, 1.0);
            self.value = self.coef * self.value + (1.0 - self.coef) * target;
        }
        self.value
    }
}

fn amp_to_db(a: f32) -> f32 {
    20.0 * (a + 1e-9).log10()
}

fn energy_to_db(e: f32) -> f32 {
    10.0 * (e + 1e-18).log10()
}

fn db_to_energy(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;
    const BPM: f32 = 128.0;

    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// Synthetic loop: kick on every beat (pitch drop 150 → 50 Hz), hats on the off-beats (high-passed noise),
    /// optionally a sustained bass tone at 82.4 Hz (same band as the kick).
    fn groove(beats: usize, kick: bool, hats: bool, bass: bool) -> Vec<f32> {
        groove_with_claps(beats, kick, hats, bass, false)
    }

    /// As [`groove`], plus claps on beats 2 and 4 (with the kick): noise band-passed around 1–3 kHz.
    fn groove_with_claps(
        beats: usize,
        kick: bool,
        hats: bool,
        bass: bool,
        claps: bool,
    ) -> Vec<f32> {
        let beat = 60.0 / BPM;
        let lead = 0.3; // silence first, so warm-up doesn't hide the first hit
        let n = ((lead + beats as f32 * beat) * SR as f32) as usize;
        let mut x = vec![0.0f32; n];
        let mut rng = Rng(7);
        let dt = 1.0 / SR as f32;
        for k in 0..beats {
            let t0 = lead + k as f32 * beat;
            let s0 = (t0 * SR as f32) as usize;
            if kick {
                let mut phase = 0.0f32;
                for i in 0..((0.3 * SR as f32) as usize) {
                    let t = i as f32 * dt;
                    let f = 50.0 + 100.0 * (-t / 0.03).exp();
                    phase += 2.0 * std::f32::consts::PI * f * dt;
                    if let Some(v) = x.get_mut(s0 + i) {
                        *v += 0.8 * (-t / 0.12).exp() * phase.sin();
                    }
                }
            }
            if claps && k % 2 == 1 {
                // Crude band-pass: difference of two one-pole low-passes.
                let (mut a, mut b) = (0.0f32, 0.0f32);
                for i in 0..((0.08 * SR as f32) as usize) {
                    let noise = rng.next();
                    a += 0.35 * (noise - a);
                    b += 0.08 * (noise - b);
                    let t = i as f32 * dt;
                    if let Some(v) = x.get_mut(s0 + i) {
                        *v += 0.9 * (-t / 0.03).exp() * (a - b);
                    }
                }
            }
            if hats {
                let h0 = ((t0 + beat / 2.0) * SR as f32) as usize;
                let mut last = 0.0;
                for i in 0..((0.06 * SR as f32) as usize) {
                    let noise = rng.next();
                    let t = i as f32 * dt;
                    if let Some(v) = x.get_mut(h0 + i) {
                        *v += 0.3 * (-t / 0.015).exp() * (noise - last);
                    }
                    last = noise;
                }
            }
        }
        if bass {
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 * dt;
                if t > lead {
                    *v += 0.3 * (2.0 * std::f32::consts::PI * 82.4 * t).sin();
                }
            }
        }
        x
    }

    fn analyse(x: &[f32]) -> Vec<StemFrame> {
        let mut a = StemAnalyser::new(FeatureParams::default()).unwrap();
        let mut out = Vec::new();
        for block in x.chunks(480) {
            a.push(block, |f| out.push(f.clone()));
        }
        out
    }

    fn onset_times(frames: &[StemFrame], stem: Stem) -> Vec<f64> {
        let hop_s = 256.0 / SR as f64;
        // The peak was one frame before the frame that reports it.
        frames
            .iter()
            .filter(|f| f.onset[stem.index()].is_some())
            .map(|f| f.time_s - hop_s)
            .collect()
    }

    fn hit_times(beats: usize, offset: f32) -> Vec<f64> {
        (0..beats)
            .map(|k| (0.3 + (k as f32 + offset) * 60.0 / BPM) as f64)
            .collect()
    }

    /// Every expected hit has exactly one detection within `[t, t + max_late]`, and there are no others.
    fn assert_hits(found: &[f64], expected: &[f64], max_late: f64, what: &str) {
        assert_eq!(
            found.len(),
            expected.len(),
            "{what}: found {found:?}, expected {expected:?}"
        );
        for (f, e) in found.iter().zip(expected) {
            let late = f - e;
            assert!(
                (0.0..=max_late).contains(&late),
                "{what}: hit at {e:.3}s detected at {f:.3}s"
            );
        }
    }

    #[test]
    fn kicks_trigger_on_the_beat_and_only_there() {
        let frames = analyse(&groove(8, true, true, true));
        // Detection latency (hit to reporting frame) measured 9–19 ms on this loop; allow 30 ms.
        assert_hits(
            &onset_times(&frames, Stem::Kick),
            &hit_times(8, 0.0),
            0.030,
            "kick",
        );
    }

    #[test]
    fn hats_trigger_on_the_offbeats() {
        let frames = analyse(&groove(8, true, true, true));
        assert_hits(
            &onset_times(&frames, Stem::Hats),
            &hit_times(8, 0.5),
            0.030,
            "hats",
        );
    }

    #[test]
    fn hats_alone_never_fire_the_kick_or_snare() {
        let frames = analyse(&groove(16, false, true, false));
        assert_eq!(onset_times(&frames, Stem::Kick), Vec::<f64>::new());
        assert_eq!(onset_times(&frames, Stem::Snare), Vec::<f64>::new());
        assert_hits(
            &onset_times(&frames, Stem::Hats),
            &hit_times(16, 0.5),
            0.030,
            "hats alone",
        );
    }

    #[test]
    fn sustained_bass_does_not_trigger_the_kick() {
        let frames = analyse(&groove(8, false, false, true));
        let kicks = onset_times(&frames, Stem::Kick);
        // The bass starting is one transient; after that, nothing.
        assert!(kicks.len() <= 1, "kick fired on a steady bass: {kicks:?}");
        let late: Vec<_> = frames.iter().filter(|f| f.time_s > 1.0).collect();
        let bass = late
            .iter()
            .map(|f| f.env_db[Stem::Bass.index()])
            .fold(f32::MIN, f32::max);
        let kick = late
            .iter()
            .map(|f| f.env_db[Stem::Kick.index()])
            .fold(f32::MIN, f32::max);
        assert!(bass > kick + 20.0, "bass {bass:.1} dB vs kick {kick:.1} dB");
    }

    #[test]
    fn bass_envelope_stays_up_while_kick_pulses() {
        let frames = analyse(&groove(16, true, false, true));
        let late: Vec<_> = frames.iter().filter(|f| f.time_s > 2.0).collect();
        let range = |stem: Stem| {
            let v: Vec<f32> = late.iter().map(|f| f.env_db[stem.index()]).collect();
            v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
        };
        // A kick swings by tens of dB per beat; a steady bass under it should move far less.
        assert!(range(Stem::Kick) > 20.0, "kick range {}", range(Stem::Kick));
        assert!(
            range(Stem::Bass) < range(Stem::Kick) / 2.0,
            "bass {} kick {}",
            range(Stem::Bass),
            range(Stem::Kick)
        );
    }

    #[test]
    fn levels_are_within_0_and_1_and_silence_is_0() {
        let mut x = vec![0.0; SR as usize / 2];
        x.extend(groove(8, true, true, true));
        let frames = analyse(&x);
        for f in &frames {
            assert!(f.level.iter().all(|v| (0.0..=1.0).contains(v)));
            assert!((0.0..=1.0).contains(&f.brightness));
            if f.time_s < 0.2 {
                assert!(
                    f.level.iter().all(|v| *v == 0.0),
                    "silence at {}: {:?}",
                    f.time_s,
                    f.level
                );
            }
        }
        // The kick level actually uses the range.
        let max_kick = frames
            .iter()
            .map(|f| f.level[Stem::Kick.index()])
            .fold(0.0, f32::max);
        assert!(max_kick > 0.9, "kick level peaks at {max_kick}");
    }

    #[test]
    fn brighter_tone_reads_brighter() {
        let tone = |hz: f32| -> f32 {
            let x: Vec<f32> = (0..SR as usize)
                .map(|i| 0.3 * (2.0 * std::f32::consts::PI * hz * i as f32 / SR as f32).sin())
                .collect();
            analyse(&x).last().unwrap().brightness
        };
        let (low, high) = (tone(300.0), tone(3_000.0));
        assert!(
            low < 0.2 && high > 0.5 && high > low,
            "300 Hz {low}, 3 kHz {high}"
        );
    }

    #[test]
    fn snare_ignores_kick_and_hat_leakage_but_catches_claps_on_the_kick() {
        let none = analyse(&groove_with_claps(8, true, true, true, false));
        assert_eq!(
            onset_times(&none, Stem::Snare),
            Vec::<f64>::new(),
            "no snare in the signal"
        );
        let claps = analyse(&groove_with_claps(8, true, true, true, true));
        let expected: Vec<f64> = hit_times(8, 0.0).into_iter().skip(1).step_by(2).collect();
        assert_hits(&onset_times(&claps, Stem::Snare), &expected, 0.030, "clap");
        // The kick still fires on every beat, claps or not.
        assert_hits(
            &onset_times(&claps, Stem::Kick),
            &hit_times(8, 0.0),
            0.030,
            "kick with claps",
        );
    }

    fn analyse_gated(x: &[f32], on: bool, grid: Option<BeatGrid>) -> Vec<StemFrame> {
        let mut a = StemAnalyser::new(FeatureParams::default()).unwrap();
        a.set_beat_gate(on);
        a.set_beat_grid(grid);
        let mut out = Vec::new();
        for block in x.chunks(480) {
            a.push(block, |f| out.push(f.clone()));
        }
        out
    }

    #[test]
    fn beat_gate_is_optional_and_only_gates_the_kick() {
        let x = groove_with_claps(8, true, true, true, true);
        let beat = 60.0 / BPM as f64;
        let on_grid = BeatGrid {
            beat_s: 0.3,
            period_s: beat,
        };
        let off_grid = BeatGrid {
            beat_s: 0.3 + beat / 2.0,
            period_s: beat,
        };
        let kicks = |f: &[StemFrame]| onset_times(f, Stem::Kick);
        let plain = analyse(&x);
        assert!(!FeatureParams::default().beat_gate, "off by default");
        // Off, or on without a clock: same as no gate.
        assert_eq!(
            kicks(&analyse_gated(&x, false, Some(off_grid))),
            kicks(&plain)
        );
        assert_eq!(kicks(&analyse_gated(&x, true, None)), kicks(&plain));
        // On with a grid that matches: the kicks stay.
        assert_eq!(
            kicks(&analyse_gated(&x, true, Some(on_grid))),
            kicks(&plain)
        );
        // On with a grid half a beat off: no kick, but the snare (not gated) still fires.
        let shifted = analyse_gated(&x, true, Some(off_grid));
        assert_eq!(kicks(&shifted), Vec::<f64>::new());
        assert_eq!(
            onset_times(&shifted, Stem::Snare),
            onset_times(&plain, Stem::Snare)
        );
    }

    #[test]
    fn normaliser_keeps_a_minimum_range() {
        let p = FeatureParams::default();
        let mut n = Normaliser::new(&p, p.hpss.frame_rate());
        // A level that never changes: the range is held open at min_range_db, not collapsed to a point.
        let v = (0..2_000)
            .map(|_| n.step(-20.0, f32::NEG_INFINITY))
            .last()
            .unwrap();
        assert!(n.hi - n.lo >= p.min_range_db - 1e-3);
        assert!(v.is_finite() && (0.0..=1.0).contains(&v));
        assert_eq!(n.step(-90.0, f32::NEG_INFINITY), 0.0, "below the gate");
    }

    #[test]
    fn normaliser_widens_fast_and_narrows_slowly() {
        let p = FeatureParams::default();
        let fps = p.hpss.frame_rate();
        let mut n = Normaliser::new(&p, fps);
        for i in 0..(fps as usize * 20) {
            n.step(if i % 2 == 0 { -40.0 } else { -10.0 }, f32::NEG_INFINITY);
        }
        let wide = n.hi - n.lo;
        assert!(wide >= 29.0, "range {wide}");
        // Quiet passage: values only around -40 dB for 2 s. The range narrows, but slowly.
        for _ in 0..(fps as usize * 2) {
            n.step(-40.0, f32::NEG_INFINITY);
        }
        assert!(
            n.hi - n.lo > wide * 0.5,
            "narrowed too fast: {} of {wide}",
            n.hi - n.lo
        );
    }
}
