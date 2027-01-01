//! Patterns (SPEC §20): a rhythm over several layers with the placeholders A–D instead of clips.
//!
//! A pattern is stored as a [`Sequence`] whose lanes are all slot lanes with the columns 1–4 (A–D), so the
//! timeline editor and [`EditOp`](crate::edit::EditOp) work on it unchanged. A **bank** is four neighbouring
//! columns of a layer; which bank a layer uses is chosen per composition, outside the pattern. To play,
//! [`Pattern::to_play`] moves A–D to the bank's columns, cuts or fills every lane to the pattern's length and the
//! scheduler runs it like any other sequence.
//!
//! Patterns have their own file ([`PatternFile`]); the sequence file format (§6) doesn't change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::index::CompositionIndex;
use crate::model::{
    AfterLastPass, Choice, Lane, LaneEnd, LaneMode, Repeat, SeqFile, Sequence, Start, Step,
    SIXTEENTHS_PER_BAR,
};
use crate::resolve::convert_steps;

/// Placeholders per bank: A, B, C, D.
pub const BANK_SIZE: u32 = 4;
/// Lengths a pattern can have, in bars.
pub const PATTERN_BARS: [u32; 5] = [1, 2, 4, 8, 16];
/// Version of the pattern file.
/// 2: steps may have an opacity curve (format v5 of sequences). Version 1 files load unchanged.
pub const PATTERN_FILE_VERSION: u32 = 2;
/// The deck name patterns are kept under while they are edited (they belong to no Resolume deck).
pub const PATTERN_DECK: &str = "patterns";

/// 0-based bank per layer name; a layer that isn't listed uses bank 0.
pub type Banks = BTreeMap<String, u32>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// Length in bars, one of [`PATTERN_BARS`]; the same for every lane.
    pub bars: u32,
    pub sequence: Sequence,
}

/// `<data-dir>/patterns.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternFile {
    pub version: u32,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    /// Composition name → bank per layer.
    #[serde(default)]
    pub banks: BTreeMap<String, Banks>,
}

impl Default for PatternFile {
    fn default() -> Self {
        Self {
            version: PATTERN_FILE_VERSION,
            patterns: Vec::new(),
            banks: BTreeMap::new(),
        }
    }
}

impl PatternFile {
    pub fn find(&self, id: Uuid) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.sequence.id == id)
    }

    /// Checks what [`crate::validate`] checks for sequences and the rules of patterns.
    pub fn check(&self) -> Result<(), String> {
        if !(1..=PATTERN_FILE_VERSION).contains(&self.version) {
            return Err(format!("unknown pattern file version {}", self.version));
        }
        let file = as_seq_file(self.patterns.iter().map(|p| p.sequence.clone()));
        crate::validate(&file).map_err(|e| {
            e.first()
                .map(ToString::to_string)
                .unwrap_or_else(|| "invalid".into())
        })?;
        self.patterns.iter().try_for_each(Pattern::check)
    }
}

/// Patterns' sequences as a sequence file, for [`crate::edit::apply`] and [`crate::validate`].
pub fn as_seq_file(sequences: impl IntoIterator<Item = Sequence>) -> SeqFile {
    let mut f = SeqFile::new(PATTERN_DECK);
    f.decks
        .entry(PATTERN_DECK.into())
        .or_default()
        .sequences
        .extend(sequences);
    f
}

fn rest(length: u32) -> Step {
    slot_step(None, length)
}

fn slot_step(column: Option<u32>, length: u32) -> Step {
    Step {
        clip: None,
        column,
        length,
        when: None,
        choices: Vec::new(),
        pick: None,
        transition: None,
        tie: false,
        opacity: Vec::new(),
    }
}

/// The first `length` sixteenths of `steps`; the step that crosses the end is shortened.
fn cut(steps: &[Step], length: u64) -> Vec<Step> {
    let mut left = length;
    let mut out = Vec::new();
    for s in steps {
        if left == 0 {
            break;
        }
        let mut s = s.clone();
        s.length = u64::from(s.length).min(left) as u32;
        left -= u64::from(s.length);
        out.push(s);
    }
    out
}

