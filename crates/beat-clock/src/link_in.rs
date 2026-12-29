//! Ableton Link as a clock source: the app joins the session as a peer and follows its tempo and its 16-beat
//! phase (quantum 16), like the MIDI clock. It never changes the session.

use std::time::Instant;

use ablink::{Beats, Link};

use crate::{Observation, PHRASE};

/// The Link session while it is the source. Dropping it leaves the session.
pub struct LinkIn {
    link: Link,
    /// A peer used start/stop sync: from then on the clock runs only while the session plays.
    start_stop: bool,
}

impl LinkIn {
    pub fn new() -> Self {
        let link = Link::new(120.0);
        link.enable();
        log::info!("clock: joined the Ableton Link session");
        Self {
            link,
            start_stop: false,
        }
    }

    /// Other peers in the session.
    pub fn peers(&self) -> usize {
        self.link.num_peers()
    }

    /// Where the session's beat is now (beat 0 = the start of its 16 beats), or None while it doesn't run.
    pub fn observe(&mut self) -> Option<Observation> {
        let s = self.link.capture_session_state();
        let (now, at) = (self.link.now(), Instant::now());
        let peers = self.link.num_peers();
        if s.is_playing() && !self.start_stop {
            log::info!("clock: a Link peer uses start/stop: the clock follows it");
        }
        self.start_stop |= s.is_playing();
        if peers == 0 {
            self.start_stop = false;
        }
        runs(peers, self.start_stop, s.is_playing()).then(|| Observation {
            beat: s.beat_at_time(now, Beats::from_f64(PHRASE as f64)).to_f64(),
            shift: 0,
            bpm: s.tempo(),
            at,
            exact: true,
        })
    }
}

impl Default for LinkIn {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LinkIn {
    fn drop(&mut self) {
        log::info!("clock: left the Ableton Link session");
    }
}

/// The clock runs while there is another peer (alone, the session's tempo is only our own default), and, once a peer
/// used start/stop sync, while the session plays.
fn runs(peers: usize, start_stop: bool, playing: bool) -> bool {
    peers > 0 && (!start_stop || playing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_with_peers_and_follows_start_stop_once_used() {
        assert!(!runs(0, false, false), "alone");
        assert!(runs(1, false, false), "peers without start/stop sync");
        assert!(runs(2, true, true));
        assert!(!runs(2, true, false), "stopped by a peer");
    }
}
