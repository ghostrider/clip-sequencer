//! Aligning a library entry with the track on a DJ deck (SPEC §17): the player's overview waveform is compared with
//! the entry's own (`waveform.bin`) to confirm that they are the same recording and to find how far apart they are
//! in time (another encoding, a stream with a different lead-in). With both beat grids that gives the beat offset
//! of the deck's source (entry beat = deck beat + offset).
//!
//! The comparison: our waveform is averaged into the player's columns at every time shift within ±30 s (20 ms
//! steps, then 10 ms around the best), and the bands are correlated (Pearson, on log levels, averaged over the
//! bands). The score is the best correlation; the margin is how much better it is than the best shift more than a
//! second away (a repetitive track has several good shifts a bar apart, so a low margin with a high score still
//! means "same track", only the shift is less sure).

/// The player's overview (`deck_link::Waveform`, without depending on that crate).
#[derive(Debug, Clone, Copy)]
pub struct DeviceWave<'a> {
    /// `points × bands` values, interleaved.
    pub values: &'a [u8],
    /// 1 (a single level) or 3 (low, mid, high).
    pub bands: usize,
    pub seconds_per_point: f64,
}

/// Our waveform (`stems_core::waveform::Waveform`).
#[derive(Debug, Clone, Copy)]
pub struct OwnWave<'a> {
    pub frames: &'a [[u8; 3]],
    pub step_s: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Alignment {
    /// Our time = the player's time + this (seconds).
    pub offset_s: f64,
    /// Correlation at that shift, −1..1.
    pub score: f64,
    /// Score minus the best score more than a second away.
    pub margin: f64,
}

/// Up to how far apart the two can be.
pub const MAX_SHIFT_S: f64 = 30.0;
/// Score from which the two count as the same recording (calibrated on 4 tracks, see the PLAN entry of M33).
pub const SAME_TRACK: f64 = 0.6;

/// Log levels per band, centred and scaled to unit variance (zero where constant).
fn standardise(v: &mut [f64]) {
    let n = v.len().max(1) as f64;
    let mean = v.iter().sum::<f64>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
    for x in v.iter_mut() {
        *x = if sd > 1e-9 { (*x - mean) / sd } else { 0.0 };
    }
}

struct Own {
    /// Prefix sums per band (3, or 1 summed band when the player has one band).
    sums: Vec<Vec<f64>>,
    step: f64,
    len: usize,
}

impl Own {
    fn new(w: OwnWave, bands: usize) -> Self {
        let mut sums = vec![vec![0.0; w.frames.len() + 1]; bands];
        for (i, f) in w.frames.iter().enumerate() {
            for (b, s) in sums.iter_mut().enumerate() {
                let v = if bands == 1 {
                    f.iter().map(|&x| x as f64).fold(0.0, f64::max)
                } else {
                    f[b] as f64
                };
                s[i + 1] = s[i] + v;
            }
        }
        Self {
            sums,
            step: w.step_s,
            len: w.frames.len(),
        }
    }
    /// Mean of band b over [t0, t1) seconds, or None outside the audio.
    fn mean(&self, b: usize, t0: f64, t1: f64) -> Option<f64> {
        let a = (t0 / self.step).round();
        let e = (t1 / self.step).round();
        if a < 0.0 || e > self.len as f64 || e <= a {
            return None;
        }
        let (a, e) = (a as usize, e as usize);
        Some((self.sums[b][e] - self.sums[b][a]) / (e - a) as f64)
    }
}