/// Fills `steps` up to `length` sixteenths with a rest.
fn fill(steps: &mut Vec<Step>, length: u64) {
    let have: u64 = steps.iter().map(|s| u64::from(s.length)).sum();
    if have < length {
        steps.push(rest((length - have) as u32));
    }
}

fn shift_columns(step: &mut Step, by: u32) {
    if let Some(c) = &mut step.column {
        *c += by;
    }
    for c in step.choices.iter_mut().flatten() {
        if let Choice::Column(c) = c {
            *c += by;
        }
    }
}

impl Pattern {
    /// Length in sixteenths.
    pub fn length(&self) -> u64 {
        u64::from(self.bars) * u64::from(SIXTEENTHS_PER_BAR)
    }

    pub fn check(&self) -> Result<(), String> {
        let name = &self.sequence.name;
        if !PATTERN_BARS.contains(&self.bars) {
            return Err(format!(
                "{name:?}: {} bars; a pattern has 1, 2, 4, 8 or 16",
                self.bars
            ));
        }
        for (i, l) in self.sequence.lanes.iter().enumerate() {
            if l.mode != LaneMode::Slot {
                return Err(format!("{name:?}: lane {i} is not a slot lane"));
            }
            if self.sequence.lanes[..i].iter().any(|o| o.layer == l.layer) {
                return Err(format!("{name:?}: two lanes on layer {:?}", l.layer));
            }
            let too_high = |c: u32| c > BANK_SIZE;
            for s in &l.steps {
                let choice = s
                    .choices
                    .iter()
                    .any(|c| matches!(c, Some(Choice::Column(c)) if too_high(*c)));
                if s.column.is_some_and(too_high) || choice {
                    return Err(format!("{name:?}: a pattern's steps are A to D"));
                }
            }
        }
        Ok(())
    }

    /// A–D moved to the columns of each layer's bank; lengths as stored (for the editor's view).
    pub fn banked(&self, banks: &Banks) -> Sequence {
        let mut seq = self.sequence.clone();
        for lane in &mut seq.lanes {
            let by = banks.get(&lane.layer).copied().unwrap_or(0) * BANK_SIZE;
            for s in &mut lane.steps {
                shift_columns(s, by);
            }
        }
        seq
    }

    /// What the scheduler plays: banked, every lane exactly as long as the pattern (what lies beyond is left
    /// out, a shorter lane ends with a rest), looping from the next bar. A lane without steps stays empty: it
    /// leaves its layer alone.
    pub fn to_play(&self, banks: &Banks) -> Sequence {
        let mut seq = self.banked(banks);
        for lane in &mut seq.lanes {
            if lane.steps.is_empty() {
                continue;
            }
            lane.steps = cut(&lane.steps, self.length());
            fill(&mut lane.steps, self.length());
            lane.end = LaneEnd::LoopToEnd;
        }
        seq.start = Start::Bar { bars: 1 };
        seq.repeat = Repeat::Infinite;
        seq.after_last_pass = AfterLastPass::Clear;
        seq
    }

    /// Sets the length. Shorter: the steps beyond it stay stored. Longer: they come back; a lane with nothing
    /// beyond the old length repeats what it has.
    pub fn set_bars(&mut self, bars: u32) {
        let old = self.length();
        self.bars = bars;
        let new = self.length();
        for lane in &mut self.sequence.lanes {
            if new <= old || lane.steps.is_empty() || lane.length() > old {
                continue;
            }
            fill(&mut lane.steps, old);
            let once = lane.steps.clone();
            for _ in 1..new / old {
                lane.steps.extend(once.iter().cloned());
            }
        }
    }

    /// A sequence for the Sequencer tab: what plays now, with the clips that are in the banks' slots.
    pub fn to_sequence(
        &self,
        banks: &Banks,
        index: &CompositionIndex,
        id: Uuid,
        name: String,
    ) -> Sequence {
        let mut seq = self.to_play(banks);
        seq.id = id;
        seq.name = name;
        seq.lanes.retain(|l| !l.steps.is_empty());
        for lane in &mut seq.lanes {
            lane.steps = convert_steps(lane, LaneMode::Clip, Some(index));
            lane.mode = LaneMode::Clip;
        }
        seq
    }

