//! Follows the decks on the console: status, deck changes, positions once a second, mixer changes (at most 4
//! times a second), and each new track's analysis (waveform points, grid markers, BPM).
//!
//!   cargo run -p deck-link --example decks -- stagelinq|tcnet [seconds]

use std::time::Duration;

use deck_link::{DeckHub, SourceKind};

#[tokio::main]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let mut args = std::env::args().skip(1);
    let kind = match args.next().as_deref() {
        Some("stagelinq") => SourceKind::Stagelinq,
        Some("tcnet") => SourceKind::Tcnet,
        _ => {
            eprintln!("usage: decks stagelinq|tcnet [seconds]");
            std::process::exit(2);
        }
    };
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(30);
    let hub = DeckHub::new(std::env::temp_dir().join("deck-link-example"));
    hub.set_source(kind);
    let (mut decks, positions, mut mixer) = (hub.decks(), hub.positions(), hub.mixer());
    let mut mixer_tick = tokio::time::interval(Duration::from_millis(250));
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let end = tokio::time::sleep(Duration::from_secs(secs));
    tokio::pin!(end);
    let mut seen = std::collections::HashSet::new();
    loop {
        tokio::select! {
            _ = &mut end => break,
            _ = decks.changed() => {
                let all = decks.borrow_and_update().clone();
                for d in all.values() {
                    println!("deck {}: loaded {} playing {} {:?} \"{}\" / \"{}\" {:.1} s {:.2} BPM",
                        d.deck, d.loaded, d.playing, d.track_key, d.title, d.artist, d.length_s, d.bpm);
                    if let Some(k) = d.track_key.clone().filter(|k| seen.insert(k.clone())) {
                        let hub = hub.clone();
                        tokio::spawn(async move {
                            match hub.track(&k).await {
                                Some(t) => println!("track {k}: overview {:?} points, detail {:?}, grid {:?} markers, {:.2} BPM",
                                    t.overview.as_ref().map(|o| o.points), t.detail.as_ref().map(|o| o.points),
                                    t.grid.as_ref().map(|g| g.markers.len()), t.bpm),
                                None => println!("track {k}: none"),
                            }
                        });
                    }
                }
            }
            _ = mixer_tick.tick() => {
                if mixer.has_changed().unwrap_or(false) {
                    let m = mixer.borrow_and_update().clone();
                    let f = |v: &std::collections::BTreeMap<u8, f64>| v.iter().map(|(d, x)| format!("{d}: {x:.2}")).collect::<Vec<_>>().join(", ");
                    println!("mixer crossfader {:?} faders [{}] on air [{}]",
                        m.crossfader.map(|x| (x * 100.0).round() / 100.0), f(&m.faders), f(&m.on_air));
                }
            }
            _ = tick.tick() => {
                let p = positions.borrow().clone();
                let line: Vec<String> = p.values().map(|p| format!("{}: {:.2} s", p.deck, p.seconds)).collect();
                if !line.is_empty() { println!("positions {}", line.join(", ")); }
            }
        }
    }
    hub.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
}
