//! What each consumer gets from the follower's events.

use std::time::{Duration, Instant};

use clock_in::{ClockEvent, ClockMsg};

use crate::{Event, BAR, PHRASE, PPQN};

/// Bar phases for quantized starts go up to 16 bars (SPEC §3.2).
const PHASE_TICKS: i64 = 16 * BAR * PPQN;

/// Ticks for the sequencer. It counts ticks, so a change of deck, source or shift must not add or lose a part of a
/// beat: the first ticks after a change are held back or sent ahead (half a beat at most) and running sequences stay
/// on the beat.
#[derive(Default)]
pub struct Ticks {
    /// The number the next tick must have to go on as the sequencer has counted.
    next: Option<i64>,
    skip: i64,
    /// Ticks from elsewhere than the last ones: compare the count.
    moved: bool,
    /// Ticks were held back.
    held: bool,
    /// The bar count comes from the music.
    synced: bool,
}

impl Ticks {
    /// The ticks come from another place now (source or path switched).
    pub fn switched(&mut self) {
        self.moved = true;
    }
    pub fn set_synced(&mut self, on: bool) {
        self.synced = on;
    }

    /// A tick of the MIDI clock passed on as it came in; tick `n` counted from the last Start.
    pub fn direct(&mut self, n: i64, at: Instant, out: &mut impl FnMut(ClockEvent)) {
        if !std::mem::take(&mut self.moved) {
            // Start moves the numbers, never the running sequences (SPEC §3).
            self.next = Some(n);
            self.one(n, at, false, out);
        } else {
            let counted = self.next.is_some();
            self.one(n, at, counted, out);
        }
    }

    pub fn on(&mut self, e: &Event, out: &mut impl FnMut(ClockEvent)) {
        if let Event::Tick { n, at } = *e {
            self.moved = false;
            // Every bar, so the phase is right again soon whatever reset it in the engine.
            self.one(n, at, n.rem_euclid(BAR * PPQN) == 0, out);
        }
    }

    fn one(&mut self, n: i64, at: Instant, mut phase: bool, out: &mut impl FnMut(ClockEvent)) {
        if let Some(next) = self.next.filter(|x| *x != n) {
            // How far the sequencer is ahead of the new count, within the beat.
            let mut ahead = (next + self.skip - n).rem_euclid(PPQN);
            if ahead >= PPQN / 2 {
                ahead -= PPQN;
            }
            self.skip = ahead.max(0);
            for _ in ahead..0 {
                out(tick(at));
            }
            phase = true;
        }
        self.next = Some(n + 1);
        if self.skip > 0 {
            self.skip -= 1;
            // The next one that goes out tells the phase.
            self.held = true;
            return;
        }
        if phase || std::mem::take(&mut self.held) {
            out(ClockEvent::BarPhase {
                ticks: n.rem_euclid(PHASE_TICKS) as u64,
                synced: self.synced,
            });
        }
        out(tick(at));
    }
}

fn tick(at: Instant) -> ClockEvent {
    ClockEvent::Msg {
        msg: ClockMsg::Tick,
        at,
    }
}

/// MIDI clock with the song position: Stop, Song Position Pointer and Continue (Start at the track's first beat) on
/// a bar start, then the ticks.
#[derive(Default)]
pub struct Midi {
    running: bool,
}

impl Midi {
    /// The port is new: it gets the position with the next bar.
    pub fn restart(&mut self) {
        self.running = false;
    }
    pub fn on(&mut self, e: &Event, out: &mut impl FnMut(&[u8])) {
        match *e {
            Event::Lock { .. } | Event::Halt => self.stop(out),
            Event::Tick { n, .. } => {
                if !self.running {
                    if n.rem_euclid(BAR * PPQN) != 0 {
                        return;
                    }
                    self.running = true;
                    // In sixteenths, 14 bits (over 30 minutes at 130 BPM).
                    let pos = (n / (PPQN / 4)).rem_euclid(1 << 14);
                    if pos == 0 {
                        out(&[0xFA]);
                    } else {
                        out(&[0xF2, (pos & 0x7F) as u8, (pos >> 7) as u8]);
                        out(&[0xFB]);
                    }
                }
                out(&[0xF8]);
            }
        }
    }
    pub fn stop(&mut self, out: &mut impl FnMut(&[u8])) {
        if std::mem::take(&mut self.running) {
            out(&[0xFC]);
        }
    }
}

