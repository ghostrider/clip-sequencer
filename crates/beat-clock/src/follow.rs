//! Which deck leads and where its beat is. The incoming MIDI clock is followed the same way, as deck [`MIDI`].

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::{BAR, PPQN};

/// A playhead further off than this (beats) has jumped (seek, loop, scratch); less is network jitter.
const JUMP: f64 = 0.25;
/// A jump by whole beats, within this: a loop or beat jump.
const ON_BEAT: f64 = 0.1;
/// How long a playhead must run steadily before the clock moves to it.
const STEADY: Duration = Duration::from_millis(200);
/// After a jump by whole beats it must run longer than this (beats): the beat still fits, and loops up to a bar
/// would otherwise throw the clock back on every round.
const STEADY_AFTER_LOOP: f64 = 4.1;
/// A deck without positions for this long is gone.
const STALE: Duration = Duration::from_millis(1500);
/// The clock runs on this long after the leading deck stopped.
const HOLD: Duration = Duration::from_millis(500);
/// Below this a deck counts as silent (like the Decks tab's on air).
const SILENT: f64 = 0.02;
/// Another deck must be this much louder to take over.
const LOUDER: f64 = 0.1;

/// A bar start noticed later than this (seconds) is missed: the next one counts.
const LATE: f64 = 0.05;

/// The MIDI clock (or Resolume's tempo clock) as a deck: it is the only one while it is the source.
pub const MIDI: u8 = 0;

/// What is known about a playing deck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    /// Beat as the device counts it (multiples of 4 are downbeats).
    pub beat: f64,
    /// Bar lines moved by this many beats (the Decks tab's bars ◀ ▶): bar beat = `beat` − `shift`.
    pub shift: i64,
    /// Live tempo, with pitch.
    pub bpm: f64,
    pub at: Instant,
    /// Already smoothed, and a jump is meant (MIDI Start): taken as it is, the clock moves with the next bar start.
    pub exact: bool,
}

/// `t` moved by some seconds (negative: back).
pub(crate) fn moved(t: Instant, secs: f64) -> Instant {
    if secs >= 0.0 {
        t + Duration::from_secs_f64(secs)
    } else {
        t.checked_sub(Duration::from_secs_f64(-secs)).unwrap_or(t)
    }
}

/// Beats over time at a constant tempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub beat: f64,
    pub at: Instant,
    /// Beats per second.
    pub bps: f64,
}

impl Line {
    pub fn beat_at(&self, t: Instant) -> f64 {
        let dt = if t >= self.at {
            (t - self.at).as_secs_f64()
        } else {
            -(self.at - t).as_secs_f64()
        };
        self.beat + dt * self.bps
    }
    pub fn time_of(&self, beat: f64) -> Instant {
        moved(self.at, (beat - self.beat) / self.bps)
    }
    pub fn bpm(&self) -> f64 {
        self.bps * 60.0
    }
}

/// One playing deck, smoothed.
#[derive(Debug, Clone)]
struct Track {
    /// In device beats.
    line: Line,
    shift: i64,
    /// Changes when the playhead jumped or the bar lines moved: the clock then changes over on a bar start.
    epoch: u64,
    since: Instant,
    after_loop: bool,
    exact: bool,
    /// Last bar seen by `advance`.
    bar: Option<i64>,
}

impl Track {
    fn bar_line(&self) -> Line {
        Line {
            beat: self.line.beat - self.shift as f64,
            ..self.line
        }
    }
    fn steady(&self, now: Instant) -> bool {
        let t = now.saturating_duration_since(self.since);
        self.exact
            || (t >= STEADY
                && (!self.after_loop || t.as_secs_f64() * self.line.bps > STEADY_AFTER_LOOP))
    }
}

/// Why a deck leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Chosen by hand.
    Manual,
    /// The device says it is the tempo master.
    Master,
    /// The loudest (channel fader and crossfader, or the device's on-air value).
    Loudest,
    /// It plays, and nothing says more.
    Playing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The clock (re)starts on this bar start; the tick `beat × 24` follows. `before`: where the clock was at that
    /// moment (None: it stood still).
    Lock {
        deck: u8,
        beat: i64,
        at: Instant,
        before: Option<f64>,
    },
    /// Tick number `n` (beat × 24).
    Tick { n: i64, at: Instant },
    /// The leading deck stopped.
    Halt,
}

