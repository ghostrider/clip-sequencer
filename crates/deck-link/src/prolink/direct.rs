//! "Pro DJ Link direct": the decks straight from the Pioneer players and mixer, without the PRO DJ LINK Bridge
//! (`docs/prodjlink-notes.md`). We announce ourselves as player [`super::player()`] all the time; then the players
//! send us their status (port 50002: track, source player and slot, play state, tempo, master). The CDJ-3000s
//! broadcast their playhead every 30 ms (port 50001), the mixer which channels are on air. Title, artist, beat grid
//! and waveforms come from the players' media (export.pdb and ANLZ files), as with TCNet.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::packets::{self, CdjStatus, BEAT_PORT, STATUS_PORT};
use super::{pdb, player, slot_path, ProLink};
use crate::model::*;
use crate::net;

/// A player without status for this long is taken as gone.
const GONE: Duration = Duration::from_secs(5);
/// On-air flags without news for this long are dropped (the mixer left).
const ON_AIR_STALE: Duration = Duration::from_secs(5);
/// A track's analysis is waited for this long.
const FETCH: Duration = Duration::from_secs(40);

/// The hub's key of a track: where it is (source player, slot) and its rekordbox ID. Only rekordbox tracks on USB
/// or SD have one (the analysis is read from there).
pub fn track_key(s: &CdjStatus) -> Option<String> {
    (s.track_type == 1 && s.rekordbox_id != 0 && slot_path(s.slot).is_some())
        .then(|| format!("pdl:{}:{}:{}", s.source, s.slot, s.rekordbox_id))
}

fn parse_key(key: &str) -> Option<(u8, u8, u32)> {
    let mut p = key.strip_prefix("pdl:")?.split(':');
    let r = (
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    );
    p.next().is_none().then_some(r)
}

struct Deck {
    status: CdjStatus,
    seen: Instant,
    /// From the position packets (whole seconds; 0: none yet).
    length_s: u32,
}

/// Title, artist and length (s) from the media's database.
type Meta = Option<(String, String, u16)>;

#[derive(Default)]
struct State {
    decks: BTreeMap<u8, Deck>,
    meta: HashMap<String, Meta>,
    asked: HashSet<String>,
    on_air: Option<(Vec<(u8, bool)>, Instant)>,
    last_status: Option<Instant>,
    /// The status message last sent (sent again only when it changes).
    said: Option<(bool, Option<String>, String)>,
    started: Option<Instant>,
}

impl State {
    fn deck_state(&self, n: u8) -> DeckState {
        let Some(d) = self.decks.get(&n) else {
            return DeckState {
                deck: n,
                ..DeckState::default()
            };
        };
        let s = &d.status;
        let key = track_key(s);
        let meta = key
            .as_ref()
            .and_then(|k| self.meta.get(k).cloned().flatten());
        let length_s = match (d.length_s, &meta) {
            (0, Some((_, _, l))) => *l as f64,
            (l, _) => l as f64,
        };
        let (title, artist) = meta.map(|(t, a, _)| (t, a)).unwrap_or_default();
        DeckState {
            deck: n,
            loaded: s.loaded(),
            playing: s.loaded() && s.playing,
            track_key: key,
            title,
            artist,
            length_s,
            bpm: s.tempo().unwrap_or(0.0),
        }
    }
}

