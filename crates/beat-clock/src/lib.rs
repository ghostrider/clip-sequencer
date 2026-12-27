//! The app's one clock (SPEC §18): from a MIDI clock, Resolume's tempo or the DJ decks, optionally shifted in time,
//! to the sequencer, Ableton Link and any number of MIDI outputs at once.
//!
//! - [`midi_in`] predicts an incoming MIDI clock (from the MIDI Clock Shifter), so it can be sent ahead.
//! - [`Follower`] is pure: which deck leads, where its beat is, and when to change over (always on the new
//!   deck's bar start). The caller passes instants in.
//! - [`stream`] turns its events into what each consumer needs. Pure too, except for [`stream::LinkOut`].
//! - [`BeatClock`] runs it all on one thread.
//!
//! Beats are bar beats: 0 is the first beat of a bar, bars have 4 beats, a phrase 16 (Resolume's beat display).

mod follow;
pub mod midi_in;
mod midi_out;
mod runner;
pub mod stream;

pub use follow::{Event, Follower, Line, Observation, Why, MIDI};
pub use midi_out::list_ports as list_output_ports;
pub use runner::{BeatClock, Config, OutputView, Source, View, MAX_SHIFT_MS};

/// Ticks per beat (MIDI clock).
pub const PPQN: i64 = 24;
/// Beats per bar.
pub const BAR: i64 = 4;
/// Beats per phrase: Resolume's beat display counts 4 bars, and the Link quantum. A multiple of the bar, so Link
/// peers that use 4 are on the bar as well.
pub const PHRASE: i64 = 16;
