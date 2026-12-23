//! Track library (SPEC §17): one entry per track with its annotations, counted in beats so they show on any grid
//! the track is played with (a local file, a DJ player's analysis). Pure: no IO, no clock.

pub mod align;
mod import;
mod matching;
mod model;

pub use import::{from_tagger, names_from_file, Detected, ImportError, Labels};
pub use matching::{find, normalise, DeckTrack, Match};
pub use model::*;
