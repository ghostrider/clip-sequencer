//! The clock thread: takes the clock from the chosen source and feeds the sequencer and the outputs.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clock_in::{ClockEvent, ClockMsg};
use serde::Serialize;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::watch;

use crate::follow::moved;
use crate::link_in::LinkIn;
use crate::midi_in::MidiIn;
use crate::midi_out::MidiPort;
use crate::stream::{Midi, Resync, Ticks};
use crate::{Event, Follower, Observation, Why, BAR, MIDI, PHRASE, PPQN};

/// Range of [`Config::shift_ms`] (one bar at 60 BPM, as in the MIDI Clock Shifter).
pub const MAX_SHIFT_MS: i32 = 4000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Midi,
    /// Ticks at Resolume's tempo (SPEC §3.1). Nothing goes back to Resolume: no Resync.
    Resolume,
    Decks,
    /// Joins the Ableton Link session and follows its tempo and 16-beat phase (beat 1 = the session's phase 0).
    Link,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub source: Source,
    /// Decks: lead with this deck; None: the dominant one.
    pub deck: Option<u8>,
    /// Everything goes out this much ahead of the source (negative: after it). With Resolume as the source only the
    /// MIDI outputs: the sequencer has to stay on Resolume's beat.
    pub shift_ms: i32,
    /// MIDI output ports (full names).
    pub midi_out: Vec<String>,
    /// The MIDI clock's own input port: never used as an output while it is the source (it would feed itself).
    pub midi_in: Option<String>,
    /// Press Resolume's Resync on a phrase start when its place in the phrase changed.
    pub resync: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputView {
    pub port: String,
    pub open: bool,
    /// Not used: the clock comes in on this port.
    pub is_input: bool,
}

/// The state shown in the UI (at most one change per beat, plus status changes).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct View {
    /// The deck the clock runs on (None: another source, or it stands still).
    pub deck: Option<u8>,
    /// The deck that leads: differs from `deck` until its next bar start.
    pub next: Option<u8>,
    pub why: Option<Why>,
    /// The outputs run.
    pub running: bool,
    pub bpm: Option<f64>,
    /// Beat in the 16-beat phrase as it goes out, 1..16.
    pub beat: Option<u8>,
    pub outputs: Vec<OutputView>,
    /// Other Link peers (None: Link is not the source).
    pub link_peers: Option<usize>,
    /// The decks' news stopped (a hung network): the clock runs on at the last tempo.
    pub lost: bool,
}

struct Shared {
    follower: Mutex<Follower>,
    config: Mutex<Config>,
    stop: AtomicBool,
    view: watch::Sender<View>,
    /// Resyncs Resolume reported, not yet seen by the clock thread.
    resolume_resyncs: Mutex<Vec<Instant>>,
    /// The Resync button was pressed (Decks tab).
    resync_button: AtomicBool,
}

/// Runs until dropped.
pub struct BeatClock {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl BeatClock {
    /// `input`: the MIDI clock or Resolume's tempo clock; `sequencer`: the sequencer's clock input; `resync` presses
    /// Resolume's Resync (must not block).
    pub fn spawn(
        config: Config,
        input: UnboundedReceiver<ClockEvent>,
        sequencer: UnboundedSender<ClockEvent>,
        resync: impl Fn() + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            follower: Mutex::default(),
            config: Mutex::new(config),
            stop: AtomicBool::new(false),
            view: watch::channel(View::default()).0,
            resolume_resyncs: Mutex::default(),
            resync_button: AtomicBool::new(false),
        });
        let thread = std::thread::Builder::new()
            .name("beat-clock".into())
            .spawn({
                let s = shared.clone();
                move || Runner::new(input, sequencer).run(&s, &resync)
            })
            .expect("spawn beat-clock thread");
        Self {
            shared,
            thread: Some(thread),
        }
    }
    pub fn view(&self) -> watch::Receiver<View> {
        self.shared.view.subscribe()
    }
    pub fn config(&self) -> Config {
        self.shared.config.lock().unwrap().clone()
    }
    pub fn configure(&self, change: impl FnOnce(&mut Config)) {
        change(&mut self.shared.config.lock().unwrap());
    }
    /// A deck's playhead; ignored unless the decks are the source.
    pub fn observe(&self, deck: u8, o: Option<Observation>) {
        if self.shared.config.lock().unwrap().source == Source::Decks {
            self.shared.follower.lock().unwrap().observe(deck, o);
        }
    }
    pub fn mixer(&self, levels: BTreeMap<u8, f64>, master: Option<u8>) {
        let mut f = self.shared.follower.lock().unwrap();
        f.set_levels(levels);
        f.set_master(master);
    }
    /// Resolume reported a Resync press at `at` (pressed by the clock, by hand or by a mapping).
    pub fn resolume_resynced(&self, at: Instant) {
        self.shared.resolume_resyncs.lock().unwrap().push(at);
    }
    /// The Resync button: presses Resolume's Resync on the next phrase start (whatever the outputs say).
    pub fn resync_now(&self) {
        self.shared.resync_button.store(true, Ordering::Relaxed);
    }
    /// Stops the clock.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for BeatClock {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Port {
    port: Option<MidiPort>,
    name: String,
    seen: u64,
    midi: Midi,
}

