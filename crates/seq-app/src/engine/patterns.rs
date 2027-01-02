//! Patterns (SPEC §20): the stored patterns, their banks, and playing them. A pattern runs as a sequence of slot
//! lanes in the scheduler, so triggers, transitions, mute and manual override are the ones of §7. One pattern
//! plays at a time; sequences on other layers play on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use seq_core::edit::EditOp;
use seq_core::pattern::{self, Banks, Pattern, PatternFile, BANK_SIZE, PATTERN_BARS, PATTERN_DECK};
use seq_core::resolve::resolve_sequence;
use seq_core::scheduler::{Origin, RunSpec, StopMode};
use seq_core::{Sequence, Start};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::view::SequenceView;
use super::{Engine, MAX_UNDO};

/// The `pattern` command of the UI (`do` says what).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PatternCommand {
    /// Plays from the next bar, in place of the pattern that plays. A waiting one is cancelled.
    Start {
        id: Uuid,
    },
    /// Stops the pattern that plays and cancels one that waits.
    Stop,
    /// A new pattern with one empty lane on `layer`.
    New {
        id: Uuid,
        name: String,
        layer: String,
    },
    Duplicate {
        id: Uuid,
        new: Uuid,
    },
    Delete {
        id: Uuid,
    },
    /// Moves the pad to place `to` (0-based, in the order after the move; beyond the end = last).
    Move {
        id: Uuid,
        to: usize,
    },
    SetBars {
        id: Uuid,
        bars: u32,
    },
    AddLane {
        id: Uuid,
        layer: String,
    },
    /// 0-based bank of a layer, in this composition.
    SetBank {
        layer: String,
        bank: u32,
    },
    /// Several layers at once (banks kept in sync, SPEC §20): 0-based bank per layer name, all or none.
    SetBanks {
        banks: std::collections::BTreeMap<String, u32>,
    },
    /// A timeline edit (the sequence in it is the pattern's).
    Edit {
        op: EditOp,
    },
    /// Copies it, with the clips now in its slots, to a new sequence `new` of the live deck.
    ToSequence {
        id: Uuid,
        new: Uuid,
    },
    /// Adds the patterns to begin with. `layers`: for pictures, overlay and effects ("" = none); without it the
    /// lowest three of the live deck.
    StarterSet {
        #[serde(default)]
        layers: Vec<String>,
    },
    Undo,
    Redo,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PatternsView {
    pub patterns: Vec<PatternView>,
    /// 0-based bank per layer name (layers on bank 0 may be missing).
    pub banks: Banks,
    /// Banks the live deck has columns for.
    pub bank_count: u32,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Problem with the pattern file: nothing is saved then.
    pub error: Option<String>,
    /// The PAT layer of `¶` clips that start patterns from Resolume (SPEC §20.1), its prefix, and what its sync
    /// would do (`None` without a composition).
    pub layer: String,
    pub prefix: String,
    pub sync: Option<seq_core::seq_sync::SeqSyncPlan>,
    /// Names of patterns with a `¶` clip.
    pub clips: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PatternView {
    pub bars: u32,
    /// As stored (columns 1–4 = A–D), resolved against the slots of the banks.
    pub view: SequenceView,
}

/// The patterns and their file. Writing happens on a thread of its own, the newest state last.
pub struct Patterns {
    file: PatternFile,
    undo: Vec<Vec<Pattern>>,
    redo: Vec<Vec<Pattern>>,
    save: Option<std::sync::mpsc::Sender<PatternFile>>,
    error: Option<String>,
}

fn path_in(dir: &Path) -> PathBuf {
    dir.join("patterns.json")
}

fn read(path: &Path) -> Result<PatternFile, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(PatternFile::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut file: PatternFile =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    file.check()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.version = pattern::PATTERN_FILE_VERSION; // 1 → 2: nothing to convert
    Ok(file)
}

fn write(path: &Path, file: &PatternFile) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(file)?;
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(json.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

impl Patterns {
    pub fn load(dir: &Path) -> Self {
        let path = path_in(dir);
        let (file, error) = match read(&path) {
            Ok(f) => (f, None),
            Err(e) => {
                log::error!("patterns: {e}");
                (PatternFile::default(), Some(e))
            }
        };
        Self {
            file,
            undo: Vec::new(),
            redo: Vec::new(),
            save: None,
            error,
        }
        .with_writer(path)
    }

    /// A file that couldn't be read is never written over.
    fn with_writer(mut self, path: PathBuf) -> Self {
        if self.error.is_some() {
            return self;
        }
        let (tx, rx) = std::sync::mpsc::channel::<PatternFile>();
        let spawned = std::thread::Builder::new()
            .name("patterns".into())
            .spawn(move || {
                while let Ok(mut file) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        file = newer;
                    }
                    if let Err(e) = write(&path, &file) {
                        log::error!("could not save {}: {e}", path.display());
                    }
                }
            });
        match spawned {
            Ok(_) => self.save = Some(tx),
            Err(e) => self.error = Some(format!("patterns are not saved: {e}")),
        }
        self
    }

    fn save(&self) {
        if let Some(tx) = &self.save {
            let _ = tx.send(self.file.clone());
        }
    }

    fn banks(&self, composition: Option<&str>) -> Banks {
        composition
            .and_then(|c| self.file.banks.get(c))
            .cloned()
            .unwrap_or_default()
    }

    fn unique_name(&self, base: &str) -> String {
        unique_name(base, |n| {
            self.file.patterns.iter().any(|p| p.sequence.name == n)
        })
    }
}

fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !taken(n))
        .expect("endless")
}

/// Edits that make sense in a pattern; its lanes' mode, order and ends, start and repeat are fixed.
fn allowed(op: &EditOp) -> bool {
    !matches!(
        op,
        EditOp::CreateSequence { .. }
            | EditOp::DuplicateSequence { .. }
            | EditOp::DeleteSequence { .. }
            | EditOp::MoveSequence { .. }
            | EditOp::SetRepeat { .. }
            | EditOp::SetAfterLastPass { .. }
            | EditOp::SetStart { .. }
            | EditOp::AddLane { .. }
            | EditOp::MoveLane { .. }
            | EditOp::SetLaneEnd { .. }
            | EditOp::SetLaneMode { .. }
    )
}

impl Engine {
    pub(super) fn on_pattern(&mut self, cmd: PatternCommand) {
        if let Err(e) = self.pattern_command(cmd) {
            self.notice(format!("pattern: {e}"));
            self.structure_dirty = true; // re-send the unchanged patterns
        }
        self.runtime_dirty = true;
    }

    fn pattern_command(&mut self, cmd: PatternCommand) -> Result<(), String> {
        let mut list = self.patterns.file.patterns.clone();
        let at = |list: &[Pattern], id: Uuid| {
            list.iter()
                .position(|p| p.sequence.id == id)
                .ok_or_else(|| "unknown pattern".to_owned())
        };
        match cmd {
            // From the app: a `¶` clip that plays is cleared (SPEC §20.1).
            PatternCommand::Start { id } => {
                self.release_pat_clip();
                return self.start_pattern(id);
            }
            PatternCommand::Stop => {
                self.release_pat_clip();
                self.stop_patterns();
                return Ok(());
            }
            PatternCommand::SetBank { layer, bank } => {
                return self.set_banks([(layer, bank)].into_iter().collect())
            }
            PatternCommand::SetBanks { banks } => return self.set_banks(banks),
            PatternCommand::ToSequence { id, new } => return self.pattern_to_sequence(id, new),
            PatternCommand::Undo => {
                if let Some(prev) = self.patterns.undo.pop() {
                    self.patterns.redo.push(list);
                    self.put_patterns(prev);
                }
                return Ok(());
            }
            PatternCommand::Redo => {
                if let Some(next) = self.patterns.redo.pop() {
                    self.patterns.undo.push(list);
                    self.put_patterns(next);
                }
                return Ok(());
            }
            PatternCommand::New { id, name, layer } => {
                let name = self.patterns.unique_name(&name);
                list.push(pattern::new_pattern(id, name, 4, &[layer]));
            }
            PatternCommand::Duplicate { id, new } => {
                let i = at(&list, id)?;
                let mut copy = list[i].clone();
                copy.sequence.id = new;
                copy.sequence.name = self.patterns.unique_name(&copy.sequence.name);
                list.insert(i + 1, copy);
            }
            PatternCommand::Delete { id } => {
                let i = at(&list, id)?;
                list.remove(i);
            }
            PatternCommand::Move { id, to } => {
                let i = at(&list, id)?;
                let to = to.min(list.len() - 1);
                if i == to {
                    return Ok(());
                }
                let p = list.remove(i);
                list.insert(to, p);
            }
            PatternCommand::SetBars { id, bars } => {
                if !PATTERN_BARS.contains(&bars) {
                    return Err(format!("{bars} bars: a pattern has 1, 2, 4, 8 or 16"));
                }
                let i = at(&list, id)?;
                list[i].set_bars(bars);
            }
            PatternCommand::AddLane { id, layer } => {
                let i = at(&list, id)?;
                list[i].sequence.lanes.push(pattern::new_lane(layer));
            }
            PatternCommand::Edit { op } => {
                if !allowed(&op) {
                    return Err("patterns don't have that setting".into());
                }
                let file = pattern::as_seq_file(list.iter().map(|p| p.sequence.clone()));
                let edited = seq_core::edit::apply(&file, &op).map_err(|e| e.to_string())?;
                let sequences = &edited.decks[PATTERN_DECK].sequences;
                for (p, s) in list.iter_mut().zip(sequences) {
                    p.sequence = s.clone();
                }
            }
            PatternCommand::StarterSet { layers } => {
                let layers = if layers.is_empty() {
                    self.starter_layers()
                } else {
                    let known = self.pattern_layers();
                    if let Some(l) = layers.iter().find(|l| !l.is_empty() && !known.contains(l)) {
                        return Err(format!("no layer {l:?} with a name of its own"));
                    }
                    layers
                };
                if layers.iter().all(String::is_empty) {
                    return Err("the live deck has no layer with a name of its own".into());
                }
                for mut p in pattern::starter_set(&layers, Uuid::new_v4) {
                    let name = p.sequence.name.clone();
                    p.sequence.name =
                        unique_name(&name, |n| list.iter().any(|o| o.sequence.name == n));
                    list.push(p);
                }
            }
        }
        let candidate = PatternFile {
            patterns: list,
            ..PatternFile::default()
        };
        candidate.check()?;
        let old = self.patterns.file.patterns.clone();
        self.patterns.undo.push(old);
        if self.patterns.undo.len() > MAX_UNDO {
            self.patterns.undo.remove(0);
        }
        self.patterns.redo.clear();
        self.put_patterns(candidate.patterns);
        Ok(())
    }