pub async fn run(ev: Events, mut requests: mpsc::Receiver<TrackRequest>, stop: CancellationToken) {
    let fail = |msg: String| {
        let (ev, stop) = (ev.clone(), stop.clone());
        async move {
            ev.status(false, None, msg);
            stop.cancelled().await;
        }
    };
    let Some(pl) = ProLink::start(&stop) else {
        return fail("can't listen on UDP 50000 (Pro DJ Link)".into()).await;
    };
    let beats = match net::udp(BEAT_PORT, true, None) {
        Ok(s) => s,
        Err(e) => return fail(format!("can't listen on UDP {BEAT_PORT}: {e}")).await,
    };
    let status = match net::udp(STATUS_PORT, true, Some(1 << 20)) {
        Ok(s) => s,
        Err(e) => {
            return fail(format!(
                "can't listen on UDP {STATUS_PORT} ({e}): is the PRO DJ LINK Bridge or rekordbox running on this PC?"
            ))
            .await
        }
    };
    pl.hold(true);
    let (meta_tx, mut meta_rx) = mpsc::unbounded_channel::<(String, Meta)>();
    let mut st = State {
        started: Some(Instant::now()),
        ..State::default()
    };
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let (mut b1, mut b2) = ([0u8; 1024], [0u8; 2048]);
    say(&mut st, &ev, &pl);
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            r = beats.recv_from(&mut b1) => {
                if let Ok((n, _)) = r {
                    on_beat_port(&mut st, &ev, &b1[..n]);
                }
            }
            r = status.recv_from(&mut b2) => {
                if let Ok((n, _)) = r {
                    on_status_port(&mut st, &ev, &pl, &meta_tx, &b2[..n]);
                }
            }
            Some(req) = requests.recv() => {
                let pl = pl.clone();
                tokio::spawn(async move {
                    let info = match parse_key(&req.key) {
                        Some((p, slot, id)) => tokio::time::timeout(FETCH, pl.track_on(p, slot, id))
                            .await
                            .ok()
                            .flatten()
                            .and_then(|f| {
                                let from = f.from.clone();
                                let i = super::track_info(&req.key, f, 0.0);
                                if let Some(i) = &i {
                                    log::info!(
                                        "Pro DJ Link: {} from {from}: {} grid markers, {} waveform",
                                        i.title,
                                        i.grid.as_ref().map_or(0, |g| g.markers.len()),
                                        match &i.overview {
                                            Some(o) if o.bands.len() == 3 => "3-band",
                                            Some(_) => "blue",
                                            None => "no",
                                        }
                                    );
                                }
                                i
                            }),
                        None => None,
                    };
                    let _ = req.reply.send(info);
                });
            }
            Some((key, meta)) = meta_rx.recv() => {
                st.meta.insert(key.clone(), meta);
                let ns: Vec<u8> = st
                    .decks
                    .iter()
                    .filter(|(_, d)| track_key(&d.status).as_deref() == Some(key.as_str()))
                    .map(|(n, _)| *n)
                    .collect();
                for n in ns {
                    ev.deck(st.deck_state(n));
                }
            }
            _ = tick.tick() => on_tick(&mut st, &ev, &pl),
        }
    }
    pl.hold(false);
}

fn on_beat_port(st: &mut State, ev: &Events, b: &[u8]) {
    if let Some(p) = packets::position(b) {
        let Some(d) = st.decks.get_mut(&p.device) else {
            return;
        };
        d.length_s = p.length_s;
        let tempo = p.tempo.or(d.status.tempo()).unwrap_or(0.0);
        ev.position(DeckPosition {
            deck: p.device,
            seconds: p.ms as f64 / 1000.0,
            bpm: tempo,
            beat: None,
            at: Some(Instant::now()),
        });
    } else if let Some(v) = packets::on_air(b) {
        let changed = st.on_air.as_ref().is_none_or(|(old, _)| *old != v);
        st.on_air = Some((v.clone(), Instant::now()));
        if changed {
            ev.mixer(|m| {
                let new: BTreeMap<u8, f64> = v
                    .iter()
                    .map(|&(c, on)| (c, if on { 1.0 } else { 0.0 }))
                    .collect();
                std::mem::replace(&mut m.on_air, new) != m.on_air
            });
        }
    }
}

fn on_status_port(
    st: &mut State,
    ev: &Events,
    pl: &Arc<ProLink>,
    meta_tx: &mpsc::UnboundedSender<(String, Meta)>,
    b: &[u8],
) {
    if let Some((_, master)) = packets::mixer_master(b) {
        if master {
            ev.mixer(|m| m.master.take().is_some());
        }
        return;
    }
    let Some(s) = packets::cdj_status(b) else {
        return;
    };
    if !(1..=6).contains(&s.device) || s.device == player() {
        return;
    }
    st.last_status = Some(Instant::now());
    let n = s.device;
    let key = track_key(&s);
    if let Some(k) = key.clone().filter(|k| st.asked.insert(k.clone())) {
        let (pl, tx) = (pl.clone(), meta_tx.clone());
        let (src, slot, id) = (s.source, s.slot, s.rekordbox_id);
        tokio::spawn(async move {
            let t: Option<pdb::Track> = pl.meta_on(src, slot, id).await;
            if t.is_none() {
                log::info!(
                    "Pro DJ Link: track {id} not found on player {src}'s media (slot {slot})"
                );
            }
            let _ = tx.send((k, t.map(|t| (t.title, t.artist, t.duration))));
        });
    }
    let master = s.master;
    match st.decks.get_mut(&n) {
        Some(d) => {
            if track_key(&d.status) != key {
                d.length_s = 0;
            }
            d.status = s;
            d.seen = Instant::now();
        }
        None => {
            log::info!("Pro DJ Link: status from player {n}");
            st.decks.insert(
                n,
                Deck {
                    status: s,
                    seen: Instant::now(),
                    length_s: 0,
                },
            );
        }
    }
    ev.deck(st.deck_state(n));
    ev.mixer(|m| m.set_master(n, master));
}