#[derive(Debug, Clone)]
struct Out {
    deck: u8,
    epoch: u64,
    line: Line,
    next_tick: i64,
    /// Since when no deck leads.
    idle: Option<Instant>,
    /// Its deck went silent on the network (no stop came): the clock runs on as it was.
    lost: bool,
}

#[derive(Default)]
pub struct Follower {
    tracks: BTreeMap<u8, Track>,
    levels: BTreeMap<u8, f64>,
    master: Option<u8>,
    manual: Option<u8>,
    chosen: Option<(u8, Why)>,
    out: Option<Out>,
    epochs: u64,
    /// Run on when the leading deck goes silent on the network (instead of stopping).
    coast: bool,
}

impl Follower {
    /// Lead with this deck, or choose by itself (None).
    pub fn set_manual(&mut self, deck: Option<u8>) {
        self.manual = deck;
    }
    /// Run on at the last tempo when the leading deck's news stops (a hung network), until it comes back or is
    /// reported stopped. Off: the clock stops then, as when nothing plays.
    pub fn set_coast(&mut self, on: bool) {
        self.coast = on;
    }
    /// The clock runs on without news from its deck (see [`Follower::set_coast`]).
    pub fn lost(&self) -> bool {
        self.out.as_ref().is_some_and(|o| o.lost)
    }
    /// The deck the device calls its tempo master, if it says so.
    pub fn set_master(&mut self, deck: Option<u8>) {
        self.master = deck;
    }
    /// How audible each deck is (0..1); a deck that is missing is not known.
    pub fn set_levels(&mut self, levels: BTreeMap<u8, f64>) {
        self.levels = levels;
    }