    /// A layer renamed in Resolume: the patterns' lanes on it follow, and so does its bank in this composition
    /// (SPEC §20). Not to an unnamed layer (`#`), not in a pattern that has a lane on the new name already. Undoable.
    pub(super) fn patterns_layer_renamed(&mut self, old: &str, new: &str) {
        if new.contains('#') || new.trim().is_empty() || self.cfg.is_placeholder_layer(new) {
            return;
        }
        let mut list = self.patterns.file.patterns.clone();
        let mut n = 0;
        for p in &mut list {
            let lanes = &mut p.sequence.lanes;
            if lanes.iter().any(|l| l.layer == new) {
                continue;
            }
            for l in lanes.iter_mut().filter(|l| l.layer == old) {
                l.layer = new.to_owned();
                n += 1;
            }
        }
        if let Some(banks) = self
            .composition
            .as_ref()
            .and_then(|c| self.patterns.file.banks.get_mut(c))
        {
            if !banks.contains_key(new) {
                if let Some(b) = banks.remove(old) {
                    banks.insert(new.to_owned(), b);
                }
            }
        }
        if n == 0 {
            return;
        }
        log::info!("layer {old:?} renamed to {new:?}: {n} pattern lane(s) follow");
        let old_list = self.patterns.file.patterns.clone();
        self.patterns.undo.push(old_list);
        if self.patterns.undo.len() > MAX_UNDO {
            self.patterns.undo.remove(0);
        }
        self.patterns.redo.clear();
        self.put_patterns(list);
    }

