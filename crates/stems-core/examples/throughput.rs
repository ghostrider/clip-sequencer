//! How much faster than real time the HPSS analyser runs: `cargo run --release -p stems-core --example throughput`.

use std::time::Instant;

use stems_core::{Hpss, HpssEvent, HpssParams};

fn main() {
    let p = HpssParams::default();
    let secs = 60.0;
    let n = (p.sample_rate as f32 * secs) as usize;
    // Pseudo-random noise plus a tone, so the medians do real work.
    let mut seed = 1u32;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
            0.3 * noise + 0.3 * (i as f32 * 0.03).sin()
        })
        .collect();
    let mut h = Hpss::new(p).unwrap();
    let mut frames = 0usize;
    let t0 = Instant::now();
    for block in x.chunks(128) {
        h.push(block, |e| {
            if let HpssEvent::Fast(_) = e {
                frames += 1
            }
        });
    }
    let dt = t0.elapsed().as_secs_f64();
    println!(
        "{frames} frames of {secs} s audio in {dt:.3} s: {:.0}x real time",
        secs as f64 / dt
    );
}