    /// A deck's playhead; None: it doesn't play, or has no beat grid.
    pub fn observe(&mut self, deck: u8, o: Option<Observation>) {
        let Some(o) = o.filter(|o| o.beat.is_finite() && (20.0..=999.0).contains(&o.bpm)) else {
            self.tracks.remove(&deck);
            // Reported stopped: no more running on.
            if let Some(out) = self.out.as_mut().filter(|out| out.deck == deck) {
                out.lost = false;
            }
            return;
        };
        let bps = o.bpm / 60.0;
        self.epochs += 1;
        let epoch = self.epochs;
        let fresh = |after_loop| Track {
            line: Line {
                beat: o.beat,
                at: o.at,
                bps,
            },
            shift: o.shift,
            epoch,
            since: o.at,
            after_loop,
            exact: o.exact,
            bar: None,
        };
        let Some(t) = self.tracks.get_mut(&deck) else {
            self.tracks.insert(deck, fresh(false));
            return;
        };
        if o.at < t.line.at {
            return;
        }
        let est = t.line.beat_at(o.at);
        let err = o.beat - est;
        if err.abs() > JUMP {
            *t = fresh(!o.exact && (err - err.round()).abs() < ON_BEAT);
            return;
        }
        if o.exact {
            t.line = Line {
                beat: o.beat,
                at: o.at,
                bps,
            };
            return;
        }
        // Steer towards the reported playhead: updates jitter by some ms. Quicker while new.
        let young = o.at.saturating_duration_since(t.since) < Duration::from_secs(1);
        t.line = Line {
            beat: est + err * if young { 0.3 } else { 0.1 },
            at: o.at,
            bps,
        };
        if t.shift != o.shift {
            t.shift = o.shift;
            t.epoch = epoch;
            t.after_loop = false;
            t.bar = None;
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.levels.clear();
        self.master = None;
    }

    /// The deck that should lead now.
    fn choose(&self) -> Option<(u8, Why)> {
        let plays = |d: u8| self.tracks.contains_key(&d);
        if let Some(d) = self.manual {
            return plays(d).then_some((d, Why::Manual));
        }
        let level = |d: u8| self.levels.get(&d).copied();
        let audible = |d: u8| level(d).is_none_or(|l| l > SILENT);
        if let Some(d) = self.master.filter(|d| plays(*d) && audible(*d)) {
            return Some((d, Why::Master));
        }
        let now = self.chosen.map(|c| c.0).filter(|d| plays(*d));
        let known: Vec<(u8, f64)> = self
            .tracks
            .keys()
            .filter_map(|d| level(*d).filter(|l| *l > SILENT).map(|l| (*d, l)))
            .collect();
        // Ties: the lower deck number.
        let best = known
            .iter()
            .copied()
            .reduce(|a, b| if b.1 > a.1 { b } else { a });
        if let Some((d, l)) = best {
            let stay = now.filter(|n| level(*n).is_some_and(|nl| nl > SILENT && l - nl < LOUDER));
            return Some((stay.unwrap_or(d), Why::Loudest));
        }
        now.or_else(|| self.tracks.keys().next().copied())
            .map(|d| (d, Why::Playing))
    }

    /// The leading deck and why (it may still wait for its bar start, see [`Follower::locked`]).
    pub fn leader(&self) -> Option<(u8, Why)> {
        self.chosen
    }
    /// The deck the clock runs on now.
    pub fn locked(&self) -> Option<u8> {
        self.out.as_ref().map(|o| o.deck)
    }
    /// The clock as it runs now, in bar beats.
    pub fn line(&self) -> Option<Line> {
        self.out.as_ref().map(|o| o.line)
    }

    /// Everything due up to `now`, sent `shift` seconds ahead of the music (negative: after it).
    pub fn advance(&mut self, now: Instant, shift: f64, events: &mut Vec<Event>) {
        let music = moved(now, shift);
        let out_deck = self.out.as_ref().map(|o| o.deck);
        let mut gone = false;
        self.tracks.retain(|d, t| {
            let keep = now.saturating_duration_since(t.line.at) < STALE;
            gone |= !keep && Some(*d) == out_deck;
            keep
        });
        if gone && self.coast {
            if let Some(o) = &mut self.out {
                o.lost = true;
            }
        }
        self.chosen = self.choose();

        // A bar start of each deck since the last call.
        let mut crossed: BTreeMap<u8, i64> = BTreeMap::new();
        for (d, t) in &mut self.tracks {
            let beat = t.bar_line().beat_at(music);
            let bar = (beat / BAR as f64).floor() as i64;
            let late = (beat - (bar * BAR) as f64) / t.line.bps;
            if t.bar.map_or(t.exact, |b| bar > b) && late < LATE {
                crossed.insert(*d, bar);
            }
            // Not backwards: a small correction around a bar line must not count it twice.
            t.bar = Some(t.bar.map_or(bar, |b| b.max(bar)));
        }

        let lead = self
            .chosen
            .and_then(|(d, _)| Some((d, self.tracks.get(&d)?)));
        if let Some(o) = &mut self.out {
            // Follow the deck the clock runs on, as long as it plays on undisturbed; else run on as it was.
            if let Some(t) = self.tracks.get(&o.deck).filter(|t| t.epoch == o.epoch) {
                o.line = t.bar_line();
            }
            o.idle = match lead {
                Some(_) => None,
                None if o.lost => None,
                None => o.idle.or(Some(now)),
            };
            if o.idle
                .is_some_and(|t| now.saturating_duration_since(t) >= HOLD)
            {
                self.out = None;
                events.push(Event::Halt);
                return;
            }
        }
        let change = lead.filter(|(d, t)| {
            self.out
                .as_ref()
                .is_none_or(|o| (o.deck, o.epoch) != (*d, t.epoch))
        });
        if let Some((d, t)) = change {
            if let Some(bar) = crossed.get(&d).filter(|_| t.steady(now)) {
                let line = t.bar_line();
                let beat = bar * BAR;
                let at = moved(line.time_of(beat as f64), -shift).min(now);
                let before = self.out.as_mut().map(|o| {
                    ticks(o, at, shift, false, events);
                    o.line.beat_at(moved(at, shift))
                });
                events.push(Event::Lock {
                    deck: d,
                    beat,
                    at,
                    before,
                });
                self.out = Some(Out {
                    deck: d,
                    epoch: t.epoch,
                    line,
                    next_tick: beat * PPQN,
                    idle: None,
                    lost: false,
                });
            }
        }
        if let Some(o) = &mut self.out {
            ticks(o, now, shift, true, events);
        }
    }
}

/// The ticks due up to `now` (`including` that moment).
fn ticks(o: &mut Out, now: Instant, shift: f64, including: bool, events: &mut Vec<Event>) {
    let x = o.line.beat_at(moved(now, shift)) * PPQN as f64;
    let last = if including {
        (x + 1e-6).floor()
    } else {
        (x - 1e-6).ceil() - 1.0
    } as i64;
    if last - o.next_tick > PPQN {
        // A stalled machine: go on from here instead of a burst.
        o.next_tick = last;
    }
    while o.next_tick <= last {
        events.push(Event::Tick {
            n: o.next_tick,
            at: moved(o.line.time_of(o.next_tick as f64 / PPQN as f64), -shift).min(now),
        });
        o.next_tick += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decks played against a simulated time: positions every 33 ms with jitter, the clock every ms.
    struct Sim {
        f: Follower,
        t0: Instant,
        ms: u64,
        shift: f64,
        /// deck -> (beat at ms 0 of the run, bpm, shift)
        decks: BTreeMap<u8, (f64, f64, i64)>,
        ev: Vec<(u64, Event)>,
    }
    impl Sim {
        fn new() -> Sim {
            Sim {
                f: Follower::default(),
                t0: Instant::now() + Duration::from_secs(10),
                ms: 0,
                shift: 0.0,
                decks: BTreeMap::new(),
                ev: Vec::new(),
            }
        }
        fn now(&self) -> Instant {
            self.t0 + Duration::from_millis(self.ms)
        }
        fn beat(&self, d: u8) -> f64 {
            let (b, bpm, _) = self.decks[&d];
            b + self.ms as f64 / 60000.0 * bpm
        }
        /// Puts a deck's playhead on `beat` now.
        fn put(&mut self, d: u8, beat: f64, bpm: f64) {
            let shift = self.decks.get(&d).map_or(0, |x| x.2);
            self.decks
                .insert(d, (beat - self.ms as f64 / 60000.0 * bpm, bpm, shift));
        }
        fn stop(&mut self, d: u8) {
            self.decks.remove(&d);
            self.f.observe(d, None);
        }
        fn run(&mut self, ms: u64) -> Vec<Event> {
            let from = self.ev.len();
            for _ in 0..ms {
                self.ms += 1;
                if self.ms.is_multiple_of(33) {
                    let jitter = [0.0, 0.02, -0.02, 0.01][(self.ms / 33 % 4) as usize];
                    for d in self.decks.keys().copied().collect::<Vec<_>>() {
                        let o = Observation {
                            beat: self.beat(d) + jitter,
                            shift: self.decks[&d].2,
                            bpm: self.decks[&d].1,
                            at: self.now(),
                            exact: false,
                        };
                        self.f.observe(d, Some(o));
                    }
                }
                let mut ev = Vec::new();
                self.f.advance(self.now(), self.shift, &mut ev);
                self.ev.extend(ev.into_iter().map(|e| (self.ms, e)));
            }
            self.ev[from..].iter().map(|e| e.1.clone()).collect()
        }
    }
    fn locks(ev: &[Event]) -> Vec<(u8, i64)> {
        ev.iter()
            .filter_map(|e| match e {
                Event::Lock { deck, beat, .. } => Some((*deck, *beat)),
                _ => None,
            })
            .collect()
    }
    fn tick_numbers(ev: &[Event]) -> Vec<i64> {
        ev.iter()
            .filter_map(|e| match e {
                Event::Tick { n, .. } => Some(*n),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn starts_on_a_bar_and_ticks_without_gaps() {
        let mut s = Sim::new();
        s.put(1, 5.5, 120.0);
        let ev = s.run(10_000); // beat 25.5 at the end
        assert_eq!(locks(&ev), vec![(1, 8)]);
        let n = tick_numbers(&ev);
        assert_eq!(n[0], 8 * PPQN);
        assert!(n.windows(2).all(|w| w[1] == w[0] + 1), "{n:?}");
        assert!((n[n.len() - 1] - (25.5 * 24.0) as i64).abs() <= 2);
        let line = s.f.line().unwrap();
        assert!((line.beat_at(s.now()) - s.beat(1)).abs() < 0.01);
    }

    #[test]
    fn a_shift_sends_everything_ahead_of_the_music_or_after_it() {
        for shift in [0.2, -0.2, 4.0, -4.0] {
            let mut s = Sim::new();
            s.shift = shift;
            s.put(1, 5.5, 120.0);
            s.run(12_000);
            let (_, last) = s.ev.last().unwrap();
            let Event::Tick { n, .. } = last else {
                panic!()
            };
            let want = (s.beat(1) + shift * 2.0) * PPQN as f64;
            assert!((*n as f64 - want).abs() < 1.6, "{shift}: {n} {want}");
        }
    }

    #[test]
    fn a_midi_start_is_taken_at_once_or_on_the_next_bar_with_a_lead() {
        for (shift, first) in [(0.0, 0), (0.2, 4)] {
            let mut f = Follower::default();
            let t0 = Instant::now() + Duration::from_secs(10);
            let mut ev = Vec::new();
            for ms in 0..2500u64 {
                let at = t0 + Duration::from_millis(ms);
                if ms % 20 == 0 {
                    let o = Observation {
                        beat: ms as f64 / 500.0,
                        shift: 0,
                        bpm: 120.0,
                        at,
                        exact: true,
                    };
                    f.observe(MIDI, Some(o));
                }
                f.advance(at, shift, &mut ev);
            }
            assert_eq!(locks(&ev), vec![(MIDI, first)]);
        }
    }

    #[test]
    fn the_louder_deck_takes_over_on_its_own_bar_start() {
        let mut s = Sim::new();
        s.f.set_levels(BTreeMap::from([(1, 1.0), (2, 0.0)]));
        s.put(1, 0.0, 120.0);
        s.put(2, 101.3, 126.0);
        s.run(9_000);
        assert_eq!(s.f.locked(), Some(1));
        s.f.set_levels(BTreeMap::from([(1, 0.6), (2, 0.65)]));
        s.run(3_000);
        assert_eq!(s.f.locked(), Some(1), "hardly louder: no change");
        s.f.set_levels(BTreeMap::from([(1, 0.2), (2, 1.0)]));
        let b = s.beat(2);
        let ev = s.run(2_500);
        let want = (b / 4.0).ceil() as i64 * 4;
        assert_eq!(locks(&ev), vec![(2, want)]);
        assert!((s.f.line().unwrap().bpm() - 126.0).abs() < 0.01);
    }

    #[test]
    fn master_flag_first_unless_that_deck_is_silent_and_by_hand_before_both() {
        let mut s = Sim::new();
        s.f.set_levels(BTreeMap::from([(1, 1.0), (2, 0.5)]));
        s.f.set_master(Some(2));
        s.put(1, 0.0, 120.0);
        s.put(2, 0.0, 120.0);
        s.run(3_000);
        assert_eq!(s.f.leader(), Some((2, Why::Master)));
        s.f.set_levels(BTreeMap::from([(1, 1.0), (2, 0.0)]));
        s.run(10);
        assert_eq!(s.f.leader(), Some((1, Why::Loudest)));
        s.f.set_manual(Some(2));
        s.run(10);
        assert_eq!(s.f.leader(), Some((2, Why::Manual)));
    }

    #[test]
    fn moving_the_bar_lines_applies_on_the_next_new_bar_start() {
        let mut s = Sim::new();
        s.put(1, 0.0, 120.0);
        s.run(5_000); // beat 10
        assert_eq!(s.f.locked(), Some(1));
        s.decks.get_mut(&1).unwrap().2 = 1; // device beat 13 is now a bar start (bar beat 12)
        let ev = s.run(1_400); // up to device beat 12.8
        assert!(locks(&ev).is_empty(), "the old bar runs on");
        let ev = s.run(400);
        assert_eq!(locks(&ev), vec![(1, 12)]);
        let Some(Event::Lock {
            before: Some(b), ..
        }) = ev.iter().find(|e| matches!(e, Event::Lock { .. }))
        else {
            panic!()
        };
        assert!((b - 13.0).abs() < 0.05, "{b}");
    }

    #[test]
    fn short_loops_do_not_disturb_the_clock() {
        let mut s = Sim::new();
        s.put(1, 0.0, 120.0);
        s.run(8_000); // beat 16
        s.ev.clear();
        // A one-beat loop over a downbeat, 16 times (8 s).
        for _ in 0..16 {
            s.put(1, 16.0, 120.0);
            s.run(500);
        }
        let ev: Vec<Event> = s.ev.iter().map(|e| e.1.clone()).collect();
        assert!(locks(&ev).is_empty(), "{:?}", locks(&ev));
        let n = tick_numbers(&ev);
        assert!(n.windows(2).all(|w| w[1] == w[0] + 1));
        assert!((n.len() as i64 - 16 * PPQN).abs() <= 2, "{}", n.len());
        // Out of the loop: back on the track's own bars after a bar.
        s.run(5_000);
        assert!((s.f.line().unwrap().beat_at(s.now()) - s.beat(1)).abs() < 0.05);
    }

    #[test]
    fn stops_when_nothing_plays_and_starts_again_on_a_bar() {
        let mut s = Sim::new();
        s.put(1, 0.0, 120.0);
        s.run(3_000);
        s.stop(1);
        let ev = s.run(1_000);
        assert_eq!(ev.last(), Some(&Event::Halt));
        assert_eq!(s.f.locked(), None);
        s.put(1, 6.5, 120.0);
        assert_eq!(locks(&s.run(1_000)), vec![(1, 8)]);
    }

    #[test]
    fn a_deck_that_goes_silent_on_the_network_is_dropped() {
        let mut s = Sim::new();
        s.put(1, 0.0, 120.0);
        s.run(3_000);
        s.decks.clear(); // no more positions, no stop either
        let ev = s.run(3_000);
        assert_eq!(ev.last(), Some(&Event::Halt));
        assert!(!s.f.lost());
    }

    #[test]
    fn coasting_runs_on_when_the_network_hangs_and_rejoins_on_a_bar() {
        let mut s = Sim::new();
        s.f.set_coast(true);
        s.put(1, 0.0, 120.0);
        s.run(3_000); // beat 6
        let kept = s.decks.remove(&1).unwrap(); // the network hangs: no news, no stop
        let ev = s.run(10_000);
        assert!(!ev.contains(&Event::Halt), "runs on");
        assert!(s.f.lost());
        let n = tick_numbers(&ev);
        assert!(n.windows(2).all(|w| w[1] == w[0] + 1));
        assert!(
            (n.len() as i64 - 20 * PPQN).abs() <= 2,
            "the last tempo: {}",
            n.len()
        );
        // News again (the deck played on in the meantime): back on it at its next bar start.
        s.decks.insert(1, kept);
        let ev = s.run(3_000);
        assert_eq!(locks(&ev).len(), 1, "{:?}", locks(&ev));
        assert!(!s.f.lost());
        assert!((s.f.line().unwrap().beat_at(s.now()) - s.beat(1)).abs() < 0.05);
    }

    #[test]
    fn coasting_stops_when_the_deck_is_reported_stopped() {
        let mut s = Sim::new();
        s.f.set_coast(true);
        s.put(1, 0.0, 120.0);
        s.run(3_000);
        s.decks.clear();
        s.run(3_000);
        assert!(s.f.lost());
        s.f.observe(1, None); // the device says: stopped
        let ev = s.run(1_000);
        assert_eq!(ev.last(), Some(&Event::Halt));
        assert!(!s.f.lost());
    }
}
