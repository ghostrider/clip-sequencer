//! Patterns started from Resolume (SPEC §20.1, M44): placeholder clips `¶ <pattern name>` on the PAT layer, like the
//! `§` clips of sequences (§7.1). A connected `¶` clip plays its pattern from the next bar, in place of the one that
//! plays; clearing the PAT layer stops it. A cut from one `¶` clip to another reports the old one's `Disconnected`
//! just before the new one's `Connected`, so a disconnect only stops after [`PAT_GRACE`] without a new `¶` clip.

use std::time::{Duration, Instant};

use seq_core::index::LayerLookup;

use super::Engine;

/// How long a `¶` clip's disconnect waits for another `¶` clip before it stops the pattern.
const PAT_GRACE: Duration = Duration::from_millis(150);

impl Engine {
    /// A clip on the PAT layer became connected.
    pub(super) fn pat_clip_connected(&mut self, clip_id: u64, clip_name: &str) {
        let Some(name) = clip_name.strip_prefix(&self.cfg.pat_prefix) else {
            log::debug!("non-¶ clip {clip_name:?} connected on the PAT layer");
            return;
        };
        let name = name.trim();
        self.pat_stop_due = None;
        let Some(id) = self.pattern_by_name(name) else {
            self.notice(format!("¶ clip {name:?} matches no pattern"));
            return;
        };
        self.pat_clip = Some(clip_id);
        if self.scheduler.is_running(id) || self.scheduler.is_pending(id) {
            log::info!("¶ clip {name:?} connected: the pattern plays already");
            return;
        }
        log::info!("¶ clip {name:?} connected: the pattern plays from the next bar");
        if let Err(e) = self.start_pattern(id) {
            self.notice(format!("pattern: {e}"));
        }
        self.runtime_dirty = true;
    }

    /// A clip was disconnected: if it is the `¶` clip that plays, the pattern stops unless another `¶` clip follows.
    pub(super) fn pat_clip_disconnected(&mut self, clip_id: u64) {
        if self.pat_clip == Some(clip_id) {
            self.pat_stop_due = Some(Instant::now() + PAT_GRACE);
        }
    }

    /// From [`Engine::on_timer`].
    pub(super) fn pat_timer(&mut self, now: Instant) {
        if self.pat_stop_due.is_some_and(|due| now >= due) {
            self.pat_stop_due = None;
            self.pat_clip = None;
            log::info!("PAT layer cleared: the pattern stops");
            self.stop_patterns();
        }
    }

    /// The app starts or stops a pattern itself: the `¶` clip that plays is cleared, so that clicking it in Resolume
    /// starts its pattern again (a click on a playing clip reports nothing, notes §6).
    pub(super) fn release_pat_clip(&mut self) {
        self.pat_stop_due = None;
        let Some(clip) = self.pat_clip.take() else {
            return;
        };
        if !self.states.get(&clip).is_some_and(|s| s.is_connected()) {
            return;
        }
        let layer = self
            .index
            .as_ref()
            .and_then(|i| match i.layer_by_name(&self.cfg.pat_layer) {
                LayerLookup::Found(l) => Some(l.id),
                _ => None,
            });
        if let Some(id) = layer {
            self.clear_layer(id);
        }
    }
}
