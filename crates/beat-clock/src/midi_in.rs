//! An incoming MIDI clock as beats over time. The model (first a least-squares fit, then a PLL) is the MIDI Clock
//! Shifter's: ticks can be predicted, so the clock can go out ahead of the one that comes in.

use std::time::{Duration, Instant};

use crate::follow::{moved, Observation};
use crate::PPQN;

/// Ticks for the first fit.
const FIT: usize = 24;
/// A tick further off than this part of the period is an outlier; after some in a row the fit starts over.
const OUTLIER: f64 = 0.5;
const MAX_OUTLIERS: u32 = 3;
/// PLL gains for phase and period.
const ALPHA: f64 = 0.1;
const BETA: f64 = 0.002;
/// 30–300 BPM.
const PERIOD: (f64, f64) = (60.0 / (300.0 * 24.0), 60.0 / (30.0 * 24.0));
/// No tick for this long (or 3 periods): the clock stopped.
const SILENCE: f64 = 0.25;

enum Model {
    /// Arrival times (seconds since the first).
    Fit { epoch: Instant, at: Vec<f64> },
    /// The last tick by the model, and the period in seconds.
    Track {
        last: Instant,
        period: f64,
        outliers: u32,
    },
}

#[derive(Default)]
pub struct MidiIn {
    model: Option<Model>,
    last: Option<Instant>,
    /// Ticks received; the number of the next one.
    count: i64,
    /// The tick that is beat 0.
    zero: i64,
    started: bool,
}

impl MidiIn {
    /// The clock went away or was switched; its bar count too.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// MIDI Start: the next tick is beat 0.
    pub fn start(&mut self) {
        self.zero = self.count;
        self.started = true;
    }
    /// Resolume's Resync: this moment is beat 0, the next tick is tick 1.
    pub fn resync(&mut self) {
        self.zero = self.count - 1;
        self.started = true;
    }
    /// The bar count comes from a Start or Resync, not from the first tick.
    pub fn started(&self) -> bool {
        self.started
    }
    /// The number the next tick will have, counted from beat 0.
    pub fn next(&self) -> i64 {
        self.count - self.zero
    }

    pub fn tick(&mut self, at: Instant) {
        self.count += 1;
        self.last = Some(at);
        match &mut self.model {
            None => self.model = Some(fit(at)),
            Some(Model::Fit { epoch, at: v }) => {
                v.push(at.saturating_duration_since(*epoch).as_secs_f64());
                if v.len() >= FIT {
                    let (t0, period) = least_squares(v);
                    self.model = Some(Model::Track {
                        last: moved(*epoch, t0 + period * (FIT - 1) as f64),
                        period: period.clamp(PERIOD.0, PERIOD.1),
                        outliers: 0,
                    });
                }
            }
            Some(Model::Track {
                last,
                period,
                outliers,
            }) => {
                let due = moved(*last, *period);
                let err = if at >= due {
                    (at - due).as_secs_f64()
                } else {
                    -(due - at).as_secs_f64()
                };
                if err.abs() > OUTLIER * *period {
                    *outliers += 1;
                    *last = due;
                    if *outliers >= MAX_OUTLIERS {
                        self.model = Some(fit(at)); // a tempo jump or a dropout
                    }
                    return;
                }
                *outliers = 0;
                *last = moved(due, ALPHA * err);
                *period = (*period + BETA * err).clamp(PERIOD.0, PERIOD.1);
            }
        }
    }

    /// The last tick as the model sees it (None while it still learns the tempo).
    pub fn observation(&self) -> Option<Observation> {
        match &self.model {
            Some(Model::Track { last, period, .. }) => Some(Observation {
                beat: (self.next() - 1) as f64 / PPQN as f64,
                shift: 0,
                bpm: 60.0 / (period * PPQN as f64),
                at: *last,
                exact: true,
            }),
            _ => None,
        }
    }

    /// True once when the ticks have stopped. The bar count goes on where it was.
    pub fn stopped(&mut self, now: Instant) -> bool {
        let period = match &self.model {
            Some(Model::Track { period, .. }) => *period,
            _ => 0.0,
        };
        let limit = Duration::from_secs_f64((3.0 * period).max(SILENCE));
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) >= limit)
        {
            self.model = None;
            self.last = None;
            return true;
        }
        false
    }
}

fn fit(at: Instant) -> Model {
    Model::Fit {
        epoch: at,
        at: vec![0.0],
    }
}

/// `at[k] ≈ t0 + k · period`.
fn least_squares(at: &[f64]) -> (f64, f64) {
    let n = at.len() as f64;
    let (mx, my) = ((n - 1.0) / 2.0, at.iter().sum::<f64>() / n);
    let (mut num, mut den) = (0.0, 0.0);
    for (k, y) in at.iter().enumerate() {
        let dx = k as f64 - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    let period = num / den;
    (my - period * mx, period)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: f64 = 60.0 / (128.0 * 24.0);
    fn jitter(k: u64) -> f64 {
        [0.0, 0.0011, -0.0009, 0.0004, -0.0013][(k % 5) as usize]
    }

    #[test]
    fn follows_a_jittery_clock_closely() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let mut m = MidiIn::default();
        m.start();
        for k in 0..3000u64 {
            m.tick(moved(t0, k as f64 * P + jitter(k)));
            if k < 23 {
                assert!(m.observation().is_none());
            }
        }
        let o = m.observation().unwrap();
        assert!((o.beat - 2999.0 / 24.0).abs() < 1e-9);
        assert!((o.bpm - 128.0).abs() < 0.1, "{}", o.bpm);
        let off = o.at.duration_since(t0).as_secs_f64() - 2999.0 * P;
        assert!(off.abs() < 0.0005, "{off}");
    }

    #[test]
    fn a_tempo_jump_is_learned_again_and_the_count_goes_on() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let mut m = MidiIn::default();
        for k in 0..100 {
            m.tick(moved(t0, k as f64 * P));
        }
        let t1 = moved(t0, 99.0 * P);
        let p = 60.0 / (90.0 * 24.0);
        for k in 1..=60 {
            m.tick(moved(t1, k as f64 * p));
        }
        let o = m.observation().unwrap();
        assert!((o.bpm - 90.0).abs() < 0.01, "{}", o.bpm);
        assert!((o.beat - 159.0 / 24.0).abs() < 1e-9);
        assert!(!m.started());
    }

    #[test]
    fn silence_is_a_stop() {
        let t0 = Instant::now();
        let mut m = MidiIn::default();
        for k in 0..50 {
            m.tick(moved(t0, k as f64 * P));
        }
        assert!(!m.stopped(moved(t0, 49.0 * P + 0.2)));
        assert!(m.stopped(moved(t0, 49.0 * P + 0.26)));
        assert!(!m.stopped(moved(t0, 5.0)), "once");
        assert!(m.observation().is_none());
        assert_eq!(m.next(), 50);
    }
}