struct Runner {
    input: UnboundedReceiver<ClockEvent>,
    sequencer: UnboundedSender<ClockEvent>,
    cfg: Config,
    ticks: Ticks,
    midi_in: MidiIn,
    resync: Resync,
    ports: Vec<Port>,
    /// The shift in use (seconds): it glides to a new value, so the outputs neither jump nor stop.
    shift: f64,
    last: Instant,
    /// The sequencer gets the incoming ticks as they are.
    direct: bool,
    /// The Resync button was pressed: Resolume's Resync on the next phrase start.
    button: bool,
    /// The Link session, while it is the source.
    link: Option<LinkIn>,
    link_checked: Instant,
    link_peers: Option<usize>,
    lost: bool,
}

/// The Link session is read this often.
const LINK_EVERY: Duration = Duration::from_millis(5);

/// The next value of a shift gliding from `now` to `goal` after `dt` seconds: quicker over long distances, never so
/// fast that the clock would run backwards.
fn glide(now: f64, goal: f64, dt: f64) -> f64 {
    let d = goal - now;
    let step = (d.abs() / 2.0).clamp(0.1, 0.5) * dt;
    if d.abs() <= step {
        goal
    } else {
        now + step.copysign(d)
    }
}

impl Runner {
    fn new(input: UnboundedReceiver<ClockEvent>, sequencer: UnboundedSender<ClockEvent>) -> Self {
        Self {
            input,
            sequencer,
            cfg: Config::default(),
            ticks: Ticks::default(),
            midi_in: MidiIn::default(),
            resync: Resync::default(),
            ports: Vec::new(),
            shift: 0.0,
            last: Instant::now(),
            direct: true,
            button: false,
            link: None,
            link_checked: Instant::now(),
            link_peers: None,
            lost: false,
        }
    }

    fn run(mut self, s: &Shared, press_resync: &dyn Fn()) {
        let mut events = Vec::new();
        self.apply(s.config.lock().unwrap().clone(), s, true);
        while !s.stop.load(Ordering::Relaxed) {
            let new = s.config.lock().unwrap().clone();
            if new != self.cfg {
                self.apply(new, s, false);
            }
            let now = Instant::now();
            let dt = now.saturating_duration_since(self.last).as_secs_f64();
            self.last = now;
            let goal = f64::from(self.cfg.shift_ms.clamp(-MAX_SHIFT_MS, MAX_SHIFT_MS)) / 1000.0;
            self.shift = glide(self.shift, goal, dt);
            let direct = match self.cfg.source {
                Source::Resolume => true,
                Source::Midi => self.shift == 0.0,
                Source::Decks | Source::Link => false,
            };
            if direct != self.direct {
                self.direct = direct;
                self.ticks.switched();
            }
            self.receive(s);
            self.follow_link(s, now);
            for at in std::mem::take(&mut *s.resolume_resyncs.lock().unwrap()) {
                self.resync.reported(at);
            }
            if s.resync_button.swap(false, Ordering::Relaxed) {
                log::info!("clock: Resync button: Resync to Resolume on the next phrase start");
                self.button = true;
            }

            events.clear();
            let (line, leader, locked) = {
                let mut f = s.follower.lock().unwrap();
                f.set_manual(self.cfg.deck.filter(|_| self.cfg.source == Source::Decks));
                f.set_coast(self.cfg.source == Source::Decks);
                f.advance(Instant::now(), self.shift, &mut events);
                let lost = f.lost();
                if lost != self.lost {
                    self.lost = lost;
                    if lost {
                        log::warn!("clock: no news from the decks: running on at the last tempo until they come back");
                    } else {
                        log::info!("clock: the decks' news is back");
                    }
                }
                (f.line(), f.leader(), f.locked())
            };
            self.send(&events, press_resync);
            self.publish(s, line, leader, locked);
            // `thread::sleep` uses a high-resolution timer on Windows (SPEC §3.1). Slower while no deck plays.
            let idle = matches!(self.cfg.source, Source::Decks | Source::Link)
                && line.is_none()
                && leader.is_none();
            std::thread::sleep(Duration::from_millis(if idle { 10 } else { 1 }));
        }
        for p in &mut self.ports {
            p.stop();
        }
    }

