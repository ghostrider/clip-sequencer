//! Deck link: what the DJ decks play (track, playhead, tempo) and what the device knows about the track
//! (waveform, beat grid), in neutral terms (seconds, beats, 0..255).
//!
//! Adapters talk to one DJ system each and only report through [`Events`] and answer [`TrackRequest`]s:
//! - [`stagelinq`]: Denon Engine OS players (protocol notes: `docs/stagelinq-notes.md`)
//! - [`tcnet`]: Pioneer players through PRO DJ LINK Bridge, ShowKontrol or anything else that sends TCNet
//!   (`docs/tcnet-notes.md`)
//!
//! [`DeckHub`] runs the chosen adapter, keeps the latest state in watch channels and caches track analysis.
//! Nothing here is on the sequencer's timing path: it all runs in its own tasks.

mod hub;
mod model;
mod net;
pub mod prolink;
pub mod stagelinq;
mod store;
pub mod tcnet;

pub use hub::{DeckHub, SourceKind};
pub use model::*;
