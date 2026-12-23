//! Automatic annotation of a track for the stem tagger and the track library (`detected.json`, SPEC §17): the
//! fitted beat phase, a reference kick per beat, the analyser's kick / snare / hats triggers and the track structure.
//! Moved from the `tune` example unchanged (it now calls this); pure: samples in, data out.
//!
//! The tempo must be given (constant, as in most dance music); the beat phase is fitted from the raw 40–120 Hz energy.

use std::f32::consts::PI;
use std::fmt::Write as _;
use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

use crate::{BeatGrid, FeatureParams, ParamError, Stem, StemAnalyser, STEM_COUNT};

/// A beat "has a kick" when the raw 40–120 Hz energy rises by at least this much around it.
pub const KICK_RISE_DB: f32 = 6.0;

/// What [`detect`] works on.
struct Track<'a> {
    bpm: f64,
    phase: f64,
    sample_rate: u32,
    mono: &'a [f32],
    /// Beat times and whether each has a kick.
    beats: Vec<(f64, bool)>,
}

/// Each detector's median delay (seconds), already taken out of its trigger times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delays {
    pub kick: f64,
    pub snare: f64,
    pub hats: f64,
}

/// The automatic annotation of one track (`detected.json`, version 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub bpm: f64,
    /// Time of the first beat (the fitted phase).
    pub beat_s: f64,
    pub delay_s: Delays,
    /// Beats where the raw kick band rises by [`KICK_RISE_DB`].
    pub reference_kicks: Vec<f64>,
    pub kick: Vec<f64>,
    /// Kick triggers with the beat gate on.
    pub kick_gated: Vec<f64>,
    pub snare: Vec<f64>,
    pub hats: Vec<f64>,
    pub structure: Vec<Section>,
}

/// Detects everything `detected.json` holds, for mono samples at `sample_rate` and the track's tempo `bpm`.
pub fn detect(mono: &[f32], sample_rate: u32, bpm: f64) -> Result<Detection, ParamError> {
    let (phase, beats) = kick_reference(mono, sample_rate, bpm);
    let t = Track {
        bpm,
        phase,
        sample_rate,
        mono,
        beats,
    };
    let plain = triggers(&t, false)?;
    let gated = triggers(&t, true)?;
    let half = 30.0 / t.bpm;
    let d = [
        median_delay(&t, &plain[0], t.phase),
        median_delay(&t, &plain[1], t.phase),
        median_delay(&t, &plain[2], t.phase + half),
    ];
    let shift = |v: &[f64], d: f64| v.iter().map(|x| x - d).collect::<Vec<_>>();
    Ok(Detection {
        bpm,
        beat_s: phase,
        delay_s: Delays {
            kick: d[0],
            snare: d[1],
            hats: d[2],
        },
        reference_kicks: t.beats.iter().filter(|b| b.1).map(|b| b.0).collect(),
        kick: shift(&plain[0], d[0]),
        kick_gated: shift(&gated[0], d[0]),
        snare: shift(&plain[1], d[1]),
        hats: shift(&plain[2], d[2]),
        structure: structure(&t)?,
    })
}