    fn apply(&mut self, new: Config, s: &Shared, first: bool) {
        if first || new.source != self.cfg.source {
            s.follower.lock().unwrap().clear();
            self.midi_in.reset();
            self.ticks.switched();
            self.shift = f64::from(new.shift_ms) / 1000.0;
            if new.source != Source::Link {
                self.link = None; // leaves the session
                self.link_peers = None;
            }
        }
        if new.resync && (!self.cfg.resync || new.source != self.cfg.source) {
            self.resync.restart();
        }
        let input = new
            .midi_in
            .clone()
            .filter(|_| new.source == Source::Midi)
            .map(|p| p.to_lowercase());
        // The input's setting may be a part of the port's name.
        let is_input = |name: &str| {
            input
                .as_ref()
                .is_some_and(|i| name.to_lowercase().contains(i.as_str()))
        };
        let mut old = std::mem::take(&mut self.ports);
        for name in &new.midi_out {
            if self.ports.iter().any(|p| p.name == *name) {
                continue;
            }
            let usable = !is_input(name);
            let kept = old
                .iter()
                .position(|p| p.name == *name && p.port.is_some() == usable);
            self.ports.push(match kept {
                Some(i) => old.swap_remove(i),
                None => {
                    if !usable {
                        log::warn!(
                            "clock: {name:?} is the clock's input, it is not used as an output"
                        );
                    }
                    Port {
                        port: usable.then(|| MidiPort::open(name.clone())),
                        name: name.clone(),
                        seen: 0,
                        midi: Midi::default(),
                    }
                }
            });
        }
        for p in &mut old {
            p.stop();
        }
        self.cfg = new;
    }

    /// Link as the source: its beat goes to the follower as the one "deck" there is.
    fn follow_link(&mut self, s: &Shared, now: Instant) {
        if self.cfg.source != Source::Link
            || now.saturating_duration_since(self.link_checked) < LINK_EVERY
        {
            return;
        }
        self.link_checked = now;
        let link = self.link.get_or_insert_with(LinkIn::new);
        let o = link.observe();
        let peers = link.peers();
        if self.link_peers != Some(peers) {
            log::info!("clock: {peers} other Link peer(s)");
            self.link_peers = Some(peers);
        }
        s.follower.lock().unwrap().observe(MIDI, o);
    }

    /// The incoming clock: to the model, and on to the sequencer while it is taken directly.
    fn receive(&mut self, s: &Shared) {
        while let Ok(e) = self.input.try_recv() {
            if matches!(self.cfg.source, Source::Decks | Source::Link) {
                continue;
            }
            let mut pass = self.direct;
            match &e {
                ClockEvent::Msg {
                    msg: ClockMsg::Tick,
                    at,
                } => {
                    let n = self.midi_in.next();
                    self.midi_in.tick(*at);
                    if let Some(o) = self.midi_in.observation() {
                        s.follower.lock().unwrap().observe(MIDI, Some(o));
                    }
                    if self.direct {
                        let tx = &self.sequencer;
                        self.ticks.set_synced(self.midi_in.started());
                        self.ticks.direct(n, *at, &mut |c| {
                            let _ = tx.send(c);
                        });
                    }
                    pass = false;
                }
                ClockEvent::Msg {
                    msg: ClockMsg::Start,
                    ..
                } => self.midi_in.start(),
                ClockEvent::Resync { .. } => self.midi_in.resync(),
                ClockEvent::Connected { .. } | ClockEvent::Disconnected { .. } => {
                    self.midi_in.reset();
                    s.follower.lock().unwrap().observe(MIDI, None);
                    pass = true;
                }
                _ => {}
            }
            if pass {
                let _ = self.sequencer.send(e);
            }
        }
        if matches!(self.cfg.source, Source::Midi | Source::Resolume)
            && self.midi_in.stopped(Instant::now())
        {
            s.follower.lock().unwrap().observe(MIDI, None);
        }
    }

