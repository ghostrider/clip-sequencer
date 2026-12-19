//! Streaming STFT + median-filter HPSS (Fitzgerald 2010, margin extension after Driedger et al. 2014).
//!
//! Samples go in through [`Hpss::push`] in blocks of any size. Every `hop` samples one STFT frame is analysed and
//! two kinds of result come out through the callback:
//!
//! - [`HpssEvent::Fast`] for the newest frame, at once: its percussive part, judged against a harmonic estimate
//!   taken from the *previous* frames only. A new transient is not in those frames yet, so it counts as percussive
//!   in the frame it arrives: the kick/hat path gets no lookahead delay.
//! - [`HpssEvent::Centred`] for the frame `lookahead()` frames back: the full split into percussive, harmonic and
//!   residual, with the harmonic estimate centred on that frame. Slower, but cleaner; meant for bass, melodic and
//!   texture signals, which change slowly.
//!
//! Magnitudes are amplitude-normalised: a full-scale sine reads about 1.0 in its peak bin. No allocation after
//! [`Hpss::new`].

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::HpssParams;

/// Guards the soft masks against 0/0 in silence.
const EPS: f32 = 1e-12;

/// Why a parameter set can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamError {
    FftSize,
    Hop,
    HarmonicLen,
    PercussiveLen,
    Power,
    Margin,
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParamError::FftSize => "fft_size must be at least 16",
            ParamError::Hop => "hop must be between 1 and fft_size",
            ParamError::HarmonicLen => "harmonic_len must be odd and at least 3",
            ParamError::PercussiveLen => "percussive_len must be odd and at least 3",
            ParamError::Power => "power must be positive",
            ParamError::Margin => "margin must be at least 1",
        })
    }
}

impl std::error::Error for ParamError {}

impl HpssParams {
    /// Checks the parameters [`Hpss::new`] relies on.
    pub fn validate(&self) -> Result<(), ParamError> {
        if self.fft_size < 16 {
            return Err(ParamError::FftSize);
        }
        if self.hop == 0 || self.hop > self.fft_size {
            return Err(ParamError::Hop);
        }
        if self.harmonic_len < 3 || self.harmonic_len.is_multiple_of(2) {
            return Err(ParamError::HarmonicLen);
        }
        if self.percussive_len < 3 || self.percussive_len.is_multiple_of(2) {
            return Err(ParamError::PercussiveLen);
        }
        if self.power.is_nan() || self.power <= 0.0 {
            return Err(ParamError::Power);
        }
        if self.margin.is_nan() || self.margin < 1.0 {
            return Err(ParamError::Margin);
        }
        Ok(())
    }

    /// Number of bins per frame (`fft_size / 2 + 1`).
    pub fn bins(&self) -> usize {
        self.fft_size / 2 + 1
    }
}

/// The newest frame, percussive part only (no lookahead).
#[derive(Debug)]
pub struct FastFrame<'a> {
    /// Frame number, counting from 0.
    pub index: u64,
    pub magnitude: &'a [f32],
    pub percussive: &'a [f32],
}

/// A frame `lookahead()` frames back, fully split. `percussive + harmonic + residual == magnitude` per bin.
#[derive(Debug)]
pub struct CentredFrame<'a> {
    pub index: u64,
    pub magnitude: &'a [f32],
    pub percussive: &'a [f32],
    pub harmonic: &'a [f32],
    pub residual: &'a [f32],
}

