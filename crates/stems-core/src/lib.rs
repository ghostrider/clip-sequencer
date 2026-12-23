//! Pure stem-analysis core (M30, scaffold). Turns blocks of audio samples into per-stem control signals
//! (kick, snare, hats, bass, melodic, vocal presence, texture) via harmonic/percussive source separation (HPSS).
//! No IO, no clock, no threads: the app feeds samples in and sends the resulting values out over OSC.
//!
//! Design: "Real-time HPSS stem analyser for VJ control" (design doc, 2026-12-19). Nothing here produces audio;
//! only numbers leave this crate.

use serde::{Deserialize, Serialize};

pub mod detect;
mod features;
mod hpss;
mod sorted;
pub mod waveform;

pub use features::{BeatGrid, FeatureParams, OnsetParams, StemAnalyser, StemFrame, StemSettings};
pub use hpss::{CentredFrame, FastFrame, Hpss, HpssEvent, ParamError};

/// Number of [`Stem`]s.
pub const STEM_COUNT: usize = 6;

/// STFT and HPSS settings. The defaults are the design's starting values, to be tuned on test material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HpssParams {
    /// Sample rate of the analysed signal in Hz.
    pub sample_rate: u32,
    /// FFT window length in samples (Hann window).
    pub fft_size: usize,
    /// Hop between frames in samples.
    pub hop: usize,
    /// Median length across time (frames) for the harmonic estimate.
    pub harmonic_len: usize,
    /// Median length across frequency (bins) for the percussive estimate.
    pub percussive_len: usize,
    /// Soft-mask exponent.
    pub power: f32,
    /// Margin between the classes; 1.0 = no residual class.
    pub margin: f32,
}

impl Default for HpssParams {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            fft_size: 2048,
            hop: 256,
            harmonic_len: 17,
            percussive_len: 17,
            power: 2.0,
            margin: 2.0,
        }
    }
}

impl HpssParams {
    /// Frames per second the analysis produces.
    pub fn frame_rate(&self) -> f32 {
        self.sample_rate as f32 / self.hop as f32
    }

    /// Width of one FFT bin in Hz.
    pub fn bin_hz(&self) -> f32 {
        self.sample_rate as f32 / self.fft_size as f32
    }
}

/// Which HPSS component a pseudo-stem is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Percussive,
    Harmonic,
    Residual,
}

/// The pseudo-stems the analyser reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stem {
    Kick,
    Snare,
    Hats,
    Bass,
    Melodic,
    Texture,
}

impl Stem {
    /// All stems, in the order of [`StemFrame`]'s arrays.
    pub const ALL: [Stem; STEM_COUNT] = [
        Stem::Kick,
        Stem::Snare,
        Stem::Hats,
        Stem::Bass,
        Stem::Melodic,
        Stem::Texture,
    ];

    /// Position in [`Stem::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// Lower-case name, as used in OSC addresses and CSV headers.
    pub fn name(self) -> &'static str {
        match self {
            Stem::Kick => "kick",
            Stem::Snare => "snare",
            Stem::Hats => "hats",
            Stem::Bass => "bass",
            Stem::Melodic => "melodic",
            Stem::Texture => "texture",
        }
    }
}

/// A pseudo-stem: one HPSS component restricted to a frequency band.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemBand {
    pub stem: Stem,
    pub component: Component,
    pub low_hz: f32,
    pub high_hz: f32,
}

/// The design's starting bands (tuned later; vocal presence needs mid/side and is not a plain band).
pub fn default_bands() -> Vec<StemBand> {
    use Component::*;
    use Stem::*;
    let b = |stem, component, low_hz, high_hz| StemBand {
        stem,
        component,
        low_hz,
        high_hz,
    };
    vec![
        b(Kick, Percussive, 40.0, 120.0),
        b(Snare, Percussive, 800.0, 5_000.0),
        b(Hats, Percussive, 6_000.0, 16_000.0),
        b(Bass, Harmonic, 30.0, 200.0),
        b(Melodic, Harmonic, 200.0, 8_000.0),
        b(Texture, Residual, 3_000.0, 16_000.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_params_match_design() {
        let p = HpssParams::default();
        assert_eq!(p.frame_rate(), 187.5);
        assert!((p.bin_hz() - 23.4375).abs() < 1e-6);
    }

    #[test]
    fn bands_are_ordered_and_below_nyquist() {
        let nyquist = HpssParams::default().sample_rate as f32 / 2.0;
        for b in default_bands() {
            assert!(b.low_hz < b.high_hz, "{:?}", b.stem);
            assert!(b.high_hz <= nyquist, "{:?}", b.stem);
        }
    }
}
