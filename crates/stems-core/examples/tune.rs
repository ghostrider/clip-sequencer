//! Scores the stem analyser on real tracks against a beat grid, for several parameter sets at once.
//!
//! `cargo run --release -p stems-core --example tune -- <grid.txt> [variant-filter | lab | clicks <out-dir> | detected]`
//!
//! `detected` writes `<name>.detected.json` next to each WAV: the fitted grid, the reference kicks and the
//! analyser's triggers, as the starting point and comparison lanes for the tagger (`tools/stem-tagger`).
//!
//! `grid.txt` has one track per line: `<bpm> <path.wav>` (lines starting with `#` are skipped). The tracks need a
//! constant tempo, like most dance music; the beat phase is fitted from the raw low-band energy.
//!
//! Reference for the kick, independent of HPSS: a beat "has a kick" when the raw 40–120 Hz energy rises by at
//! least [`KICK_RISE_DB`] around it. Scores per variant and track:
//! - kick: hits (a trigger within [`TOL_S`] of a beat with a kick), false (triggers anywhere else), missed
//!   (beats with a kick and no trigger); the detector's constant delay is taken out first (median error).
//! - snare/hats: triggers per beat and the share on the beat / on the off-beat (eighth after the beat).
//! - bass after kick: the bass level folded over the beat, peak in the first 150 ms minus its median: how much
//!   of the kick still shows in the bass.

use std::f32::consts::PI;
use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};
use stems_core::{BeatGrid, FeatureParams, Stem, StemAnalyser};

const TOL_S: f64 = 0.03;
const KICK_RISE_DB: f32 = 6.0;

struct Track {
    name: String,
    path: String,
    bpm: f64,
    phase: f64,
    sample_rate: u32,
    mono: Vec<f32>,
    /// Beat times and whether each has a kick.
    beats: Vec<(f64, bool)>,
}