/// What [`Hpss::push`] reports.
#[derive(Debug)]
pub enum HpssEvent<'a> {
    Fast(FastFrame<'a>),
    Centred(CentredFrame<'a>),
}

/// One analysed frame kept for the time medians.
struct Slot {
    mag: Vec<f32>,
    /// Percussive estimate: median across frequency of `mag`.
    p_est: Vec<f32>,
}

/// Streaming HPSS analyser.
pub struct Hpss {
    params: HpssParams,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// Amplitude normalisation: 2 / sum(window).
    norm: f32,
    /// Last `fft_size` input samples (ring), `write` = next position.
    ring: Vec<f32>,
    write: usize,
    /// Samples received so far, capped at `fft_size` (warm-up).
    filled: usize,
    /// Samples since the last frame.
    since_hop: usize,
    frames: u64,
    fft_in: Vec<f32>,
    fft_out: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    /// The last `harmonic_len` frames, newest at the back.
    history: VecDeque<Slot>,
    spare: Vec<Slot>,
    /// Per bin, the magnitudes of the frames in `history`, kept sorted: bin `b` owns
    /// `time_win[b * harmonic_len..][..history.len()]`. Sliding by one frame = one remove + one insert per bin.
    time_win: Vec<f32>,
    /// Sorted window across frequency for the percussive estimate.
    freq_win: Vec<f32>,
    h_est: Vec<f32>,
    out_p: Vec<f32>,
    out_h: Vec<f32>,
    out_r: Vec<f32>,
}

impl Hpss {
    pub fn new(params: HpssParams) -> Result<Self, ParamError> {
        params.validate()?;
        let n = params.fft_size;
        let bins = params.bins();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
        // Periodic Hann.
        let window: Vec<f32> = (0..n)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
            .collect();
        let norm = 2.0 / window.iter().sum::<f32>();
        let fft_scratch = fft.make_scratch_vec();
        let keep = params.harmonic_len;
        let spare = (0..keep)
            .map(|_| Slot {
                mag: vec![0.0; bins],
                p_est: vec![0.0; bins],
            })
            .collect();
        Ok(Self {
            fft,
            window,
            norm,
            ring: vec![0.0; n],
            write: 0,
            filled: 0,
            since_hop: 0,
            frames: 0,
            fft_in: vec![0.0; n],
            fft_out: vec![Complex::default(); bins],
            fft_scratch,
            history: VecDeque::with_capacity(keep),
            spare,
            time_win: vec![0.0; bins * params.harmonic_len],
            freq_win: vec![0.0; params.percussive_len],
            h_est: vec![0.0; bins],
            out_p: vec![0.0; bins],
            out_h: vec![0.0; bins],
            out_r: vec![0.0; bins],
            params,
        })
    }

    pub fn params(&self) -> &HpssParams {
        &self.params
    }

    /// How many frames a [`CentredFrame`] trails the newest frame.
    pub fn lookahead(&self) -> usize {
        self.params.harmonic_len / 2
    }

    /// Feeds samples (mono). Calls `on_event` for every frame completed by this block, in order.
    pub fn push(&mut self, samples: &[f32], mut on_event: impl FnMut(HpssEvent<'_>)) {
        let n = self.params.fft_size;
        for &s in samples {
            self.ring[self.write] = s;
            self.write = (self.write + 1) % n;
            if self.filled < n {
                self.filled += 1;
            }
            self.since_hop += 1;
            // First frame once the window is full, then one per hop.
            if self.filled == n && (self.frames == 0 || self.since_hop >= self.params.hop) {
                self.since_hop = 0;
                self.analyse(&mut on_event);
            }
        }
    }

    fn analyse(&mut self, on_event: &mut impl FnMut(HpssEvent<'_>)) {
        let n = self.params.fft_size;
        // Unroll the ring (oldest first) and window it.
        for i in 0..n {
            self.fft_in[i] = self.ring[(self.write + i) % n] * self.window[i];
        }
        self.fft
            .process_with_scratch(&mut self.fft_in, &mut self.fft_out, &mut self.fft_scratch)
            .expect("buffer sizes come from the plan");

        let l = self.params.harmonic_len;
        let (power, margin) = (self.params.power, self.params.margin);

        // Fast path's harmonic estimate: median over the previous frames only (none yet → 0, all percussive).
        let have = self.history.len();
        if have == 0 {
            self.h_est.fill(0.0);
        } else {
            for (b, h) in self.h_est.iter_mut().enumerate() {
                *h = self.time_win[b * l + have / 2];
            }
        }

        // Slide the window: drop the oldest frame, add the new one.
        let mut slot = if have == l {
            let old = self.history.pop_front().expect("history is full");
            for (b, v) in old.mag.iter().enumerate() {
                sorted_remove(&mut self.time_win[b * l..][..have], *v);
            }
            old
        } else {
            self.spare.pop().expect("one spare per history place")
        };
        let have = self.history.len();
        for (m, c) in slot.mag.iter_mut().zip(&self.fft_out) {
            *m = c.norm() * self.norm;
        }
        freq_median(
            &slot.mag,
            self.params.percussive_len,
            &mut self.freq_win,
            &mut slot.p_est,
        );
        for (b, v) in slot.mag.iter().enumerate() {
            sorted_insert(&mut self.time_win[b * l..][..have + 1], *v);
        }
        self.history.push_back(slot);
        let index = self.frames;
        self.frames += 1;

        {
            let cur = self.history.back().expect("just pushed");
            for (((o, mag), pe), he) in self
                .out_p
                .iter_mut()
                .zip(&cur.mag)
                .zip(&cur.p_est)
                .zip(&self.h_est)
            {
                *o = mag * mask_p(*pe, *he, power, margin);
            }
            on_event(HpssEvent::Fast(FastFrame {
                index,
                magnitude: &cur.mag,
                percussive: &self.out_p,
            }));
        }

        // Centred path: once `harmonic_len` frames are in, split the middle one.
        if self.history.len() == l {
            for (b, h) in self.h_est.iter_mut().enumerate() {
                *h = self.time_win[b * l + l / 2];
            }
            let centre = &self.history[l / 2];
            for b in 0..centre.mag.len() {
                let (pe, he, mag) = (centre.p_est[b], self.h_est[b], centre.mag[b]);
                let (mp, mh) = (mask_p(pe, he, power, margin), mask_h(pe, he, power, margin));
                // Residual as the remainder, so the three parts always add up to the magnitude.
                let (vp, vh) = (mag * mp, mag * mh);
                self.out_p[b] = vp;
                self.out_h[b] = vh;
                self.out_r[b] = (mag - vp - vh).max(0.0);
            }
            on_event(HpssEvent::Centred(CentredFrame {
                index: index - (l / 2) as u64,
                magnitude: &centre.mag,
                percussive: &self.out_p,
                harmonic: &self.out_h,
                residual: &self.out_r,
            }));
        }
    }
}

/// `x^power`, with the usual power 2 as a plain multiply (powf dominates the mask cost otherwise).
#[inline]
fn pw(x: f32, power: f32) -> f32 {
    if power == 2.0 {
        x * x
    } else {
        x.powf(power)
    }
}

/// Soft percussive mask with margin: P^p / ((βH)^p + P^p).
fn mask_p(p_est: f32, h_est: f32, power: f32, margin: f32) -> f32 {
    let p = pw(p_est, power);
    p / (pw(margin * h_est, power) + p + EPS)
}

/// Soft harmonic mask with margin: H^p / (H^p + (βP)^p).
fn mask_h(p_est: f32, h_est: f32, power: f32, margin: f32) -> f32 {
    let h = pw(h_est, power);
    h / (h + pw(margin * p_est, power) + EPS)
}

/// Inserts `v` into `win[..len - 1]` (sorted), keeping `win[..len]` sorted.
fn sorted_insert(win: &mut [f32], v: f32) {
    let len = win.len();
    let at = win[..len - 1].partition_point(|x| x.total_cmp(&v).is_lt());
    win.copy_within(at..len - 1, at + 1);
    win[at] = v;
}

/// Removes one `v` from the sorted `win`; `win[..len - 1]` stays sorted.
fn sorted_remove(win: &mut [f32], v: f32) {
    let at = win.partition_point(|x| x.total_cmp(&v).is_lt());
    debug_assert!(
        at < win.len() && win[at].total_cmp(&v).is_eq(),
        "value not in window"
    );
    win.copy_within(at + 1.., at);
}

/// Median of `mag` across `len` bins around each bin (window clipped at the edges), sliding one bin at a time.
fn freq_median(mag: &[f32], len: usize, win: &mut [f32], out: &mut [f32]) {
    let n = mag.len();
    let half = len / 2;
    let mut count = 0;
    for v in &mag[..(half + 1).min(n)] {
        count += 1;
        sorted_insert(&mut win[..count], *v);
    }
    for (b, o) in out.iter_mut().enumerate() {
        *o = win[count / 2];
        // Move to b + 1: bin b - half goes out, bin b + 1 + half comes in.
        if b >= half {
            sorted_remove(&mut win[..count], mag[b - half]);
            count -= 1;
        }
        if b + 1 + half < n {
            count += 1;
            sorted_insert(&mut win[..count], mag[b + 1 + half]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn params() -> HpssParams {
        HpssParams {
            sample_rate: SR,
            ..HpssParams::default()
        }
    }

    fn sine(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
        let n = (SR as f32 * secs) as usize;
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / SR as f32).sin())
            .collect()
    }

    /// One-sample clicks every `every` seconds, first at `first`.
    fn clicks(secs: f32, first: f32, every: f32) -> Vec<f32> {
        let mut v = vec![0.0; (SR as f32 * secs) as usize];
        let mut t = first;
        while ((t * SR as f32) as usize) < v.len() {
            v[(t * SR as f32) as usize] = 1.0;
            t += every;
        }
        v
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    #[derive(Default)]
    struct Totals {
        fast: usize,
        centred: usize,
        fast_p: Vec<f32>,
        c_p: f32,
        c_h: f32,
        c_r: f32,
        c_mag: f32,
        indices: Vec<u64>,
    }

    fn run(h: &mut Hpss, x: &[f32], chunk: usize) -> Totals {
        let mut t = Totals::default();
        for block in x.chunks(chunk) {
            h.push(block, |e| match e {
                HpssEvent::Fast(f) => {
                    t.fast += 1;
                    t.fast_p.push(energy(f.percussive));
                }
                HpssEvent::Centred(c) => {
                    t.centred += 1;
                    t.indices.push(c.index);
                    t.c_p += energy(c.percussive);
                    t.c_h += energy(c.harmonic);
                    t.c_r += energy(c.residual);
                    t.c_mag += energy(c.magnitude);
                }
            });
        }
        t
    }

    #[test]
    fn rejects_bad_params() {
        let bad = |f: fn(&mut HpssParams)| {
            let mut p = params();
            f(&mut p);
            p.validate().unwrap_err()
        };
        assert_eq!(bad(|p| p.hop = 0), ParamError::Hop);
        assert_eq!(bad(|p| p.hop = 4096), ParamError::Hop);
        assert_eq!(bad(|p| p.harmonic_len = 16), ParamError::HarmonicLen);
        assert_eq!(bad(|p| p.percussive_len = 1), ParamError::PercussiveLen);
        assert_eq!(bad(|p| p.margin = 0.5), ParamError::Margin);
        assert_eq!(bad(|p| p.power = 0.0), ParamError::Power);
        assert!(params().validate().is_ok());
    }

    #[test]
    fn full_scale_sine_reads_about_one() {
        let mut h = Hpss::new(params()).unwrap();
        let bin = 40; // exactly on a bin centre: no scalloping
        let freq = bin as f32 * params().bin_hz();
        let mut peak = 0.0f32;
        h.push(&sine(freq, 0.2, 1.0), |e| {
            if let HpssEvent::Fast(f) = e {
                peak = f.magnitude[bin];
            }
        });
        assert!((peak - 1.0).abs() < 0.01, "peak {peak}");
    }

    #[test]
    fn frame_count_latency_and_order() {
        let p = params();
        let mut h = Hpss::new(p.clone()).unwrap();
        let x = vec![0.0; p.fft_size + 99 * p.hop];
        let t = run(&mut h, &x, 1000);
        assert_eq!(t.fast, 100);
        assert_eq!(h.lookahead(), 8);
        assert_eq!(t.centred, 100 - 16);
        assert_eq!(t.indices.first(), Some(&8));
        assert!(t.indices.windows(2).all(|w| w[1] == w[0] + 1));
    }

    #[test]
    fn block_size_does_not_change_results() {
        let x: Vec<f32> = sine(330.0, 0.5, 0.5)
            .iter()
            .zip(clicks(0.5, 0.1, 0.12))
            .map(|(a, b)| a + b)
            .collect();
        let a = run(&mut Hpss::new(params()).unwrap(), &x, 4096);
        let b = run(&mut Hpss::new(params()).unwrap(), &x, 37);
        assert_eq!(a.fast, b.fast);
        assert_eq!(a.fast_p, b.fast_p);
        assert_eq!((a.c_p, a.c_h, a.c_r), (b.c_p, b.c_h, b.c_r));
    }

    #[test]
    fn steady_tone_is_harmonic() {
        let t = run(
            &mut Hpss::new(params()).unwrap(),
            &sine(220.0, 1.0, 0.5),
            512,
        );
        assert!(
            t.c_h > 50.0 * t.c_p,
            "harmonic {} vs percussive {}",
            t.c_h,
            t.c_p
        );
    }

    #[test]
    fn clicks_are_percussive_on_the_fast_path() {
        let p = params();
        let x = clicks(1.0, 0.25, 0.25);
        let t = run(&mut Hpss::new(p.clone()).unwrap(), &x, 512);
        // The frame whose newest hop contains the click: percussive energy far above the quiet frames.
        let loudest = t.fast_p.iter().cloned().fold(0.0, f32::max);
        let quiet = t.fast_p.iter().filter(|e| **e < loudest * 1e-3).count();
        assert!(loudest > 0.0);
        assert!(quiet > t.fast / 2, "most frames should be silent");
        // Centred split of a click train: mostly percussive.
        assert!(
            t.c_p > 5.0 * t.c_h,
            "percussive {} vs harmonic {}",
            t.c_p,
            t.c_h
        );
    }

    #[test]
    fn click_detected_within_one_hop_of_arrival() {
        let p = params();
        let at = p.fft_size + 10 * p.hop + 17; // arrives after frame 10's window, during the hop before frame 11
        let mut x = vec![0.0; p.fft_size + 20 * p.hop];
        x[at] = 1.0;
        let t = run(&mut Hpss::new(p.clone()).unwrap(), &x, 256);
        let first_hit = t.fast_p.iter().position(|e| *e > 1e-6).unwrap();
        assert_eq!(
            first_hit, 11,
            "fast path must see the click in the very next frame"
        );
    }

    #[test]
    fn parts_add_up_to_the_magnitude() {
        let x: Vec<f32> = sine(110.0, 0.6, 0.4)
            .iter()
            .zip(clicks(0.6, 0.05, 0.1))
            .map(|(a, b)| a + b)
            .collect();
        let mut h = Hpss::new(params()).unwrap();
        h.push(&x, |e| {
            if let HpssEvent::Centred(c) = e {
                for (b, mag) in c.magnitude.iter().enumerate() {
                    let sum = c.percussive[b] + c.harmonic[b] + c.residual[b];
                    assert!((sum - mag).abs() <= 1e-4 * mag.max(1e-3), "bin {b}");
                    assert!(c.residual[b] >= 0.0);
                }
            }
        });
    }

    #[test]
    fn margin_one_leaves_no_residual() {
        let p = HpssParams {
            margin: 1.0,
            ..params()
        };
        let x: Vec<f32> = sine(440.0, 0.4, 0.3)
            .iter()
            .zip(clicks(0.4, 0.05, 0.1))
            .map(|(a, b)| a + b)
            .collect();
        let t = run(&mut Hpss::new(p).unwrap(), &x, 1024);
        assert!(t.c_r < 1e-6 * t.c_mag, "residual {} of {}", t.c_r, t.c_mag);
    }

    #[test]
    fn silence_gives_zeros_not_nan() {
        let p = params();
        let mut h = Hpss::new(p.clone()).unwrap();
        h.push(&vec![0.0; p.fft_size * 4], |e| match e {
            HpssEvent::Fast(f) => assert!(f.percussive.iter().all(|v| *v == 0.0)),
            HpssEvent::Centred(c) => {
                assert!(c
                    .harmonic
                    .iter()
                    .chain(c.residual)
                    .all(|v| v.is_finite() && *v == 0.0))
            }
        });
    }
}