    /// The layers patterns can play on, top one first: named, the name only once, not the SEQ layer.
    fn pattern_layers(&self) -> Vec<String> {
        let Some(index) = &self.index else {
            return Vec::new();
        };
        let mut layers: Vec<_> = index
            .layers
            .iter()
            .filter(|l| {
                !self.cfg.is_placeholder_layer(&l.name)
                    && !l.name.contains('#')
                    && index.layers.iter().filter(|o| o.name == l.name).count() == 1
            })
            .collect();
        layers.sort_by_key(|l| std::cmp::Reverse(l.index));
        layers.into_iter().map(|l| l.name.clone()).collect()
    }

    pub(super) fn pattern_by_name(&self, name: &str) -> Option<Uuid> {
        self.patterns
            .file
            .patterns
            .iter()
            .find(|p| p.sequence.name == name)
            .map(|p| p.sequence.id)
    }

    /// Names after the prefix of the `¶` clips on the PAT layer.
    fn pat_clip_names(&self) -> Vec<String> {
        let Some(index) = &self.index else {
            return Vec::new();
        };
        let seq_core::index::LayerLookup::Found(layer) = index.layer_by_name(&self.cfg.pat_layer)
        else {
            return Vec::new();
        };
        index
            .filled_clips()
            .filter(|c| c.layer == layer.index)
            .filter_map(|c| {
                c.name
                    .strip_prefix(&self.cfg.pat_prefix)
                    .map(|n| n.trim().to_owned())
            })
            .collect()
    }

    /// Pattern names in list order (the PAT layer's sync, SPEC §20.1).
    pub(super) fn pattern_names(&self) -> Vec<String> {
        self.patterns
            .file
            .patterns
            .iter()
            .map(|p| p.sequence.name.clone())
            .collect()
    }

    /// Up to three layers for the starter set, bottom one first.
    fn starter_layers(&self) -> Vec<String> {
        self.pattern_layers().into_iter().rev().take(3).collect()
    }

    /// Replaces the patterns (not their banks): sorts lanes like Resolume's layers, saves, and lets a playing or
    /// waiting pattern follow.
    fn put_patterns(&mut self, mut list: Vec<Pattern>) {
        let layers = self.pattern_layers();
        for p in &mut list {
            p.sort_lanes(&layers);
        }
        for gone in self.active_patterns() {
            if !list.iter().any(|p| p.sequence.id == gone) {
                let acts = self.scheduler.stop(gone, StopMode::AfterLastPass);
                self.execute(acts);
            }
        }
        let changed: Vec<Uuid> = list
            .iter()
            .filter(|p| self.patterns.file.find(p.sequence.id) != Some(p))
            .map(|p| p.sequence.id)
            .collect();
        self.patterns.file.patterns = list;
        self.patterns.save();
        self.structure_dirty = true;
        for id in changed {
            self.refresh_pattern(id);
        }
    }

    /// A composition push: the lanes keep the order of Resolume's layers.
    pub(super) fn patterns_follow_layers(&mut self) {
        let layers = self.pattern_layers();
        let mut list = self.patterns.file.patterns.clone();
        for p in &mut list {
            p.sort_lanes(&layers);
        }
        if list != self.patterns.file.patterns {
            self.put_patterns(list);
        }
    }

    /// Ids of patterns that play or wait.
    fn active_patterns(&self) -> Vec<Uuid> {
        self.scheduler
            .running()
            .chain(self.scheduler.pending().iter().map(|p| p.seq))
            .filter(|id| self.patterns.file.find(*id).is_some())
            .collect()
    }