type Variant = (&'static str, fn(&mut FeatureParams));

fn variants() -> Vec<Variant> {
    vec![
        ("default", |_| {}),
        ("nofloor", |p| p.onset_floor_db = 200.0),
        ("floor9", |p| p.onset_floor_db = 9.0),
        ("floor15", |p| p.onset_floor_db = 15.0),
        ("floor18", |p| p.onset_floor_db = 18.0),
        ("gap200", |p| set_gap(p, Stem::Kick, 200.0)),
        ("k2.5", |p| p.onset_k = 2.5),
        // Beat gate on, with the reference grid standing in for the MIDI clock.
        ("beat", |p| p.beat_gate = true),
        ("beat25", |p| {
            p.beat_gate = true;
            p.beat_window_ms = 25.0;
        }),
        ("beat60", |p| {
            p.beat_gate = true;
            p.beat_window_ms = 60.0;
        }),
        ("beat+0", |p| {
            p.beat_gate = true;
            p.beat_offset_ms = 0.0;
        }),
    ]
}

fn set_gap(p: &mut FeatureParams, stem: Stem, ms: f32) {
    if let Some(o) = p.stems[stem.index()].onset.as_mut() {
        o.min_gap_ms = ms;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let grid = args
        .next()
        .ok_or("usage: tune <grid.txt> [variant-filter]")?;
    let filter = args.next();
    let mut tracks = Vec::new();
    for line in std::fs::read_to_string(&grid)?.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (bpm, path) = line.split_once(' ').ok_or("line: <bpm> <path.wav>")?;
        tracks.push(load(path.trim(), bpm.parse()?)?);
    }
    for t in &tracks {
        let with = t.beats.iter().filter(|b| b.1).count();
        println!(
            "{}: {} BPM, beat at {:.3} s, {} beats, {} with a kick",
            t.name,
            t.bpm,
            t.phase,
            t.beats.len(),
            with
        );
    }
    if filter.as_deref() == Some("clicks") {
        return clicks(&tracks, &args.next().ok_or("clicks <out-dir>")?);
    }
    if filter.as_deref() == Some("detected") {
        return detected(&tracks);
    }
    if filter.as_deref() == Some("lab") {
        return lab(&tracks);
    }
    for (name, set) in variants() {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        println!("\n== {name}");
        println!(
            "{:<40} {:>5} {:>5} {:>5} {:>6} {:>6} | {:>5} {:>5} | {:>5} {:>5} | {:>5}",
            "track", "hit", "false", "miss", "prec", "recall", "sn/b", "on", "ht/b", "off", "bassK"
        );
        let mut tot = [0usize; 3];
        for t in &tracks {
            let mut p = FeatureParams::default();
            p.hpss.sample_rate = t.sample_rate;
            set(&mut p);
            let s = score(t, p)?;
            tot[0] += s.hit;
            tot[1] += s.false_;
            tot[2] += s.miss;
            println!(
                "{:<40} {:>5} {:>5} {:>5} {:>6.2} {:>6.2} | {:>5.2} {:>5.2} | {:>5.2} {:>5.2} | {:>5.2}",
                t.name.chars().take(40).collect::<String>(),
                s.hit,
                s.false_,
                s.miss,
                s.hit as f64 / (s.hit + s.false_).max(1) as f64,
                s.hit as f64 / (s.hit + s.miss).max(1) as f64,
                s.snare_per_beat,
                s.snare_on,
                s.hats_per_beat,
                s.hats_off,
                s.bass_kick
            );
        }
        println!(
            "{:<40} {:>5} {:>5} {:>5} {:>6.2} {:>6.2}",
            "all",
            tot[0],
            tot[1],
            tot[2],
            tot[0] as f64 / (tot[0] + tot[1]).max(1) as f64,
            tot[0] as f64 / (tot[0] + tot[2]).max(1) as f64
        );
    }
    Ok(())
}

struct Score {
    hit: usize,
    false_: usize,
    miss: usize,
    snare_per_beat: f64,
    snare_on: f64,
    hats_per_beat: f64,
    hats_off: f64,
    bass_kick: f32,
}

fn score(t: &Track, params: FeatureParams) -> Result<Score, Box<dyn std::error::Error>> {
    let mut a = StemAnalyser::new(params)?;
    a.set_beat_grid(Some(BeatGrid {
        beat_s: t.phase,
        period_s: 60.0 / t.bpm,
    }));
    let mut trig: [Vec<f64>; 3] = Default::default();
    let mut bass: Vec<(f64, f32)> = Vec::new();
    let look = a.lookahead();
    let hop_s = {
        let p = FeatureParams::default();
        p.hpss.hop as f64 / t.sample_rate as f64
    };
    for block in t.mono.chunks(512) {
        a.push(block, |f| {
            for (k, s) in [Stem::Kick, Stem::Snare, Stem::Hats].iter().enumerate() {
                if f.onset[s.index()].is_some() {
                    trig[k].push(f.time_s);
                }
            }
            // Harmonic stems trail by the lookahead.
            bass.push((f.time_s - look as f64 * hop_s, f.level[Stem::Bass.index()]));
        });
    }
    let period = 60.0 / t.bpm;
    let err = |x: f64, ph: f64| {
        let r = (x - ph).rem_euclid(period);
        if r > period / 2.0 {
            r - period
        } else {
            r
        }
    };
    let delay = |v: &[f64], ph: f64| {
        let mut e: Vec<f64> = v
            .iter()
            .map(|&x| err(x, ph))
            .filter(|e| e.abs() < 0.06)
            .collect();
        e.sort_by(f64::total_cmp);
        e.get(e.len() / 2).copied().unwrap_or(0.0)
    };

    // Kick: match triggers to beats.
    let d = delay(&trig[0], t.phase);
    let mut used = vec![false; t.beats.len()];
    let (mut hit, mut false_) = (0, 0);
    for &x in &trig[0] {
        let x = x - d;
        let i = ((x - t.beats[0].0) / period).round();
        let i = i.max(0.0) as usize;
        match t.beats.get(i) {
            Some(&(b, true)) if (x - b).abs() < TOL_S && !used[i] => {
                used[i] = true;
                hit += 1;
            }
            _ => false_ += 1,
        }
    }
    let miss = t
        .beats
        .iter()
        .zip(&used)
        .filter(|(b, u)| b.1 && !**u)
        .count();

    let beats = t.beats.len().max(1) as f64;
    let share = |v: &[f64], ph: f64| {
        let d = delay(v, ph);
        v.iter().filter(|&&x| err(x - d, ph).abs() < TOL_S).count() as f64 / v.len().max(1) as f64
    };
    // Bass folded over the beat, 10 ms bins, only on beats with a kick.
    let bins = (period / 0.01) as usize;
    let mut fold = vec![(0.0f32, 0usize); bins];
    for &(x, v) in &bass {
        let i = ((x - t.beats[0].0) / period).floor();
        if i < 0.0 || !t.beats.get(i as usize).is_some_and(|b| b.1) {
            continue;
        }
        let r = (x - t.beats[0].0).rem_euclid(period);
        let k = ((r / 0.01) as usize).min(bins - 1);
        fold[k].0 += v;
        fold[k].1 += 1;
    }
    let mut prof: Vec<f32> = fold.iter().map(|(s, n)| s / (*n).max(1) as f32).collect();
    let peak = prof[..15.min(bins)].iter().copied().fold(0.0, f32::max);
    prof.sort_by(f32::total_cmp);
    let bass_kick = peak - prof[bins / 2];

    Ok(Score {
        hit,
        false_,
        miss,
        snare_per_beat: trig[1].len() as f64 / beats,
        snare_on: share(&trig[1], t.phase),
        hats_per_beat: trig[2].len() as f64 / beats,
        hats_off: share(&trig[2], t.phase + period / 2.0),
        bass_kick,
    })
}

fn load(path: &str, bpm: f64) -> Result<Track, Box<dyn std::error::Error>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let ch = spec.channels as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let mono: Vec<f32> = samples
        .chunks(ch)
        .map(|c| c.iter().sum::<f32>() / ch as f32)
        .collect();
    let (phase, beats) = kick_reference(&mono, spec.sample_rate, bpm);
    let name = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Track {
        name,
        path: path.to_string(),
        bpm,
        phase,
        sample_rate: spec.sample_rate,
        mono,
        beats,
    })
}

