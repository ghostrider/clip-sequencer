//! Three-band waveform of a whole track (SPEC §17, `waveform.bin`): bass, mids and highs, one byte each per 10 ms.
//! Made at import from the decoded audio; the Decks tab draws it for tracks whose player sends no waveform, and it
//! is what the player's overview is compared with to align a library entry with the track on a deck.
//!
//! Bands: bass below 200 Hz, mids 200 Hz–4 kHz, highs above 4 kHz (2nd-order Butterworth sections, twice each).
//! A value is the band's RMS level over the 10 ms, scaled per track so that the band's 99th percentile lands on a
//! fixed level (bass 240, mids 110, highs 120: the proportions of the Denon overview, so both look alike).
//!
//! File format (little endian): `SQWF`, u8 version (1), u8 bands (3), u16 0, f32 seconds per frame, u32 frames,
//! then `frames × bands` bytes, interleaved (bass, mids, highs of frame 0, then frame 1, …).

/// Seconds per frame (nominal: the file holds the exact step, a whole number of samples, e.g. 221 / 22050 s).
pub const STEP_S: f32 = 0.01;
const MAGIC: &[u8; 4] = b"SQWF";
const VERSION: u8 = 1;
const HEADER: usize = 16;
/// Level of the 99th percentile per band (see the module doc).
const TARGET: [f32; 3] = [240.0, 110.0, 120.0];

/// A track's three-band waveform.
#[derive(Debug, Clone, PartialEq)]
pub struct Waveform {
    pub step_s: f32,
    /// Per frame: bass, mids, highs (0..255).
    pub frames: Vec<[u8; 3]>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum WaveformError {
    #[error("not a waveform file")]
    NotAWaveform,
    #[error("waveform file version {0} is not supported")]
    Version(u8),
    #[error("waveform file is cut short")]
    Short,
}

/// One biquad section (RBJ cookbook), direct form I.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn new(high: bool, hz: f32, sample_rate: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * hz / sample_rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b = if high {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        } else {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        };
        Self {
            b: b.map(|v| v / a0),
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// A chain of sections: (high pass?, Hz), each used twice.
struct Chain(Vec<Biquad>);

impl Chain {
    fn new(parts: &[(bool, f32)], sample_rate: f32) -> Self {
        let nyq = sample_rate * 0.45;
        Self(
            parts
                .iter()
                .flat_map(|&(high, hz)| {
                    let f = Biquad::new(high, hz.min(nyq), sample_rate);
                    [f, f]
                })
                .collect(),
        )
    }
    fn run(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, f| f.run(v))
    }
}

impl Waveform {
    /// The waveform of a mono signal.
    pub fn compute(mono: &[f32], sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let mut bands = [
            Chain::new(&[(false, 200.0)], sr),
            Chain::new(&[(true, 200.0), (false, 4000.0)], sr),
            Chain::new(&[(true, 4000.0)], sr),
        ];
        let hop = ((sample_rate as f32 * STEP_S).round() as usize).max(1);
        let mut rms: Vec<[f32; 3]> = Vec::with_capacity(mono.len() / hop + 1);
        for chunk in mono.chunks(hop) {
            let mut sum = [0f32; 3];
            for &x in chunk {
                for (s, b) in sum.iter_mut().zip(bands.iter_mut()) {
                    let y = b.run(x);
                    *s += y * y;
                }
            }
            rms.push(sum.map(|s| (s / chunk.len() as f32).sqrt()));
        }
        let mut scale = [0f32; 3];
        for (b, s) in scale.iter_mut().enumerate() {
            let mut v: Vec<f32> = rms.iter().map(|f| f[b]).collect();
            v.sort_by(f32::total_cmp);
            let p99 = v.get(v.len() * 99 / 100).copied().unwrap_or(0.0);
            *s = if p99 > 1e-6 { TARGET[b] / p99 } else { 0.0 };
        }
        let frames = rms
            .iter()
            .map(|f| [0, 1, 2].map(|b| (f[b] * scale[b]).round().clamp(0.0, 255.0) as u8))
            .collect();
        Self {
            step_s: (hop as f64 / sample_rate as f64) as f32,
            frames,
        }
    }

    /// Length in seconds.
    pub fn duration_s(&self) -> f64 {
        self.frames.len() as f64 * self.step_s as f64
    }

    /// The file contents (see the module doc).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + self.frames.len() * 3);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&[VERSION, 3, 0, 0]);
        out.extend_from_slice(&self.step_s.to_le_bytes());
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        for f in &self.frames {
            out.extend_from_slice(f);
        }
        out
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, WaveformError> {
        if b.len() < HEADER || &b[..4] != MAGIC {
            return Err(WaveformError::NotAWaveform);
        }
        if b[4] != VERSION || b[5] != 3 {
            return Err(WaveformError::Version(b[4]));
        }
        let step_s = f32::from_le_bytes(b[8..12].try_into().unwrap());
        let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        if step_s.is_nan() || step_s <= 0.0 {
            return Err(WaveformError::NotAWaveform);
        }
        let body = b.get(HEADER..HEADER + n * 3).ok_or(WaveformError::Short)?;
        Ok(Self {
            step_s,
            frames: body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32, sr: u32) -> Vec<f32> {
        (0..(secs * sr as f32) as usize)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / sr as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn bands_follow_the_frequency() {
        let sr = 22050;
        // 1 s bass, 1 s mid, 1 s high: each second is loud in its own band only.
        let mut x = tone(60.0, 1.0, sr);
        x.extend(tone(1000.0, 1.0, sr));
        x.extend(tone(8000.0, 1.0, sr));
        let w = Waveform::compute(&x, sr);
        assert_eq!(w.frames.len(), 300);
        assert_eq!(w.step_s, 221.0 / 22050.0, "a whole number of samples");
        assert_eq!(Waveform::compute(&x[..4800], 48000).step_s, 0.01);
        let mean = |a: usize, b: usize| {
            let mut s = [0f32; 3];
            for f in &w.frames[a..b] {
                for k in 0..3 {
                    s[k] += f[k] as f32 / (b - a) as f32;
                }
            }
            s
        };
        let (lo, mid, hi) = (mean(20, 90), mean(120, 190), mean(220, 290));
        assert!(lo[0] > 200.0 && lo[1] < 40.0 && lo[2] < 10.0, "{lo:?}");
        assert!(mid[1] > 90.0 && mid[0] < 40.0 && mid[2] < 30.0, "{mid:?}");
        assert!(hi[2] > 100.0 && hi[0] < 10.0 && hi[1] < 40.0, "{hi:?}");
    }

    #[test]
    fn file_round_trip() {
        let w = Waveform {
            step_s: STEP_S,
            frames: vec![[1, 2, 3], [250, 0, 7]],
        };
        let b = w.to_bytes();
        assert_eq!(b.len(), 16 + 6);
        assert_eq!(Waveform::from_bytes(&b).unwrap(), w);
        assert_eq!(Waveform::from_bytes(&b[..20]), Err(WaveformError::Short));
        assert_eq!(
            Waveform::from_bytes(b"nope"),
            Err(WaveformError::NotAWaveform)
        );
        let mut v2 = b.clone();
        v2[4] = 2;
        assert_eq!(Waveform::from_bytes(&v2), Err(WaveformError::Version(2)));
    }
}