impl Detection {
    /// `detected.json` as the `tune` example has always written it (times to 0.1 ms, sections to 1 ms).
    pub fn to_json(&self) -> String {
        let list = |v: &[f64]| {
            v.iter()
                .map(|x| format!("{x:.4}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut s = String::new();
        let _ = write!(
            s,
            "{{\n  \"version\": 1,\n  \"bpm\": {},\n  \"beat_s\": {:.4},\n  \"delay_s\": {{\"kick\": {:.4}, \"snare\": {:.4}, \"hats\": {:.4}}},\n  \"reference_kicks\": [{}],\n  \"kick\": [{}],\n  \"kick_gated\": [{}],\n  \"snare\": [{}],\n  \"hats\": [{}],\n  \"structure\": [{}]\n}}\n",
            self.bpm,
            self.beat_s,
            self.delay_s.kick,
            self.delay_s.snare,
            self.delay_s.hats,
            list(&self.reference_kicks),
            list(&self.kick),
            list(&self.kick_gated),
            list(&self.snare),
            list(&self.hats),
            self.structure
                .iter()
                .map(|s| format!(
                    "{{\"start_s\": {:.3}, \"end_s\": {:.3}, \"bars\": {}, \"label\": \"{}\"}}",
                    s.start_s, s.end_s, s.bars, s.label
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
        s
    }
}

/// Beat phase (the one with the largest summed 40–120 Hz rise), then the beats and whether the raw energy rises by
/// [`KICK_RISE_DB`] at each (max over −10..+50 ms against min over −60..−15 ms).
pub fn kick_reference(x: &[f32], sr: u32, bpm: f64) -> (f64, Vec<(f64, bool)>) {
    const N: usize = 1024;
    const HOP: usize = 128;
    let fft: Arc<dyn RealToComplex<f32>> = RealFftPlanner::new().plan_fft_forward(N);
    let win: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos())
        .collect();
    let bin_hz = sr as f32 / N as f32;
    let (lo, hi) = ((40.0 / bin_hz).ceil() as usize, (120.0 / bin_hz) as usize);
    let mut buf = fft.make_input_vec();
    let mut out = fft.make_output_vec();
    let mut db = Vec::new();
    let mut i = 0;
    while i + N <= x.len() {
        for (k, b) in buf.iter_mut().enumerate() {
            *b = x[i + k] * win[k];
        }
        fft.process(&mut buf, &mut out).expect("fft");
        let e: f32 = out[lo..=hi].iter().map(|c| c.norm_sqr()).sum();
        db.push(10.0 * (e + 1e-12).log10());
        i += HOP;
    }
    // Frame f covers samples f*HOP .. f*HOP+N; its centre is the time it stands for.
    let frame_of = |t: f64| ((t * sr as f64 - N as f64 / 2.0) / HOP as f64).round() as i64;
    let ms = |m: f64| (m / 1000.0 * sr as f64 / HOP as f64).round() as i64;
    let period = 60.0 / bpm;
    let dur = x.len() as f64 / sr as f64;
    let rise = |t: f64| {
        let c = frame_of(t);
        let range = |a: i64, b: i64| {
            (c + a..=c + b)
                .filter(|&f| f >= 0 && (f as usize) < db.len())
                .map(|f| db[f as usize])
        };
        let peak = range(ms(-10.0), ms(50.0)).fold(f32::NEG_INFINITY, f32::max);
        let before = range(ms(-60.0), ms(-15.0)).fold(f32::INFINITY, f32::min);
        (peak - before, peak)
    };
    let beats_at = |ph: f64| {
        let mut v = Vec::new();
        let mut t = ph;
        while t < dur {
            v.push(t);
            t += period;
        }
        v
    };
    // Phase in 1 ms steps: the most summed rise (clamped at 0) on the grid.
    let mut best = (f32::NEG_INFINITY, 0.0);
    let mut ph = 0.0;
    while ph < period {
        let s: f32 = beats_at(ph).iter().map(|&t| rise(t).0.max(0.0)).sum();
        if s > best.0 {
            best = (s, ph);
        }
        ph += 0.001;
    }
    let beats = beats_at(best.1)
        .into_iter()
        .map(|t| {
            let (r, peak) = rise(t);
            (t, r >= KICK_RISE_DB && peak > -60.0)
        })
        .collect();
    (best.1, beats)
}

/// Kick, snare and hats trigger times of the analyser on a track (reporting frames), with or without the beat gate.
fn triggers(t: &Track, gate: bool) -> Result<[Vec<f64>; 3], ParamError> {
    let mut p = FeatureParams::default();
    p.hpss.sample_rate = t.sample_rate;
    p.beat_gate = gate;
    let mut a = StemAnalyser::new(p)?;
    a.set_beat_grid(Some(BeatGrid {
        beat_s: t.phase,
        period_s: 60.0 / t.bpm,
    }));
    let mut trig: [Vec<f64>; 3] = Default::default();
    for block in t.mono.chunks(512) {
        a.push(block, |f| {
            for (k, s) in [Stem::Kick, Stem::Snare, Stem::Hats].iter().enumerate() {
                if f.onset[s.index()].is_some() {
                    trig[k].push(f.time_s);
                }
            }
        });
    }
    Ok(trig)
}

/// Median offset of trigger times from the nearest beat (within 60 ms): the detector's delay.
fn median_delay(t: &Track, v: &[f64], phase: f64) -> f64 {
    let period = 60.0 / t.bpm;
    let mut e: Vec<f64> = v
        .iter()
        .map(|&x| {
            let r = (x - phase).rem_euclid(period);
            if r > period / 2.0 {
                r - period
            } else {
                r
            }
        })
        .filter(|e| e.abs() < 0.06)
        .collect();
    e.sort_by(f64::total_cmp);
    e.get(e.len() / 2).copied().unwrap_or(0.0)
}

/// One section of a track's structure.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub start_s: f64,
    pub end_s: f64,
    pub bars: usize,
    pub label: &'static str,
}

/// Track structure from the analyser, on the beat grid (prototype, `tune … detected`):
/// 1. Per beat: mean envelope (dB) of every stem, whether the beat has a kick (reference), snare and hats triggers.
/// 2. Downbeat: the bar phase whose bar starts show the most change (sections start on the 1).
/// 3. Boundaries: bars where the 4 bars before differ most from the 4 bars after (novelty peaks), at least 4 bars apart.
/// 4. Labels by rules: `main` (kick, bass and full level), `break` (no kick, between mains), `build` (rising
///    snare/hats/texture leading into a main), `intro`/`outro` (before the first / after the last main), `groove`
///    (kick, not full).
fn structure(t: &Track) -> Result<Vec<Section>, ParamError> {
    let period = 60.0 / t.bpm;
    let first = t.beats[0].0;
    let nb = t.beats.len();
    let mut sum = vec![[0f64; STEM_COUNT]; nb];
    let mut cnt = vec![0usize; nb];
    let mut snare = vec![0f64; nb];
    let mut hats = vec![0f64; nb];
    let mut p = FeatureParams::default();
    p.hpss.sample_rate = t.sample_rate;
    let mut a = StemAnalyser::new(p)?;
    for block in t.mono.chunks(512) {
        a.push(block, |f| {
            let i = ((f.time_s - first) / period).floor();
            if i < 0.0 || i as usize >= nb {
                return;
            }
            let i = i as usize;
            for (k, v) in f.env_db.iter().enumerate() {
                sum[i][k] += v.max(-90.0) as f64;
            }
            cnt[i] += 1;
            snare[i] += f.onset[Stem::Snare.index()].is_some() as u8 as f64;
            hats[i] += f.onset[Stem::Hats.index()].is_some() as u8 as f64;
        });
    }
    // Feature vector per beat: stem levels in dB, kick presence worth 12 dB.
    let feat: Vec<Vec<f64>> = (0..nb)
        .map(|i| {
            let n = cnt[i].max(1) as f64;
            let mut v: Vec<f64> = sum[i].iter().map(|s| s / n).collect();
            v.push(if t.beats[i].1 { 12.0 } else { 0.0 });
            v
        })
        .collect();
    let mean = |a: usize, b: usize| {
        let mut m = vec![0.0; feat[0].len()];
        for f in &feat[a..b] {
            for (x, y) in m.iter_mut().zip(f) {
                *x += y / (b - a) as f64;
            }
        }
        m
    };
    let dist = |x: &[f64], y: &[f64]| {
        x.iter()
            .zip(y)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    // Novelty at beat i: 16 beats before vs 16 after.
    let w = 16;
    let novelty: Vec<f64> = (0..nb)
        .map(|i| {
            if i < w || i + w > nb {
                0.0
            } else {
                dist(&mean(i - w, i), &mean(i, i + w))
            }
        })
        .collect();
    // Downbeat: the first beat of the grid. DJ tracks start on a bar; on the tagged tracks this was right every
    // time, while picking the phase with the most novelty was not (the 16-beat novelty barely differs between
    // neighbouring beats). The snare/clap triggers fire on every beat, so they do not show the backbeat either.
    let phase = 0;
    // Bars from the downbeat; the beats before it join the first bar.
    let bar_starts: Vec<usize> = std::iter::once(0)
        .chain((phase..nb).step_by(4).filter(|&i| i > 0))
        .collect();
    let nbars = bar_starts.len();
    let bn: Vec<f64> = bar_starts.iter().map(|&i| novelty[i]).collect();
    let mu = bn.iter().sum::<f64>() / nbars as f64;
    let sd = (bn.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / nbars as f64).sqrt();
    // Phrases of 4 bars: the phase with the most novelty at its starts. Boundaries only there, where the novelty
    // is clearly above average.
    let pp = (0..4)
        .max_by(|&a, &b| {
            let s = |o: usize| {
                (1..nbars)
                    .filter(|b| b % 4 == o)
                    .map(|b| bn[b])
                    .sum::<f64>()
            };
            s(a).total_cmp(&s(b))
        })
        .unwrap_or(0);
    let mut cuts: Vec<usize> = std::iter::once(0)
        .chain((1..nbars).filter(|&b| b % 4 == pp && b + 2 <= nbars && bn[b] >= mu + 0.5 * sd))
        .chain(std::iter::once(nbars))
        .collect();
    cuts.dedup();
    // Section stats.
    let beat_of_bar = |b: usize| if b < nbars { bar_starts[b] } else { nb };
    let loud = |f: &[f64]| {
        10.0 * f[..STEM_COUNT]
            .iter()
            .map(|d| 10f64.powf(d / 10.0))
            .sum::<f64>()
            .log10()
    };
    // References: the loudest sections of at least 4 bars.
    let spans: Vec<(usize, usize)> = cuts
        .windows(2)
        .map(|c| (beat_of_bar(c[0]), beat_of_bar(c[1])))
        .collect();
    let best = |f: &dyn Fn(&[f64]) -> f64| {
        spans
            .iter()
            .filter(|(a, b)| b - a >= 16)
            .map(|&(a, b)| f(&mean(a, b)))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let ref_loud = best(&|m| loud(m));
    let ref_bass = best(&|m| m[Stem::Bass.index()]);
    struct S {
        a: usize,
        b: usize,
        kick: bool,
        full: bool,
        rising: bool,
    }
    let secs: Vec<S> = spans
        .iter()
        .map(|&(a, b)| {
            let m = mean(a, b);
            let kick = t.beats[a..b].iter().filter(|x| x.1).count() * 2 >= b - a;
            let full =
                kick && loud(&m) >= ref_loud - 3.0 && m[Stem::Bass.index()] >= ref_bass - 6.0;
            // Rising: the last quarter louder in snare/hats/texture than the first, or many more snare triggers.
            let q = ((b - a) / 4).max(1);
            let top = |x: usize, y: usize| {
                let m = mean(x, y);
                (m[Stem::Snare.index()] + m[Stem::Hats.index()] + m[Stem::Texture.index()]) / 3.0
            };
            let rate = |x: usize, y: usize| snare[x..y].iter().sum::<f64>() / (y - x) as f64;
            let rising =
                top(b - q, b) - top(a, a + q) > 4.0 || rate(b - q, b) > 2.0 * rate(a, a + q) + 0.5;
            S {
                a,
                b,
                kick,
                full,
                rising,
            }
        })
        .collect();
    let first_full = secs.iter().position(|s| s.full);
    let last_full = secs.iter().rposition(|s| s.full);
    let out = secs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let next_full = secs.get(i + 1).is_some_and(|n| n.full);
            let label = match (first_full, last_full) {
                (Some(f), _) if i < f => {
                    if s.rising && next_full {
                        "build"
                    } else {
                        "intro"
                    }
                }
                (_, Some(l)) if i > l => "outro",
                (None, None) => "intro",
                _ if s.full => "main",
                _ if s.rising && next_full => "build",
                _ if !s.kick => "break",
                _ => "groove",
            };
            let time = |k: usize| {
                if k < nb {
                    t.beats[k].0
                } else {
                    t.beats[nb - 1].0 + period
                }
            };
            Section {
                start_s: if i == 0 { 0.0 } else { time(s.a) },
                end_s: time(s.b),
                bars: (s.b - s.a + 2) / 4,
                label,
            }
        })
        .collect::<Vec<_>>();
    // Neighbours with the same label are one section.
    let mut merged: Vec<Section> = Vec::new();
    for x in out {
        match merged.last_mut() {
            Some(m) if m.label == x.label => {
                m.end_s = x.end_s;
                m.bars += x.bars;
            }
            _ => merged.push(x),
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 60 Hz kick-like bursts (60 ms, decaying) on every beat at 120 BPM, starting at 0.25 s, over 20 s.
    fn kicks(sr: u32) -> Vec<f32> {
        let n = sr as usize * 20;
        let mut x = vec![0f32; n];
        let mut t = 0.25;
        while t < 19.5 {
            let s0 = (t * sr as f64) as usize;
            for k in 0..(0.06 * sr as f64) as usize {
                let a = (-(k as f32) / (0.015 * sr as f32)).exp();
                x[s0 + k] += 0.8 * a * (2.0 * PI * 60.0 * k as f32 / sr as f32).sin();
            }
            t += 0.5;
        }
        x
    }

    #[test]
    fn finds_the_beat_phase_and_the_kicks() {
        let sr = 44100;
        let d = detect(&kicks(sr), sr, 120.0).unwrap();
        // The rise is measured over −10..+50 ms around a beat: a clean burst fits anywhere in that window.
        assert!(d.beat_s > 0.19 && d.beat_s <= 0.26, "phase {}", d.beat_s);
        assert!(
            d.reference_kicks.len() >= 36,
            "{} reference kicks",
            d.reference_kicks.len()
        );
        assert!(!d.structure.is_empty());
        let j = d.to_json();
        assert!(
            j.starts_with("{\n  \"version\": 1,\n  \"bpm\": 120,"),
            "{}",
            &j[..60]
        );
        assert!(j.ends_with("]\n}\n"));
    }
}