/// Beat phase (the one with the largest summed 40–120 Hz rise), then the beats and whether the raw energy rises by
/// [`KICK_RISE_DB`] at each (max over −10..+50 ms against min over −60..−15 ms).
fn kick_reference(x: &[f32], sr: u32, bpm: f64) -> (f64, Vec<(f64, bool)>) {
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

/// Kick lab (`tune <grid.txt> lab`): kick detectors built straight on [`Hpss`], to compare what each source of the
/// kick band gives. All use the same flux detector ([`Flux`]).
/// - `fast`: the fast path's percussive part (what [`StemAnalyser`] uses).
/// - `centred`: the centred split's percussive part, `lookahead()` frames later.
/// - `confirm R`: a `fast` trigger, kept only if the centred split of its peak frame has at least R × as much
///   percussive as harmonic energy in the band; known `lookahead()` frames after the trigger.
/// - `raw`: the magnitude itself, no HPSS.
fn lab(tracks: &[Track]) -> Result<(), Box<dyn std::error::Error>> {
    use stems_core::{Hpss, HpssEvent, HpssParams};
    let names = [
        "fast",
        "fast nofloor",
        "centred",
        "confirm 1",
        "confirm 0.5",
        "confirm 2",
        "raw",
    ];
    let mut tot = vec![[0usize; 3]; names.len()];
    println!(
        "{:<40} {}",
        "track",
        names.map(|n| format!("{n:>21}")).join("")
    );
    for t in tracks {
        let params = HpssParams {
            sample_rate: t.sample_rate,
            ..HpssParams::default()
        };
        let fps = params.frame_rate();
        let bin_hz = params.bin_hz();
        let band = (40.0 / bin_hz).ceil() as usize..(120.0 / bin_hz) as usize + 1;
        let frame_time =
            |i: u64| (params.fft_size as f64 + i as f64 * params.hop as f64) / t.sample_rate as f64;
        let mut h = Hpss::new(params.clone())?;
        let mut det: Vec<Flux> = (0..4).map(|_| Flux::new(band.len(), fps)).collect();
        det[3].floor = false;
        let mut trig: Vec<Vec<f64>> = vec![Vec::new(); names.len()];
        // Fast triggers waiting for their centred frame: (peak frame index, time).
        let mut pending: std::collections::VecDeque<(u64, f64)> = Default::default();
        let ratios = [1.0f32, 0.5, 2.0];
        let mut confirmed: Vec<Vec<f64>> = vec![Vec::new(); ratios.len()];
        for block in t.mono.chunks(512) {
            h.push(block, |e| match e {
                HpssEvent::Fast(f) => {
                    let band_mag = &f.percussive[band.clone()];
                    if det[0].step(band_mag) {
                        let at = frame_time(f.index);
                        trig[0].push(at);
                        pending.push_back((f.index.saturating_sub(1), at));
                    }
                    if det[2].step(&f.magnitude[band.clone()]) {
                        trig[6].push(frame_time(f.index));
                    }
                    if det[3].step(band_mag) {
                        trig[1].push(frame_time(f.index));
                    }
                }
                HpssEvent::Centred(c) => {
                    if det[1].step(&c.percussive[band.clone()]) {
                        trig[2].push(frame_time(c.index));
                    }
                    let e = |v: &[f32]| v[band.clone()].iter().map(|m| m * m).sum::<f32>();
                    let (p, hm) = (e(c.percussive), e(c.harmonic));
                    while let Some(&(idx, at)) = pending.front() {
                        if idx > c.index {
                            break;
                        }
                        pending.pop_front();
                        if idx == c.index {
                            for (k, r) in ratios.iter().enumerate() {
                                if p >= r * hm {
                                    confirmed[k].push(at);
                                }
                            }
                        }
                    }
                }
            });
        }
        for (k, v) in confirmed.into_iter().enumerate() {
            trig[3 + k] = v;
        }
        let mut line = format!("{:<40}", t.name.chars().take(40).collect::<String>());
        for (k, v) in trig.iter().enumerate() {
            let (hit, fa, miss) = match_kicks(t, v);
            tot[k][0] += hit;
            tot[k][1] += fa;
            tot[k][2] += miss;
            line.push_str(
                &format!(
                    "  {:>4}/{:>4}/{:>4} {:.2}/{:.2}",
                    hit,
                    fa,
                    miss,
                    hit as f64 / (hit + fa).max(1) as f64,
                    hit as f64 / (hit + miss).max(1) as f64
                )[..],
            );
        }
        println!("{line}");
    }
    let mut line = format!("{:<40}", "all (hit/false/miss prec/recall)");
    for [hit, fa, miss] in tot {
        line.push_str(&format!(
            "  {:>4}/{:>4}/{:>4} {:.2}/{:.2}",
            hit,
            fa,
            miss,
            hit as f64 / (hit + fa).max(1) as f64,
            hit as f64 / (hit + miss).max(1) as f64
        ));
    }
    println!("{line}");
    Ok(())
}

/// Hits, false triggers and missed kicks of trigger times `v` against the track's beats (constant delay removed).
fn match_kicks(t: &Track, v: &[f64]) -> (usize, usize, usize) {
    let period = 60.0 / t.bpm;
    let first = t.beats[0].0;
    let err = |x: f64| {
        let r = (x - first).rem_euclid(period);
        if r > period / 2.0 {
            r - period
        } else {
            r
        }
    };
    let mut e: Vec<f64> = v
        .iter()
        .map(|&x| err(x))
        .filter(|e| e.abs() < 0.06)
        .collect();
    e.sort_by(f64::total_cmp);
    let d = e.get(e.len() / 2).copied().unwrap_or(0.0);
    let mut used = vec![false; t.beats.len()];
    let (mut hit, mut fa) = (0, 0);
    for &x in v {
        let x = x - d;
        let i = ((x - first) / period).round().max(0.0) as usize;
        match t.beats.get(i) {
            Some(&(b, true)) if (x - b).abs() < TOL_S && !used[i] => {
                used[i] = true;
                hit += 1;
            }
            _ => fa += 1,
        }
    }
    let miss = t
        .beats
        .iter()
        .zip(&used)
        .filter(|(b, u)| b.1 && !**u)
        .count();
    (hit, fa, miss)
}

/// The analyser's onset rule in short: log-compressed spectral flux, threshold 1.5 × median over 500 ms + 0.05,
/// peak picking, 100 ms minimum gap, and the peak frame's band energy within 18 dB of the recent peak.
struct Flux {
    prev: Vec<f32>,
    hist: std::collections::VecDeque<f32>,
    cap: usize,
    f1: f32,
    f2: f32,
    thr1: f32,
    e1: f32,
    since: usize,
    gap: usize,
    peak: f32,
    decay: f32,
    floor: bool,
}

impl Flux {
    fn new(bins: usize, fps: f32) -> Self {
        Self {
            prev: vec![0.0; bins],
            hist: Default::default(),
            cap: (0.5 * fps) as usize,
            f1: 0.0,
            f2: 0.0,
            thr1: f32::INFINITY,
            e1: 0.0,
            since: usize::MAX / 2,
            gap: (0.1 * fps) as usize,
            peak: 0.0,
            decay: (-1.0 / (10.0 * fps)).exp(),
            floor: true,
        }
    }

    fn step(&mut self, band: &[f32]) -> bool {
        let mut flux = 0.0;
        let mut energy = 0.0;
        for (p, m) in self.prev.iter_mut().zip(band) {
            let c = (1.0 + 100.0 * m).ln();
            flux += (c - *p).max(0.0);
            *p = c;
            energy += m * m;
        }
        flux /= band.len().max(1) as f32;
        self.since = self.since.saturating_add(1);
        self.peak = (self.peak * self.decay).max(energy);
        let level_ok = !self.floor || self.e1.max(energy) >= self.peak * 10f32.powf(-1.8);
        let fired = self.f1 > self.f2
            && self.f1 >= flux
            && self.f1 > self.thr1
            && self.since > self.gap
            && level_ok;
        if fired {
            self.since = 0;
        }
        if self.hist.len() == self.cap {
            self.hist.pop_front();
        }
        self.hist.push_back(flux);
        let mut s: Vec<f32> = self.hist.iter().copied().collect();
        s.sort_by(f32::total_cmp);
        self.thr1 = 1.5 * s[s.len() / 2] + 0.05;
        self.f2 = self.f1;
        self.f1 = flux;
        self.e1 = energy;
        fired
    }
}

/// Listening files (`tune <grid.txt> clicks <out-dir>`): each track with a short beep on every kick trigger of the
/// analyser (1.5 kHz, left and right) and every snare trigger (3 kHz, right only), at the time the trigger is
/// reported, with the beat gate on (the fitted grid as the clock). 16-bit stereo WAV, music at −6 dB.
fn clicks(tracks: &[Track], out_dir: &str) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    for t in tracks {
        let mut p = FeatureParams::default();
        p.hpss.sample_rate = t.sample_rate;
        p.beat_gate = true;
        let mut a = StemAnalyser::new(p)?;
        a.set_beat_grid(Some(BeatGrid {
            beat_s: t.phase,
            period_s: 60.0 / t.bpm,
        }));
        let mut trig: [Vec<f64>; 2] = Default::default();
        for block in t.mono.chunks(512) {
            a.push(block, |f| {
                for (k, s) in [Stem::Kick, Stem::Snare].iter().enumerate() {
                    if f.onset[s.index()].is_some() {
                        trig[k].push(f.time_s);
                    }
                }
            });
        }
        let sr = t.sample_rate as f64;
        let mut left: Vec<f32> = t.mono.iter().map(|x| x * 0.5).collect();
        let mut right = left.clone();
        let len = (0.015 * sr) as usize;
        let beep = |buf: &mut [f32], at: f64, hz: f64, amp: f32| {
            let start = (at * sr) as usize;
            for i in 0..len {
                if let Some(s) = buf.get_mut(start + i) {
                    let env = 1.0 - i as f32 / len as f32;
                    *s +=
                        amp * env * (2.0 * std::f64::consts::PI * hz * i as f64 / sr).sin() as f32;
                }
            }
        };
        for &x in &trig[0] {
            beep(&mut left, x, 1500.0, 0.35);
            beep(&mut right, x, 1500.0, 0.35);
        }
        for &x in &trig[1] {
            beep(&mut right, x, 3000.0, 0.2);
        }
        let path = std::path::Path::new(out_dir).join(format!("{} - clicks.wav", t.name));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: t.sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec)?;
        for (l, r) in left.iter().zip(&right) {
            for v in [l, r] {
                w.write_sample((v.clamp(-1.0, 1.0) * 32767.0) as i16)?;
            }
        }
        w.finalize()?;
        println!(
            "{}: {} kick, {} snare beeps",
            path.display(),
            trig[0].len(),
            trig[1].len()
        );
    }
    Ok(())
}