    /// Puts the lanes in the order of `layers` (Resolume's, top layer first); lanes on other layers go last, in
    /// the order they had.
    pub fn sort_lanes(&mut self, layers: &[String]) {
        self.sequence.lanes.sort_by_key(|l| {
            layers
                .iter()
                .position(|n| *n == l.layer)
                .unwrap_or(usize::MAX)
        });
    }
}

/// A new pattern with one empty lane per layer.
pub fn new_pattern(id: Uuid, name: String, bars: u32, layers: &[String]) -> Pattern {
    Pattern {
        bars,
        sequence: Sequence {
            id,
            name,
            start: Start::Bar { bars: 1 },
            repeat: Repeat::Infinite,
            after_last_pass: AfterLastPass::Clear,
            sections: Vec::new(),
            lanes: layers.iter().map(|l| new_lane(l.clone())).collect(),
        },
    }
}

pub fn new_lane(layer: String) -> Lane {
    Lane {
        layer,
        mode: LaneMode::Slot,
        end: LaneEnd::LoopToEnd,
        transition: None,
        steps: Vec::new(),
    }
}

/// Steps from a line of beats: `A`–`D` starts a placeholder, `-` lets it run on, `.` is a rest.
fn beats(line: &str) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for ch in line.chars() {
        let column = match ch {
            'A'..='D' => Some(ch as u32 - 'A' as u32 + 1),
            _ => None,
        };
        match out.last_mut() {
            Some(last) if ch == '-' || (ch == '.' && last.column.is_none()) => last.length += 4,
            _ => out.push(slot_step(column, 4)),
        }
    }
    out
}

