//! Opacity curves (SPEC §20): every tick, each playing lane with a curve sets its block's clip to the curve's value at
//! the place in the block, by OSC (notes §21: no composition push, smooth at ~30 values a second). A clip the curve
//! touched gets its opacity from before back once it no longer plays (after its fade out, if it has one).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::Engine;

/// At most one value per clip this often (~40 a second); the measurement used 30.
const MIN_GAP: Duration = Duration::from_millis(25);
/// Smaller changes are not sent.
const EPSILON: f64 = 0.002;

/// A clip an opacity curve drives or drove.
#[derive(Debug, Clone)]
pub(super) struct CurveClip {
    /// Its opacity before the first curve touched it (from the composition).
    original: f64,
    /// What was sent last.
    last: Option<f64>,
    sent_at: Option<Instant>,
}

impl Engine {
    /// After each tick: sends the curves' values and puts back the clips that left.
    pub(super) fn drive_curves(&mut self) {
        let now = Instant::now();
        let mut driven: Vec<(u64, f64, bool)> = Vec::new();
        for run in self.scheduler.status() {
            let Some((_, seq)) = self.snapshots.get(&run.seq) else {
                continue;
            };
            for (i, lane) in run.lanes.iter().enumerate() {
                let Some(points) = seq
                    .lanes
                    .get(i)
                    .zip(lane.step)
                    .and_then(|(l, s)| l.steps.get(s))
                    .map(|s| &s.opacity)
                    .filter(|p| !p.is_empty())
                else {
                    continue;
                };
                let (Some((into, len)), false) = (lane.step_pos, lane.silent) else {
                    continue;
                };
                let Some(clip) = self.curve_clip(run.seq, i) else {
                    continue;
                };
                let frac = if len == 0 {
                    0.0
                } else {
                    into as f64 / len as f64
                };
                if let Some(v) = seq_core::opacity::value_at(points, frac) {
                    driven.push((clip, v, into == 0));
                }
            }
        }
        for (clip, value, block_start) in &driven {
            self.send_curve_value(*clip, *value, *block_start, now);
        }
        // Clips no curve drives now: their opacity goes back once they stop playing.
        let done: Vec<u64> = self
            .curves
            .keys()
            .copied()
            .filter(|c| !driven.iter().any(|(d, ..)| d == c) && !self.clip_plays(*c))
            .collect();
        for clip in done {
            if let Some(c) = self.curves.remove(&clip) {
                if c.last
                    .is_some_and(|l| (l - c.original).abs() > f64::EPSILON)
                {
                    self.send_opacity(clip, c.original);
                }
            }
        }
    }

    /// The clip lane `lane` of `seq` plays now, if it plays (or was just sent and waits for its confirmation).
    fn curve_clip(&self, seq: Uuid, lane: usize) -> Option<u64> {
        let clip = *self.lane_last_clip.get(&(seq, lane))?;
        self.clip_plays(clip).then_some(clip)
    }

    fn clip_plays(&self, clip: u64) -> bool {
        self.states.get(&clip).is_some_and(|s| s.is_connected())
            || self.pending.iter().any(|p| p.clip_id == clip)
    }

    fn send_curve_value(&mut self, clip: u64, value: f64, block_start: bool, now: Instant) {
        let original = self.opacities.get(&clip).copied().unwrap_or(1.0);
        let c = self.curves.entry(clip).or_insert(CurveClip {
            original,
            last: None,
            sent_at: None,
        });
        let changed = c.last.is_none_or(|l| (l - value).abs() >= EPSILON);
        let due = block_start || c.sent_at.is_none_or(|t| now.duration_since(t) >= MIN_GAP);
        if !(changed && due) {
            return;
        }
        c.last = Some(value);
        c.sent_at = Some(now);
        self.send_opacity(clip, value);
    }

    fn send_opacity(&mut self, clip: u64, value: f64) {
        let Some(c) = self.index.as_ref().and_then(|i| i.clip_by_id(clip)) else {
            return;
        };
        let (layer, column) = (c.layer, c.column);
        if let Err(e) = self.osc.clip_opacity(layer, column, value as f32) {
            self.osc_error(e);
        }
    }

    /// The composition push's clip opacities (what a curve puts back). A clip a curve drives keeps the value it had
    /// before the curve.
    pub(super) fn set_opacities(&mut self, opacities: HashMap<u64, f64>) {
        self.opacities = opacities;
    }
}