    fn running_pattern(&self) -> Option<Uuid> {
        self.scheduler
            .running()
            .find(|id| self.patterns.file.find(*id).is_some())
    }

    pub(super) fn stop_patterns(&mut self) {
        for id in self.active_patterns() {
            let acts = self.scheduler.stop(id, StopMode::AfterLastPass);
            self.execute(acts);
        }
    }

    /// What `id` plays now: its sequence and the resolved spec.
    fn pattern_spec(&self, id: Uuid) -> Result<(String, Sequence, RunSpec), String> {
        let index = self.index.as_ref().ok_or("not connected to Resolume")?;
        let live = index.live_deck.clone().ok_or("no live deck")?;
        let p = self.patterns.file.find(id).ok_or("unknown pattern")?;
        let seq = p.to_play(&self.patterns.banks(self.composition.as_deref()));
        let mut spec = RunSpec::new(&seq, &resolve_sequence(&seq, index));
        // The same picks as long as it is the same pattern: an edit doesn't reshuffle `random` choices.
        spec.seed = id.as_u128() as u64;
        for (lane, run_lane) in seq.lanes.iter().zip(spec.lanes.iter_mut()) {
            if self.cfg.is_placeholder_layer(&lane.layer) {
                run_lane.layer_id = None; // lanes may not play on the SEQ or PAT layer
            }
        }
        Ok((live, seq, spec))
    }

    pub(super) fn start_pattern(&mut self, id: Uuid) -> Result<(), String> {
        let waiting: Vec<Uuid> = self
            .scheduler
            .pending()
            .iter()
            .map(|p| p.seq)
            .filter(|p| self.patterns.file.find(*p).is_some())
            .collect();
        for w in &waiting {
            let acts = self.scheduler.cancel_pending(*w);
            self.execute(acts);
        }
        if waiting.contains(&id) || self.scheduler.is_running(id) {
            return Ok(());
        }
        self.queue_pattern(id)
    }

    /// Starts `id` on the next bar in place of the pattern that plays.
    fn queue_pattern(&mut self, id: Uuid) -> Result<(), String> {
        let (live, seq, spec) = self.pattern_spec(id)?;
        let name = seq.name.clone();
        let old = self.running_pattern();
        self.queued.insert(id, (live, seq));
        let start = Start::Bar { bars: 1 };
        match self.scheduler.start_instead(spec, Origin::Ui, start, old) {
            Ok(acts) => {
                self.execute(acts);
                Ok(())
            }
            Err(e) => {
                self.queued.remove(&id);
                Err(format!("cannot play {name:?}: {e}"))
            }
        }
    }

    /// Its steps, length or banks changed: a playing pattern follows at once, a waiting one waits with the new ones.
    fn refresh_pattern(&mut self, id: Uuid) {
        if self.scheduler.is_pending(id) {
            if let Err(e) = self.queue_pattern(id) {
                let acts = self.scheduler.cancel_pending(id);
                self.execute(acts);
                self.notice(format!("pattern: {e}"));
            }
        }
        if !self.scheduler.is_running(id) {
            return;
        }
        let Ok((live, seq, spec)) = self.pattern_spec(id) else {
            return;
        };
        if spec.pass_ticks() == 0 {
            // Nothing left to play.
            let acts = self.scheduler.stop(id, StopMode::AfterLastPass);
            self.execute(acts);
            return;
        }
        let acts = self.scheduler.update_run(spec);
        // Clears in `acts` name lanes as they were.
        self.execute(acts);
        self.move_lane_records(id, &seq);
        self.snapshots.insert(id, (live, seq));
        self.runtime_dirty = true;
    }