/// The patterns to begin with. `layers`: the layers to play on, bottom one first (pictures, overlay, effects);
/// with fewer layers, or an empty name for one, the patterns have fewer lanes.
pub fn starter_set(layers: &[String], mut new_id: impl FnMut() -> Uuid) -> Vec<Pattern> {
    // Name, bars, lines for the bottom, the middle and the top layer.
    const SET: [(&str, u32, [&str; 3]); 8] = [
        ("Accent", 1, ["AAAB", "A---", "...A"]),
        ("Cut", 1, ["ABAB", "", ""]),
        ("Round", 1, ["ABCD", "", ""]),
        ("Calm", 4, ["A-------B-------", "A---------------", ""]),
        ("Fill", 4, ["A---A---A---BCDB", "", "............ABAB"]),
        ("Call and answer", 2, ["A---....", "....A---", ""]),
        (
            "Build-up",
            4,
            ["A---B---C---D---", "....A---B---C---", "........A.A.AAAA"],
        ),
        ("Flash on 4", 1, ["", "", "...A"]),
    ];
    SET.iter()
        .filter_map(|(name, bars, lines)| {
            let lanes: Vec<Lane> = layers
                .iter()
                .zip(lines)
                .filter(|(layer, line)| !layer.is_empty() && !line.is_empty())
                .map(|(layer, line)| Lane {
                    steps: beats(line),
                    ..new_lane(layer.clone())
                })
                .rev()
                .collect();
            (!lanes.is_empty()).then(|| {
                let mut p = new_pattern(new_id(), (*name).to_owned(), *bars, &[]);
                p.sequence.lanes = lanes;
                p
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(bars: u32, lanes: &[(&str, &str)]) -> Pattern {
        let mut p = new_pattern(Uuid::from_u128(1), "P".into(), bars, &[]);
        p.sequence.lanes = lanes
            .iter()
            .map(|(l, line)| Lane {
                steps: beats(line),
                ..new_lane((*l).to_owned())
            })
            .collect();
        p
    }

    fn cols(l: &Lane) -> Vec<(Option<u32>, u32)> {
        l.steps.iter().map(|s| (s.column, s.length)).collect()
    }

    #[test]
    fn each_lane_plays_its_own_bank() {
        let p = pattern(1, &[("FX", "...A"), ("BG", "AABD")]);
        let banks = Banks::from([("BG".to_owned(), 2)]);
        let s = p.to_play(&banks);
        assert_eq!(cols(&s.lanes[0]), [(None, 12), (Some(1), 4)]);
        assert_eq!(
            cols(&s.lanes[1]),
            [(Some(9), 4), (Some(9), 4), (Some(10), 4), (Some(12), 4)]
        );
        assert_eq!(s.start, Start::Bar { bars: 1 });
        assert_eq!(s.repeat, Repeat::Infinite);
    }

    #[test]
    fn short_lanes_end_with_a_rest_and_long_ones_are_cut() {
        let p = pattern(
            1,
            &[("A", "AB"), ("B", "A---B---"), ("C", "A-----"), ("D", "")],
        );
        let s = p.to_play(&Banks::new());
        assert_eq!(cols(&s.lanes[0]), [(Some(1), 4), (Some(2), 4), (None, 8)]);
        assert_eq!(cols(&s.lanes[1]), [(Some(1), 16)]);
        assert_eq!(cols(&s.lanes[2]), [(Some(1), 16)]);
        assert!(s.lanes[3].steps.is_empty(), "leaves its layer alone");
    }

    #[test]
    fn longer_repeats_and_shorter_keeps_what_is_beyond() {
        let mut p = pattern(1, &[("A", "AB"), ("B", "AAAB")]);
        p.set_bars(2);
        assert_eq!(p.sequence.lanes[0].length(), 32);
        assert_eq!(
            cols(&p.sequence.lanes[0])[2..],
            [(None, 8), (Some(1), 4), (Some(2), 4), (None, 8)]
        );
        // Shorter and back: nothing lost, nothing repeated again.
        let before = p.clone();
        p.set_bars(1);
        assert_eq!(p.sequence, before.sequence);
        assert_eq!(p.to_play(&Banks::new()).pass_length(), 16);
        p.set_bars(2);
        assert_eq!(p, before);
    }

    #[test]
    fn checks_placeholders_lengths_and_layers() {
        assert!(pattern(4, &[("A", "ABCD")]).check().is_ok());
        assert!(pattern(3, &[("A", "ABCD")]).check().is_err());
        assert!(pattern(1, &[("A", "A"), ("A", "B")]).check().is_err());
        let mut p = pattern(1, &[("A", "A")]);
        p.sequence.lanes[0].steps[0].column = Some(5);
        assert!(p.check().is_err());
    }

    #[test]
    fn lanes_follow_the_layer_order() {
        let mut p = pattern(1, &[("gone", "A"), ("BG", "A"), ("FX", "A")]);
        p.sort_lanes(&["FX".into(), "MID".into(), "BG".into()]);
        let order: Vec<&str> = p.sequence.lanes.iter().map(|l| l.layer.as_str()).collect();
        assert_eq!(order, ["FX", "BG", "gone"]);
    }

    #[test]
    fn starter_set_leaves_out_a_layer_without_a_name() {
        let layers = ["BG".to_owned(), String::new(), "FX".to_owned()];
        for p in starter_set(&layers, || Uuid::from_u128(1)) {
            assert!(p.sequence.lanes.iter().all(|l| !l.layer.is_empty()));
        }
    }

    #[test]
    fn starter_set_is_valid_for_any_number_of_layers() {
        for n in 1..=3 {
            let layers: Vec<String> = ["BG", "OV", "FX"][..n]
                .iter()
                .map(|s| (*s).into())
                .collect();
            let mut i = 0;
            let patterns = starter_set(&layers, || {
                i += 1;
                Uuid::from_u128(i)
            });
            assert!(patterns.len() >= 6);
            let file = PatternFile {
                patterns,
                ..PatternFile::default()
            };
            file.check().unwrap();
            for p in &file.patterns {
                for l in &p.sequence.lanes {
                    assert_eq!(l.length(), p.length(), "{} {}", p.sequence.name, l.layer);
                }
            }
            let json = serde_json::to_string(&file).unwrap();
            assert_eq!(serde_json::from_str::<PatternFile>(&json).unwrap(), file);
        }
    }
}