/// Correlation of the player's columns with ours shifted by `shift` seconds (None: overlap under half the track).
fn correlate(dev: &[Vec<f64>], own: &Own, sp: f64, shift: f64) -> Option<f64> {
    let n = dev[0].len();
    let mut total = 0.0;
    for (b, d) in dev.iter().enumerate() {
        let mut xs = Vec::with_capacity(n);
        let mut ys = Vec::with_capacity(n);
        for (i, &dv) in d.iter().enumerate() {
            let t = i as f64 * sp + shift;
            if let Some(m) = own.mean(b, t, t + sp) {
                xs.push(dv);
                ys.push((1.0 + m).ln());
            }
        }
        if xs.len() * 2 < n {
            return None;
        }
        standardise(&mut xs);
        standardise(&mut ys);
        total += xs.iter().zip(&ys).map(|(x, y)| x * y).sum::<f64>() / xs.len() as f64;
    }
    Some(total / dev.len() as f64)
}

/// Finds the shift between the player's track and ours; None if they don't overlap enough to compare.
pub fn align(device: DeviceWave, own: OwnWave) -> Option<Alignment> {
    let bands = if device.bands == 3 { 3 } else { 1 };
    let points = device.values.len() / device.bands.max(1);
    let sp = device.seconds_per_point;
    if points < 16 || sp.is_nan() || sp <= 0.0 || own.frames.is_empty() || own.step_s <= 0.0 {
        return None;
    }
    let dev: Vec<Vec<f64>> = (0..bands)
        .map(|b| {
            (0..points)
                .map(|i| {
                    let v = if device.bands == 3 {
                        device.values[i * 3 + b]
                    } else {
                        device.values[i * device.bands]
                    };
                    (1.0 + v as f64).ln()
                })
                .collect()
        })
        .collect();
    let own = Own::new(own, bands);
    let coarse: Vec<(f64, f64)> = (-1500..=1500)
        .filter_map(|k| {
            let s = k as f64 * MAX_SHIFT_S / 1500.0;
            correlate(&dev, &own, sp, s).map(|c| (s, c))
        })
        .collect();
    let &(s0, _) = coarse.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (offset_s, score) = (-2..=2)
        .filter_map(|k| {
            let s = s0 + k as f64 * 0.01;
            correlate(&dev, &own, sp, s).map(|c| (s, c))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let other = coarse
        .iter()
        .filter(|(s, _)| (s - offset_s).abs() > 1.0)
        .map(|&(_, c)| c)
        .fold(f64::NEG_INFINITY, f64::max);
    Some(Alignment {
        offset_s: (offset_s * 1000.0).round() / 1000.0,
        score,
        margin: if other.is_finite() {
            score - other
        } else {
            score
        },
    })
}

/// The deck's beat grid: (seconds, beat) markers, tempo constant between neighbours (extended past the ends).
pub fn beat_at(markers: &[(f64, f64)], t: f64) -> Option<f64> {
    if markers.len() < 2 {
        return None;
    }
    let i = markers
        .windows(2)
        .position(|w| t < w[1].0)
        .unwrap_or(markers.len() - 2);
    let (a, b) = (markers[i], markers[i + 1]);
    (b.0 > a.0).then_some(a.1 + (t - a.0) * (b.1 - a.1) / (b.0 - a.0))
}

/// The beat offset that puts the entry's grid on the deck's (entry beat = deck beat + offset) for two recordings
/// `offset_s` apart, measured over the deck's length: the median over its beats, rounded, and how far the two
/// grids are apart beyond whole beats (−0.5..0.5; near 0 when both grids sit on the same beats).
pub fn beat_offset(
    deck: &[(f64, f64)],
    length_s: f64,
    entry: crate::Grid,
    offset_s: f64,
) -> Option<(i64, f64)> {
    let first = beat_at(deck, 0.0)?.ceil() as i64;
    let last = beat_at(deck, length_s)?.floor() as i64;
    let time_of = |k: f64| {
        // Inverse of beat_at on the segment that holds beat k.
        let i = deck
            .windows(2)
            .position(|w| k < w[1].1)
            .unwrap_or(deck.len() - 2);
        let (a, b) = (deck[i], deck[i + 1]);
        a.0 + (k - a.1) * (b.0 - a.0) / (b.1 - a.1)
    };
    let mut d: Vec<f64> = (first..=last)
        .map(|k| entry.beat_at(time_of(k as f64) + offset_s) - k as f64)
        .collect();
    if d.is_empty() {
        return None;
    }
    d.sort_by(f64::total_cmp);
    let m = d[d.len() / 2];
    Some((m.round() as i64, m - m.round()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up track: three bands with sections, a kick every 0.5 s and some noise (deterministic).
    fn track(secs: f64) -> Vec<[u8; 3]> {
        let mut seed = 12345u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as f64 / 65536.0
        };
        (0..(secs * 100.0) as usize)
            .map(|i| {
                let t = i as f64 / 100.0;
                let section = ((t / 15.0) as usize * 7 % 5) as f64 / 4.0;
                let kick = if t % 0.5 < 0.08 && section > 0.3 {
                    200.0
                } else {
                    40.0
                };
                let mids = 30.0 + 60.0 * section + 20.0 * rnd();
                let highs = 20.0 + 80.0 * ((t / 7.0).sin().abs()) + 15.0 * rnd();
                [kick * section + 10.0 * rnd(), mids, highs].map(|v| v.min(255.0) as u8)
            })
            .collect()
    }

    /// The player's 1024 columns of a track (mean per column), starting `lead` seconds into ours.
    fn device(own: &[[u8; 3]], lead: f64, length: f64) -> (Vec<u8>, f64) {
        let sp = length / 1024.0;
        let mut v = Vec::new();
        for i in 0..1024 {
            let a = ((i as f64 * sp + lead) * 100.0) as usize;
            let e = (((i + 1) as f64 * sp + lead) * 100.0) as usize;
            for b in 0..3 {
                let s: f64 = own[a.min(own.len() - 1)..e.min(own.len())]
                    .iter()
                    .map(|f| f[b] as f64)
                    .sum();
                v.push((s / (e - a).max(1) as f64) as u8);
            }
        }
        (v, sp)
    }

    #[test]
    fn finds_the_lead_in() {
        let own = track(240.0);
        for lead in [0.0, 3.27, -0.0] {
            let (v, sp) = device(&own, lead, 230.0);
            let a = align(
                DeviceWave {
                    values: &v,
                    bands: 3,
                    seconds_per_point: sp,
                },
                OwnWave {
                    frames: &own,
                    step_s: 0.01,
                },
            )
            .unwrap();
            assert!((a.offset_s - lead).abs() < 0.05, "{a:?} for {lead}");
            assert!(a.score > 0.9, "{a:?}");
        }
    }

    #[test]
    fn another_track_scores_low() {
        let own = track(240.0);
        let other: Vec<[u8; 3]> = track(300.0)[3000..]
            .iter()
            .map(|f| [f[2], f[0], f[1]])
            .collect();
        let (v, sp) = device(&other, 0.0, 230.0);
        let a = align(
            DeviceWave {
                values: &v,
                bands: 3,
                seconds_per_point: sp,
            },
            OwnWave {
                frames: &own,
                step_s: 0.01,
            },
        )
        .unwrap();
        assert!(a.score < SAME_TRACK, "{a:?}");
    }

    #[test]
    fn beat_offset_from_both_grids() {
        // Deck: 120 BPM, beat 0 at 1.0 s. Entry: same tempo, its beat 0 at 0.5 s of a file that starts 2 s later.
        let deck = [(1.0, 0.0), (61.0, 120.0)];
        let entry = crate::Grid {
            bpm: 120.0,
            beat0_s: 0.5,
        };
        // Deck time t is entry time t − 2; deck beat 0 (1.0 s) is entry time −1.0 s = entry beat −3.
        let (k, frac) = beat_offset(&deck, 60.0, entry, -2.0).unwrap();
        assert_eq!(k, -3);
        assert!(frac.abs() < 1e-9);
        assert_eq!(beat_at(&deck, 0.0), Some(-2.0));
        assert_eq!(beat_at(&deck, 100.0), Some(198.0));
    }
}