    fn send(&mut self, events: &[Event], press_resync: &dyn Fn()) {
        for p in &mut self.ports {
            p.check();
        }
        self.ticks.set_synced(
            matches!(self.cfg.source, Source::Decks | Source::Link) || self.midi_in.started(),
        );
        for e in events {
            if let Event::Tick { n, .. } = e {
                if self.button && n.rem_euclid(PHRASE * PPQN) == 0 {
                    self.button = false;
                    if self.cfg.source != Source::Resolume {
                        let bar = n.div_euclid(BAR * PPQN) + 1;
                        log::info!("clock: Resync button: Resync to Resolume on bar {bar}");
                        press_resync();
                    }
                }
            }
            if self.cfg.resync && self.cfg.source != Source::Resolume && self.resync.on(e) {
                if let Event::Tick { n, .. } = e {
                    log::info!(
                        "clock: Resync to Resolume on bar {}",
                        n.div_euclid(BAR * PPQN) + 1
                    );
                }
                press_resync();
            }
            for p in &mut self.ports {
                p.on(e);
            }
            if !self.direct {
                let tx = &self.sequencer;
                self.ticks.on(e, &mut |c| {
                    let _ = tx.send(c);
                });
            }
            match e {
                Event::Lock { deck, beat, .. } => {
                    let bar = beat.div_euclid(BAR) + 1;
                    if *deck == MIDI {
                        log::info!("clock: outputs run from bar {bar}");
                    } else {
                        log::info!("clock: on deck {deck} from bar {bar}");
                    }
                }
                Event::Halt => log::info!("clock: the source stopped"),
                Event::Tick { .. } => {}
            }
        }
    }

    fn publish(
        &self,
        s: &Shared,
        line: Option<crate::Line>,
        leader: Option<(u8, Why)>,
        locked: Option<u8>,
    ) {
        let leader = leader.filter(|l| l.0 != MIDI);
        let v = View {
            deck: locked.filter(|d| *d != MIDI),
            next: leader.map(|l| l.0),
            why: leader.map(|l| l.1),
            running: line.is_some(),
            bpm: line.map(|l| (l.bpm() * 10.0).round() / 10.0),
            beat: line.map(|l| {
                let b = l.beat_at(moved(Instant::now(), self.shift)).floor() as i64;
                b.rem_euclid(PHRASE) as u8 + 1
            }),
            outputs: self
                .ports
                .iter()
                .map(|p| OutputView {
                    port: p.name.clone(),
                    open: p.port.as_ref().is_some_and(MidiPort::connected),
                    is_input: p.port.is_none(),
                })
                .collect(),
            link_peers: self.link_peers,
            lost: self.lost,
        };
        s.view.send_if_modified(|old| {
            let changed = *old != v;
            if changed {
                *old = v;
            }
            changed
        });
    }
}

