//! Dry run of the stem tagger import: reads `<name>.labels.json` / `<name>.detected.json` next to each WAV in a
//! folder and prints the entries it would make (writes nothing).
//!
//!   cargo run -p track-lib --example tagger_import -- <folder>

use track_lib::{from_tagger, Detected, Labels};

fn read<T: serde::de::DeserializeOwned>(p: &std::path::Path) -> Option<T> {
    let s = std::fs::read_to_string(p).ok()?;
    match serde_json::from_str(&s) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("{}: {e}", p.display());
            None
        }
    }
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .expect("usage: tagger_import <folder>");
    let mut wavs: Vec<_> = std::fs::read_dir(&dir)
        .expect("folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
        .collect();
    wavs.sort();
    for wav in wavs {
        let stem = wav.file_stem().unwrap().to_string_lossy().into_owned();
        let labels: Option<Labels> = read(&wav.with_file_name(format!("{stem}.labels.json")));
        let detected: Option<Detected> = read(&wav.with_file_name(format!("{stem}.detected.json")));
        let path = wav.to_string_lossy().replace('\\', "/");
        match from_tagger(
            uuid::Uuid::nil(),
            &path,
            &stem,
            None,
            labels.as_ref(),
            detected.as_ref(),
        ) {
            Ok(e) => {
                let g = e.grid.unwrap();
                println!(
                    "{stem}\n  artist {:?} title {:?}, {:.1} s, {:.2} BPM, beat 0 at {:.3} s, {:?}, tagged {}",
                    e.artist, e.title, e.duration_s, g.bpm, g.beat0_s, e.status, labels.is_some()
                );
                let secs = e
                    .sections
                    .clone()
                    .or_else(|| detected.as_ref().map(|d| d.sections(g)))
                    .unwrap_or_default();
                for s in secs {
                    println!(
                        "  {:>8.3} .. {:>8.3} beats  bar {:>6.2} .. {:>6.2}  {}{}",
                        s.start,
                        s.end,
                        s.start / 4.0 + 1.0,
                        s.end / 4.0 + 1.0,
                        s.label,
                        if s.has_kicks() { "" } else { " (no kicks)" }
                    );
                }
            }
            Err(err) => println!("{stem}: {err}"),
        }
    }
}