/// Distance on a circle of `n` beats, −n/2..n/2.
fn wrap(d: f64, n: f64) -> f64 {
    (d + n / 2.0).rem_euclid(n) - n / 2.0
}

/// When Resolume needs a Resync: on the first beat of a 16-beat phrase, once after the clock's place in the phrase
/// changed (in between Resolume counts on by itself). Resolume reports every Resync ([`Resync::reported`]): one the
/// clock did not press (by hand, a mapping) moved Resolume's count, and a press Resolume did not report was lost;
/// either way the next phrase start presses again.
#[derive(Default)]
pub struct Resync {
    due: bool,
    /// The last press, until Resolume reports it.
    pressed: Option<Instant>,
    /// Presses in a row that Resolume did not report.
    lost: u32,
}

/// A report this long after a press is that press.
const ANSWER: Duration = Duration::from_millis(1000);
/// Lost presses in a row that are pressed again (Resolume may not be connected at all).
const RETRIES: u32 = 3;

impl Resync {
    pub fn restart(&mut self) {
        self.due = true;
        self.lost = 0;
    }
    /// Resolume reported a Resync at `at`.
    pub fn reported(&mut self, at: Instant) {
        match self.pressed {
            Some(p) if at + ANSWER / 10 >= p && at <= p + ANSWER => {
                self.pressed = None;
                self.lost = 0;
            }
            _ => {
                // Resolume's count moved: press again, with retries anew.
                self.due = true;
                self.lost = 0;
            }
        }
    }
    /// True: press Resync now.
    pub fn on(&mut self, e: &Event) -> bool {
        match *e {
            Event::Lock { beat, before, .. } => {
                self.due |=
                    before.is_none_or(|b| wrap(beat as f64 - b, PHRASE as f64).abs() > 0.25);
                false
            }
            Event::Tick { n, at } => {
                if n.rem_euclid(PHRASE * PPQN) != 0 {
                    return false;
                }
                if self.pressed.take().is_some() {
                    self.lost += 1;
                    self.due |= self.lost <= RETRIES;
                }
                let press = std::mem::take(&mut self.due);
                if press {
                    self.pressed = Some(at);
                }
                press
            }
            Event::Halt => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(beat: i64, before: Option<f64>) -> Event {
        Event::Lock {
            deck: 1,
            beat,
            at: Instant::now(),
            before,
        }
    }
    fn t(n: i64) -> Event {
        Event::Tick {
            n,
            at: Instant::now(),
        }
    }
    /// Ticks as "t", bar phases as numbers.
    fn seq(s: &mut Ticks, ev: &[Event]) -> Vec<String> {
        let mut out = Vec::new();
        for e in ev {
            s.on(e, &mut |c| {
                out.push(match c {
                    ClockEvent::BarPhase { ticks, .. } => ticks.to_string(),
                    _ => "t".into(),
                })
            });
        }
        out
    }

    #[test]
    fn the_sequencer_gets_the_bar_phase_and_whole_beats() {
        let mut s = Ticks::default();
        assert_eq!(seq(&mut s, &[t(96), t(97)]), ["96", "t", "t"]);
        // The new deck is 2 ticks behind what the sequencer counted: 2 ticks are held back.
        assert_eq!(seq(&mut s, &[t(1536), t(1537), t(1538)]), ["2", "t"]);
        // Now 3 ticks ahead: 3 sent at once.
        seq(&mut s, &(1539..1557).map(t).collect::<Vec<_>>());
        assert_eq!(seq(&mut s, &[t(192)]), ["t", "t", "t", "192", "t"]);
    }

    #[test]
    fn a_direct_clock_goes_through_as_it_is_and_a_switch_keeps_the_beat() {
        let mut s = Ticks::default();
        let mut n = Vec::new();
        let mut put = |c: ClockEvent| {
            n.push(match c {
                ClockEvent::BarPhase { ticks, .. } => ticks as i64,
                _ => -1,
            })
        };
        let now = Instant::now();
        for k in [5, 6, 0, 1] {
            s.direct(k, now, &mut put); // a Start in between
        }
        assert_eq!(n, [-1; 4]);
        // Sent 5 ticks ahead until now, from here directly: 5 are held back.
        let mut s = Ticks::default();
        seq(&mut s, &(96..110).map(t).collect::<Vec<_>>());
        s.switched();
        let mut n = Vec::new();
        for k in 105..112 {
            s.direct(k, now, &mut |c| {
                n.push(matches!(c, ClockEvent::BarPhase { ticks: 110, .. }))
            });
        }
        assert_eq!(n, [true, false, false]);
    }

    #[test]
    fn midi_sends_the_song_position_on_the_bar() {
        let mut m = Midi::default();
        let mut out: Vec<Vec<u8>> = Vec::new();
        for e in [
            t(95),
            lock(4, None),
            t(96),
            t(97),
            lock(1000, None),
            t(24000),
        ] {
            m.on(&e, &mut |b| out.push(b.to_vec()));
        }
        m.on(&Event::Halt, &mut |b| out.push(b.to_vec()));
        assert_eq!(
            out,
            vec![
                vec![0xF2, 16, 0],
                vec![0xFB],
                vec![0xF8],
                vec![0xF8],
                vec![0xFC],
                vec![0xF2, (4000 & 0x7F) as u8, (4000 >> 7) as u8],
                vec![0xFB],
                vec![0xF8],
                vec![0xFC],
            ]
        );
        out.clear();
        for e in [lock(0, None), t(0)] {
            m.on(&e, &mut |b| out.push(b.to_vec()));
        }
        assert_eq!(out, vec![vec![0xFA], vec![0xF8]]);
    }

    #[test]
    fn resync_only_at_a_phrase_start_and_only_when_needed() {
        let mut r = Resync::default();
        assert!(!r.on(&lock(4, None)));
        assert!(!r.on(&t(96)));
        assert!(r.on(&t(384)), "beat 16");
        r.reported(Instant::now());
        assert!(!r.on(&t(768)), "Resolume counts on by itself");
        // A beatmatched change whose phrases line up needs none; one that is a bar off does.
        r.on(&lock(68, Some(36.01)));
        assert!(!r.on(&t(80 * 24)));
        r.on(&lock(84, Some(80.0)));
        assert!(!r.on(&t(84 * 24)));
        assert!(r.on(&t(96 * 24)));
    }

    #[test]
    fn resync_again_after_one_by_hand_or_a_lost_press() {
        let mut r = Resync::default();
        assert!(!r.on(&t(384)));
        // Pressed in Resolume somewhere in the phrase: its count moved.
        r.reported(Instant::now());
        assert!(!r.on(&t(400)));
        assert!(r.on(&t(768)));
        // Not reported: lost, pressed again a few times, then left alone (Resolume may not be there at all).
        for k in 3..3 + RETRIES as i64 {
            assert!(r.on(&t(k * 384)), "retry at phrase {k}");
        }
        assert!(!r.on(&t(6 * 384)));
        // Retries used up, then pressed by hand: retries anew.
        r.reported(Instant::now());
        assert!(r.on(&t(7 * 384)));
        assert!(r.on(&t(8 * 384)), "lost again: retried");
        // Reported in time: done.
        r.restart();
        assert!(r.on(&t(10 * 384)));
        r.reported(Instant::now());
        assert!(!r.on(&t(11 * 384)));
    }
}
