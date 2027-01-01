//! The opacity curve of a lane (SPEC §20, format v5). Each block of the lane gets the curve stretched to its own
//! length; it sets the opacity of the block's clip (not of the layer). Between two points the curve eases (a half
//! cosine), so a fade starts and ends softly.
//!
//! In the file a point is `[at, value]`: `at` the place in the block (0 = its start, 1 = its end), `value` the
//! opacity (0–1). Inside, both are thousandths, so lanes stay comparable with `Eq`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Thousandths: 1000 = the end of the block / full opacity.
pub const FULL: u16 = 1000;
/// More points than anyone drags by hand; keeps files and sends small.
pub const MAX_POINTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurvePoint {
    /// Place in the block, 0..=1000.
    pub at: u16,
    /// Opacity, 0..=1000.
    pub value: u16,
}

impl CurvePoint {
    pub fn new(at: u16, value: u16) -> Self {
        CurvePoint {
            at: at.min(FULL),
            value: value.min(FULL),
        }
    }
}

fn thousandths(x: f64, what: &str) -> Result<u16, String> {
    if !(0.0..=1.0).contains(&x) {
        return Err(format!("opacity curve: {what} {x} is not between 0 and 1"));
    }
    Ok((x * f64::from(FULL)).round() as u16)
}

impl Serialize for CurvePoint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let f = |v: u16| f64::from(v) / f64::from(FULL);
        [f(self.at), f(self.value)].serialize(s)
    }
}

impl<'de> Deserialize<'de> for CurvePoint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [at, value] = <[f64; 2]>::deserialize(d)?;
        Ok(CurvePoint {
            at: thousandths(at, "place").map_err(serde::de::Error::custom)?,
            value: thousandths(value, "value").map_err(serde::de::Error::custom)?,
        })
    }
}

/// An empty curve is none. Otherwise 2 to [`MAX_POINTS`] points, the first at 0, the last at 1, in order (two at the
/// same place make a jump).
pub fn check(points: &[CurvePoint]) -> Result<(), String> {
    if points.is_empty() {
        return Ok(());
    }
    if points.len() < 2 || points.len() > MAX_POINTS {
        return Err(format!(
            "an opacity curve has 2 to {MAX_POINTS} points, not {}",
            points.len()
        ));
    }
    if points[0].at != 0 || points[points.len() - 1].at != FULL {
        return Err("an opacity curve starts at 0 and ends at 1".into());
    }
    if points.windows(2).any(|w| w[1].at < w[0].at) {
        return Err("the points of an opacity curve go from left to right".into());
    }
    Ok(())
}

/// The opacity (0–1) at `frac` of the block (0–1, clamped). `None` without a curve.
pub fn value_at(points: &[CurvePoint], frac: f64) -> Option<f64> {
    let first = points.first()?;
    let x = frac.clamp(0.0, 1.0) * f64::from(FULL);
    let v = |p: &CurvePoint| f64::from(p.value) / f64::from(FULL);
    if x <= f64::from(first.at) {
        return Some(v(first));
    }
    for w in points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if x <= f64::from(b.at) {
            let span = f64::from(b.at) - f64::from(a.at);
            if span <= 0.0 {
                return Some(v(b));
            }
            let t = (x - f64::from(a.at)) / span;
            let eased = (1.0 - (std::f64::consts::PI * t).cos()) / 2.0;
            return Some(v(a) + (v(b) - v(a)) * eased);
        }
    }
    points.last().map(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(at: u16, value: u16) -> CurvePoint {
        CurvePoint::new(at, value)
    }

    #[test]
    fn reads_and_writes_places_and_values_from_0_to_1() {
        let c: Vec<CurvePoint> = serde_json::from_str("[[0, 1], [0.6, 1.0], [1, 0.25]]").unwrap();
        assert_eq!(c, [p(0, 1000), p(600, 1000), p(1000, 250)]);
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            "[[0.0,1.0],[0.6,1.0],[1.0,0.25]]"
        );
        assert!(serde_json::from_str::<Vec<CurvePoint>>("[[0, 1.5]]").is_err());
        assert!(serde_json::from_str::<Vec<CurvePoint>>("[[-0.1, 1]]").is_err());
    }

    #[test]
    fn a_curve_spans_the_whole_block_left_to_right() {
        assert!(check(&[]).is_ok());
        assert!(check(&[p(0, 1000), p(1000, 0)]).is_ok());
        assert!(
            check(&[p(0, 1000), p(500, 0), p(500, 1000), p(1000, 0)]).is_ok(),
            "a jump"
        );
        assert!(check(&[p(0, 1000)]).is_err());
        assert!(check(&[p(100, 1000), p(1000, 0)]).is_err());
        assert!(check(&[p(0, 1000), p(900, 0)]).is_err());
        assert!(check(&[p(0, 1000), p(600, 0), p(400, 0), p(1000, 0)]).is_err());
        assert!(check(&[p(0, 0); MAX_POINTS + 1]).is_err());
    }

    #[test]
    fn eases_between_points() {
        let c = [p(0, 1000), p(500, 1000), p(1000, 0)];
        assert_eq!(value_at(&[], 0.3), None);
        assert_eq!(value_at(&c, 0.0), Some(1.0));
        assert_eq!(value_at(&c, 0.4), Some(1.0));
        assert!(
            (value_at(&c, 0.75).unwrap() - 0.5).abs() < 1e-9,
            "half way down"
        );
        let soft = value_at(&c, 0.55).unwrap();
        assert!(soft > 0.97, "starts softly: {soft}");
        assert_eq!(value_at(&c, 1.0), Some(0.0));
        assert_eq!(value_at(&c, 7.0), Some(0.0), "clamped");
        let jump = [p(0, 0), p(500, 0), p(500, 1000), p(1000, 1000)];
        assert_eq!(value_at(&jump, 0.5), Some(0.0));
        assert_eq!(value_at(&jump, 0.51), Some(1.0));
    }
}