    /// What the engine remembers per lane of a run goes with the lane's layer.
    fn move_lane_records(&mut self, id: Uuid, new: &Sequence) {
        let Some((_, old)) = self.snapshots.get(&id) else {
            return;
        };
        let to: HashMap<usize, usize> = old
            .lanes
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let n = new.lanes.iter().position(|n| n.layer == l.layer)?;
                Some((i, n))
            })
            .collect();
        let last = std::mem::take(&mut self.lane_last_clip);
        self.lane_last_clip = last
            .into_iter()
            .filter_map(|((s, lane), clip)| match s == id {
                true => to.get(&lane).map(|n| ((s, *n), clip)),
                false => Some(((s, lane), clip)),
            })
            .collect();
        for list in [&mut self.pending, &mut self.late] {
            list.retain_mut(|p| {
                if p.seq != id {
                    return true;
                }
                to.get(&p.lane).map(|n| p.lane = *n).is_some()
            });
        }
        self.not_confirmed.retain(|(s, _), _| *s != id);
    }

    fn set_banks(&mut self, banks: std::collections::BTreeMap<String, u32>) -> Result<(), String> {
        let composition = self
            .composition
            .clone()
            .ok_or("not connected to Resolume")?;
        let count = self.bank_count().max(1);
        if let Some(bank) = banks.values().find(|b| **b >= count) {
            return Err(format!("there is no bank {}", bank + 1));
        }
        let kept = self.patterns.file.banks.entry(composition).or_default();
        for (layer, bank) in banks {
            kept.insert(layer, bank);
        }
        self.patterns.save();
        self.structure_dirty = true;
        for id in self.active_patterns() {
            self.refresh_pattern(id);
        }
        Ok(())
    }

    fn bank_count(&self) -> u32 {
        self.index
            .as_ref()
            .map_or(0, |i| (i.columns.len() as u32).div_ceil(BANK_SIZE))
    }

    fn pattern_to_sequence(&mut self, id: Uuid, new: Uuid) -> Result<(), String> {
        let index = self.index.as_ref().ok_or("not connected to Resolume")?;
        let live = index.live_deck.clone().ok_or("no live deck")?;
        let model = self.model.as_ref().ok_or("sequence file not loaded")?;
        let p = self.patterns.file.find(id).ok_or("unknown pattern")?;
        let name = unique_name(&p.sequence.name, |n| {
            model
                .decks
                .get(&live)
                .is_some_and(|d| d.sequences.iter().any(|s| s.name == n))
        });
        let banks = self.patterns.banks(self.composition.as_deref());
        let seq = p.to_sequence(&banks, index, new, name);
        if seq.lanes.is_empty() {
            return Err("it has no steps".into());
        }
        let mut file = model.clone();
        file.decks.entry(live).or_default().sequences.push(seq);
        seq_core::validate(&file).map_err(|e| {
            e.first()
                .map(ToString::to_string)
                .unwrap_or_else(|| "invalid".into())
        })?;
        self.replace_model(file);
        Ok(())
    }

    pub(super) fn patterns_view(&self) -> PatternsView {
        let banks = self.patterns.banks(self.composition.as_deref());
        PatternsView {
            patterns: self
                .patterns
                .file
                .patterns
                .iter()
                .map(|p| PatternView {
                    bars: p.bars,
                    view: SequenceView {
                        sequence: p.sequence.clone(),
                        pass_sixteenths: p.length(),
                        binding: None,
                        resolution: self
                            .index
                            .as_ref()
                            .map(|i| self.resolution(&p.banked(&banks), i)),
                        mosaic_key: String::new(),
                    },
                })
                .collect(),
            banks,
            bank_count: self.bank_count(),
            can_undo: !self.patterns.undo.is_empty(),
            can_redo: !self.patterns.redo.is_empty(),
            error: self.patterns.error.clone(),
            layer: self.cfg.pat_layer.clone(),
            prefix: self.cfg.pat_prefix.clone(),
            sync: self.index.as_ref().map(|i| {
                seq_core::seq_sync::plan(
                    i,
                    &self.cfg.pat_layer,
                    &self.cfg.pat_prefix,
                    &self.pattern_names(),
                    |id| self.states.get(&id).is_some_and(|s| s.is_connected()),
                )
            }),
            clips: self.pat_clip_names(),
        }
    }
}