impl Port {
    /// A port that was opened (again) gets the position with the next bar.
    fn check(&mut self) {
        if let Some(g) = self.port.as_ref().map(MidiPort::generation) {
            if g != self.seen {
                self.seen = g;
                self.midi.restart();
            }
        }
    }
    fn on(&mut self, e: &Event) {
        if let Some(p) = &self.port {
            self.midi.on(e, &mut |b| p.send(b));
        }
    }
    fn stop(&mut self) {
        if let Some(p) = &self.port {
            self.midi.stop(&mut |b| p.send(b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::sync::mpsc::unbounded_channel;

    fn names(rx: &mut UnboundedReceiver<ClockEvent>) -> (Vec<ClockEvent>, usize) {
        let (mut other, mut ticks) = (Vec::new(), 0);
        while let Ok(e) = rx.try_recv() {
            match e {
                ClockEvent::Msg {
                    msg: ClockMsg::Tick,
                    ..
                } => ticks += 1,
                e => other.push(e),
            }
        }
        (other, ticks)
    }

    /// The whole thing in real time: a deck at 240 BPM for some seconds.
    #[test]
    fn ticks_view_and_resync_from_a_playing_deck() {
        let (tx, mut rx) = unbounded_channel();
        let (_in, input) = unbounded_channel();
        let presses = Arc::new(AtomicUsize::new(0));
        let p = presses.clone();
        let c = BeatClock::spawn(
            Config {
                source: Source::Decks,
                resync: true,
                ..Config::default()
            },
            input,
            tx,
            move || {
                p.fetch_add(1, Ordering::Relaxed);
            },
        );
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(4500) {
            let at = Instant::now();
            c.observe(
                2,
                Some(Observation {
                    beat: 9.0 + (at - t0).as_secs_f64() * 4.0,
                    shift: 0,
                    bpm: 240.0,
                    at,
                    exact: false,
                }),
            );
            std::thread::sleep(Duration::from_millis(30));
        }
        let v = c.view().borrow().clone();
        assert_eq!((v.deck, v.next), (Some(2), Some(2)));
        assert_eq!((v.why, v.bpm), (Some(Why::Playing), Some(240.0)));
        assert_eq!(presses.load(Ordering::Relaxed), 1, "beat 16 only");
        drop(c);
        let (other, n) = names(&mut rx);
        assert_eq!(
            other[0],
            ClockEvent::BarPhase {
                ticks: 12 * 24,
                synced: true
            }
        );
        // From beat 12 (0.75 s) to 4.5 s at 96 ticks a second.
        assert!((350..=368).contains(&n), "{n}");
    }

    /// A MIDI clock at 250 BPM (10 ms a tick): directly, then 200 ms ahead, then directly again.
    #[test]
    fn midi_goes_through_unchanged_and_a_shift_never_loses_the_beat() {
        let (tx, mut rx) = unbounded_channel();
        let (midi, input) = unbounded_channel();
        let c = BeatClock::spawn(Config::default(), input, tx, || {});
        let msg = |msg| ClockEvent::Msg {
            msg,
            at: Instant::now(),
        };
        midi.send(msg(ClockMsg::Start)).unwrap();
        let t0 = Instant::now();
        let mut sent = 0u32;
        let mut play = |ticks: u32| {
            for _ in 0..ticks {
                let due = t0 + Duration::from_millis(10) * sent;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                midi.send(ClockEvent::Msg {
                    msg: ClockMsg::Tick,
                    at: due,
                })
                .unwrap();
                sent += 1;
            }
            std::thread::sleep(Duration::from_millis(4));
        };
        play(100);
        let (other, n) = names(&mut rx);
        assert_eq!(n, 100);
        assert_eq!(other.len(), 1, "the Start, nothing added: {other:?}");
        let mut total = n as i64;

        c.configure(|c| c.shift_ms = 200);
        play(400);
        let (other, n) = names(&mut rx);
        total += n as i64;
        let ahead = total - 500;
        assert!((18..=22).contains(&ahead), "20 ticks ahead: {ahead}");
        assert!(other
            .iter()
            .all(|e| matches!(e, ClockEvent::BarPhase { synced: true, .. })));

        c.configure(|c| c.shift_ms = 0);
        play(400);
        total += names(&mut rx).1 as i64;
        assert_eq!(
            (total - 900).rem_euclid(24),
            0,
            "on the beat again: {total}"
        );
        // Off by whole beats at most, and not many.
        assert!((total - 900).abs() <= 24, "{total}");
    }

    #[test]
    fn a_shift_glides_and_arrives() {
        let (mut s, mut t) = (0.0, 0.0);
        while s != 4.0 {
            let new = glide(s, 4.0, 0.001);
            assert!(new > s && new - s <= 0.000501);
            s = new;
            t += 0.001;
        }
        assert!(t < 15.0, "{t}");
        while s != -0.2 {
            s = glide(s, -0.2, 0.001);
        }
    }
}