/// Kick, snare and hats trigger times of the analyser on a track (reporting frames), with or without the beat gate.
fn triggers(t: &Track, gate: bool) -> Result<[Vec<f64>; 3], Box<dyn std::error::Error>> {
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

/// `tune <grid.txt> detected`: `<name>.detected.json` next to each WAV (see the module docs). Trigger times have
/// each detector's median delay taken out (hats against the off-beat), so they sit on the attacks; `delay_s` says how much.
fn detected(tracks: &[Track]) -> Result<(), Box<dyn std::error::Error>> {
    let list = |v: &[f64], d: f64| {
        v.iter()
            .map(|x| format!("{:.4}", x - d))
            .collect::<Vec<_>>()
            .join(",")
    };
    for t in tracks {
        let plain = triggers(t, false)?;
        let gated = triggers(t, true)?;
        let half = 30.0 / t.bpm;
        let d = [
            median_delay(t, &plain[0], t.phase),
            median_delay(t, &plain[1], t.phase),
            median_delay(t, &plain[2], t.phase + half),
        ];
        let sections = structure(t)?;
        println!(
            "{}: {}",
            t.name,
            sections
                .iter()
                .map(|s| format!("{} {}", s.label, s.bars))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        let reference: Vec<f64> = t.beats.iter().filter(|b| b.1).map(|b| b.0).collect();
        let json = format!(
            "{{\n  \"version\": 1,\n  \"bpm\": {},\n  \"beat_s\": {:.4},\n  \"delay_s\": {{\"kick\": {:.4}, \"snare\": {:.4}, \"hats\": {:.4}}},\n  \"reference_kicks\": [{}],\n  \"kick\": [{}],\n  \"kick_gated\": [{}],\n  \"snare\": [{}],\n  \"hats\": [{}],\n  \"structure\": [{}]\n}}\n",
            t.bpm,
            t.phase,
            d[0],
            d[1],
            d[2],
            list(&reference, 0.0),
            list(&plain[0], d[0]),
            list(&gated[0], d[0]),
            list(&plain[1], d[1]),
            list(&plain[2], d[2]),
            sections
                .iter()
                .map(|s| format!(
                    "{{\"start_s\": {:.3}, \"end_s\": {:.3}, \"bars\": {}, \"label\": \"{}\"}}",
                    s.start_s, s.end_s, s.bars, s.label
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let path = std::path::Path::new(&t.path).with_extension("detected.json");
        std::fs::write(&path, json)?;
        println!("{}", path.display());
    }
    Ok(())
}

/// One section of a track's structure.
struct Section {
    start_s: f64,
    end_s: f64,
    bars: usize,
    label: &'static str,
}

/// Track structure from the analyser, on the beat grid (prototype, `tune … detected`):
/// 1. Per beat: mean envelope (dB) of every stem, whether the beat has a kick (reference), snare and hats triggers.
/// 2. Downbeat: the bar phase whose bar starts show the most change (sections start on the 1).
/// 3. Boundaries: bars where the 4 bars before differ most from the 4 bars after (novelty peaks), at least 4 bars apart.
/// 4. Labels by rules: `main` (kick, bass and full level), `break` (no kick, between mains), `build` (rising
///    snare/hats/texture leading into a main), `intro`/`outro` (before the first / after the last main), `groove`
///    (kick, not full).
fn structure(t: &Track) -> Result<Vec<Section>, Box<dyn std::error::Error>> {
    use stems_core::STEM_COUNT;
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
            if std::env::var_os("TUNE_DEBUG").is_some() {
                eprintln!(
                    "  {:>6.1}s {:>3} bars kick {} loud {:>5.1} bass {:>5.1} rising {}",
                    t.beats[a].0,
                    (b - a) / 4,
                    kick,
                    loud(&m) - ref_loud,
                    m[Stem::Bass.index()] - ref_bass,
                    rising
                );
            }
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
