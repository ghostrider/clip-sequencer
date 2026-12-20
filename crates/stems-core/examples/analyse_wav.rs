//! Runs the stem analyser over a WAV file and writes one CSV row per frame, for tuning on real tracks.
//!
//! `cargo run --release -p stems-core --example analyse_wav -- <in.wav> [out.csv]`
//!
//! Columns: `time_s`, then the normalised level of each stem, `brightness`, each stem's envelope in dB, and the
//! trigger velocity of kick, snare and hats (empty when no trigger). Plot it with
//! `crates/stems-core/scripts/plot_features.py`. Stereo is mixed to mono; any sample rate is used as it is.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::Instant;

use stems_core::{FeatureParams, Stem, StemAnalyser};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let input = args.next().ok_or("usage: analyse_wav <in.wav> [out.csv]")?;
    let output = args
        .next()
        .unwrap_or_else(|| format!("{}.stems.csv", input.trim_end_matches(".wav")));

    let mut reader = hound::WavReader::open(&input)?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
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
        .chunks(channels)
        .map(|c| c.iter().sum::<f32>() / channels as f32)
        .collect();
    let secs = mono.len() as f64 / spec.sample_rate as f64;

    let mut params = FeatureParams::default();
    params.hpss.sample_rate = spec.sample_rate;
    let mut analyser = StemAnalyser::new(params)?;

    let mut out = BufWriter::new(File::create(&output)?);
    let names: Vec<&str> = Stem::ALL.iter().map(|s| s.name()).collect();
    let triggers = [Stem::Kick, Stem::Snare, Stem::Hats];
    write!(out, "time_s")?;
    for n in &names {
        write!(out, ",{n}")?;
    }
    write!(out, ",brightness")?;
    for n in &names {
        write!(out, ",{n}_db")?;
    }
    for s in triggers {
        write!(out, ",{}_trig", s.name())?;
    }
    writeln!(out)?;

    let mut counts = [0usize; 3];
    let mut io_err = None;
    let t0 = Instant::now();
    for block in mono.chunks(512) {
        analyser.push(block, |f| {
            let mut line = format!("{:.4}", f.time_s);
            for v in f.level {
                line.push_str(&format!(",{v:.4}"));
            }
            line.push_str(&format!(",{:.4}", f.brightness));
            for v in f.env_db {
                line.push_str(&format!(",{v:.1}"));
            }
            for (k, s) in triggers.iter().enumerate() {
                match f.onset[s.index()] {
                    Some(v) => {
                        counts[k] += 1;
                        line.push_str(&format!(",{v:.3}"));
                    }
                    None => line.push(','),
                }
            }
            if let Err(e) = writeln!(out, "{line}") {
                io_err.get_or_insert(e);
            }
        });
    }
    if let Some(e) = io_err {
        return Err(e.into());
    }
    out.flush()?;
    let dt = t0.elapsed().as_secs_f64();
    println!(
        "{input}: {secs:.1} s at {} Hz, {channels} ch -> {output}\ntriggers: kick {}, snare {}, hats {}\nanalysed in {dt:.2} s ({:.0}x real time)",
        spec.sample_rate, counts[0], counts[1], counts[2], secs / dt
    );
    Ok(())
}
