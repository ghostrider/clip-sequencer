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
//! least `stems_core::detect::KICK_RISE_DB` (6 dB) around it. Scores per variant and track:
//! - kick: hits (a trigger within [`TOL_S`] of a beat with a kick), false (triggers anywhere else), missed
//!   (beats with a kick and no trigger); the detector's constant delay is taken out first (median error).
//! - snare/hats: triggers per beat and the share on the beat / on the off-beat (eighth after the beat).
//! - bass after kick: the bass level folded over the beat, peak in the first 150 ms minus its median: how much
//!   of the kick still shows in the bass.

use stems_core::detect::{detect, kick_reference};
use stems_core::{BeatGrid, FeatureParams, Stem, StemAnalyser};

const TOL_S: f64 = 0.03;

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

/// `tune <grid.txt> detected`: `<name>.detected.json` next to each WAV (see the module docs), from
/// [`stems_core::detect`]. Trigger times have each detector's median delay taken out (hats against the off-beat), so
/// they sit on the attacks; `delay_s` says how much.
fn detected(tracks: &[Track]) -> Result<(), Box<dyn std::error::Error>> {
    for t in tracks {
        let d = detect(&t.mono, t.sample_rate, t.bpm)?;
        println!(
            "{}: {}",
            t.name,
            d.structure
                .iter()
                .map(|s| format!("{} {}", s.label, s.bars))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        let path = std::path::Path::new(&t.path).with_extension("detected.json");
        std::fs::write(&path, d.to_json())?;
        println!("{}", path.display());
    }
    Ok(())
}