fn on_tick(st: &mut State, ev: &Events, pl: &ProLink) {
    let gone: Vec<u8> = st
        .decks
        .iter()
        .filter(|(_, d)| d.seen.elapsed() > GONE)
        .map(|(n, _)| *n)
        .collect();
    for n in gone {
        log::info!("Pro DJ Link: no status from player {n} any more");
        st.decks.remove(&n);
        ev.deck(st.deck_state(n));
        ev.mixer(|m| m.set_master(n, false));
    }
    if st
        .on_air
        .as_ref()
        .is_some_and(|(_, t)| t.elapsed() > ON_AIR_STALE)
    {
        st.on_air = None;
        ev.mixer(|m| !std::mem::take(&mut m.on_air).is_empty());
    }
    say(st, ev, pl);
}

/// The connection status: the devices seen, and whether their status reaches us.
fn say(st: &mut State, ev: &Events, pl: &ProLink) {
    let devices = pl.devices();
    let me = player();
    let players: Vec<u8> = devices
        .iter()
        .filter(|d| d.player)
        .map(|d| d.number)
        .collect();
    let mut names: Vec<(String, usize)> = Vec::new();
    for d in &devices {
        match names.iter_mut().find(|(n, _)| *n == d.name) {
            Some((_, c)) => *c += 1,
            None => names.push((d.name.clone(), 1)),
        }
    }
    let device = (!names.is_empty()).then(|| {
        names
            .iter()
            .map(|(n, c)| {
                if *c > 1 {
                    format!("{n} ×{c}")
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    });
    let quiet = st.last_status.is_none_or(|t| t.elapsed() > GONE)
        && st.started.is_some_and(|t| t.elapsed() > GONE);
    let list = |v: &[u8]| v.iter().map(u8::to_string).collect::<Vec<_>>().join(", ");
    let (connected, message) = if players.is_empty() {
        (
            false,
            "no Pro DJ Link players seen yet; waiting…".to_owned(),
        )
    } else if let Some(d) = devices.iter().find(|d| d.number == me) {
        (
            false,
            format!(
                "{} uses player number {me}: choose another one under \"As player\"",
                d.name
            ),
        )
    } else if quiet {
        (
            false,
            format!(
                "players {} seen, but no status from them (as player {me}); is the PRO DJ LINK Bridge running on this PC, or the firewall closed for UDP 50002?",
                list(&players)
            ),
        )
    } else {
        let with: Vec<u8> = st.decks.keys().copied().collect();
        (true, format!("players {} as player {me}", list(&with)))
    };
    let now = (connected, device, message);
    if st.said.as_ref() != Some(&now) {
        ev.status(now.0, now.1.clone(), now.2.clone());
        st.said = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prolink::packets::tests::status;

    #[test]
    fn keys_say_where_the_track_is() {
        let s = packets::cdj_status(&status(2, 3, 78, true)).unwrap();
        let k = track_key(&s).unwrap();
        assert_eq!(k, "pdl:3:3:78");
        assert_eq!(parse_key(&k), Some((3, 3, 78)));
        assert_eq!(parse_key("pdl:3:3"), None);
        assert_eq!(parse_key("tcnet:x"), None);
        let mut s = s;
        s.slot = 6; // streaming: nothing to read
        assert_eq!(track_key(&s), None);
    }

    #[test]
    fn deck_state_from_status_and_database() {
        let mut st = State::default();
        let s = packets::cdj_status(&status(2, 3, 78, true)).unwrap();
        st.decks.insert(
            2,
            Deck {
                status: s,
                seen: Instant::now(),
                length_s: 0,
            },
        );
        st.meta.insert(
            "pdl:3:3:78".into(),
            Some(("Namatik".into(), "Alan Cerra".into(), 479)),
        );
        let d = st.deck_state(2);
        assert!(d.loaded && d.playing);
        assert_eq!(
            (d.title.as_str(), d.artist.as_str(), d.length_s),
            ("Namatik", "Alan Cerra", 479.0)
        );
        assert_eq!(d.track_key.as_deref(), Some("pdl:3:3:78"));
        assert!((d.bpm - 125.66).abs() < 0.01);
        st.decks.get_mut(&2).unwrap().length_s = 480;
        assert_eq!(
            st.deck_state(2).length_s,
            480.0,
            "the player's length first"
        );
        assert!(!st.deck_state(1).loaded, "no status: empty");
    }
}
