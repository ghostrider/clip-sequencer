//! Round-trip tests of the sequence file format against fixture files (SPEC §6).

use seq_core::model::{Choice, Pick, Section, Transition, When};
use seq_core::{
    from_json, to_json, AfterLastPass, LaneEnd, LaneMode, LoadError, Repeat, Start, Step,
    ValidationErrorKind,
};
use serde_json::Value;

/// The example of SPEC §6 (format version 4).
const SPEC_EXAMPLE: &str = include_str!("fixtures/spec-example.seq.json");
/// The SPEC example as it was in format version 3 (before release 0.5).
const SPEC_EXAMPLE_V3: &str = include_str!("fixtures/spec-example-v3.seq.json");
/// [`SPEC_EXAMPLE_V3`] in format version 1 (lengths in eighths, no slot lane).
const SPEC_EXAMPLE_V1: &str = include_str!("fixtures/spec-example-v1.seq.json");
const FULL: &str = include_str!("fixtures/full.seq.json");
const INVALID: &str = include_str!("fixtures/invalid.seq.json");

/// parse → serialize → parse gives the same model, and the serialized JSON carries exactly the
/// same data as the fixture (compared as JSON values, so whitespace and key order don't matter).
fn assert_round_trip(fixture: &str) {
    let file = from_json(fixture).expect("fixture parses");
    let text = to_json(&file);
    assert_eq!(from_json(&text).expect("output parses"), file);
    let original: Value = serde_json::from_str(fixture).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written, original);
    // Writing is deterministic: a second save produces identical bytes.
    assert_eq!(to_json(&from_json(&text).unwrap()), text);
}

#[test]
fn spec_example_round_trips() {
    assert_round_trip(SPEC_EXAMPLE);
}

#[test]
fn full_fixture_round_trips() {
    assert_round_trip(FULL);
}

#[test]
fn spec_example_maps_to_model() {
    let file = from_json(SPEC_EXAMPLE).unwrap();
    assert_eq!(file.version, 5);
    assert_eq!(file.composition, "MyShow");
    let seq = &file.decks["Act 1"].sequences[0];
    assert_eq!(seq.id.to_string(), "6f1c2a9e-0d5b-4c1e-9a0f-2f7d4c1b8e11");
    assert_eq!(seq.name, "Drop A");
    assert_eq!(seq.start, Start::Bar { bars: 4 });
    assert_eq!(seq.repeat, Repeat::Count { count: 4 });
    assert_eq!(seq.after_last_pass, AfterLastPass::Clear);
    assert_eq!(
        seq.sections,
        [
            Section {
                at: 0,
                name: "Intro".into()
            },
            Section {
                at: 128,
                name: "Drop".into()
            }
        ]
    );
    let lane = &seq.lanes[0];
    assert_eq!(lane.layer, "BG");
    assert_eq!(lane.end, LaneEnd::LoopToEnd);
    assert_eq!(lane.mode, LaneMode::Clip);
    assert_eq!(
        lane.transition,
        Some(Transition {
            length: 4,
            blend: Some("Alpha".into())
        })
    );
    let first = &lane.steps[0];
    let clip = first.clip.as_ref().unwrap();
    assert_eq!(clip.id, Some(1712345));
    assert_eq!(clip.name.as_deref(), Some("Tunnel Red"));
    assert_eq!(clip.file.as_deref(), Some("tunnel_red.mov"));
    assert_eq!(first.length, 32);
    assert!(
        matches!(&first.choices[..], [Some(Choice::Clip(c)), None] if c.name.as_deref() == Some("Tunnel Blue"))
    );
    assert_eq!(first.pick, Some(Pick::Cycle));
    assert_eq!(lane.steps[1], Step::clip(None, 16));
    let strobe = &lane.steps[2];
    assert_eq!(strobe.when, Some(When::Last));
    assert_eq!(
        strobe.transition,
        Some(Transition {
            length: 0,
            blend: None
        })
    );
    let slot = &seq.lanes[1];
    assert_eq!(slot.layer, "FG");
    assert_eq!(slot.mode, LaneMode::Slot);
    assert_eq!(slot.transition, None);
    assert_eq!(
        slot.steps,
        [
            Step {
                when: Some(When::Cycle { pass: 2, of: 2 }),
                opacity: vec![
                    seq_core::opacity::CurvePoint::new(0, 1000),
                    seq_core::opacity::CurvePoint::new(750, 1000),
                    seq_core::opacity::CurvePoint::new(1000, 0),
                ],
                ..Step::slot(Some(1), 16)
            },
            Step {
                choices: vec![Some(Choice::Column(3)), Some(Choice::Column(4))],
                pick: Some(Pick::Random),
                ..Step::slot(Some(2), 16)
            },
            Step::slot(None, 16)
        ]
    );
    assert_eq!(seq.pass_length(), 64);
}

#[test]
fn v3_file_migrates_unchanged_but_for_version_and_start() {
    let file = from_json(SPEC_EXAMPLE_V3).unwrap();
    assert_eq!(file.version, 5);
    let mut expected: Value = serde_json::from_str(SPEC_EXAMPLE_V3).unwrap();
    expected["version"] = 5.into();
    for seq in expected["decks"]["Act 1"]["sequences"]
        .as_array_mut()
        .unwrap()
    {
        assert_eq!(seq["start"], "immediate");
        seq["start"] = serde_json::json!({ "mode": "immediate" });
    }
    let written: Value = serde_json::from_str(&to_json(&file)).unwrap();
    assert_eq!(written, expected);
}

/// The demo of `docs/samples` in format v4, and the same as 0.4.x saved it (version 3).
const DEMO: &str = include_str!("../../../docs/samples/demo.seq.json");
const DEMO_V3: &str = include_str!("../../../docs/samples/demo-v3.seq.json");

#[test]
fn demo_sample_round_trips_and_its_v3_copy_migrates_to_it() {
    assert_round_trip(DEMO);
    assert_eq!(seq_core::file_version(DEMO), Some(5));
    assert_eq!(seq_core::file_version(DEMO_V3), Some(3));
    assert_eq!(from_json(DEMO_V3).unwrap(), from_json(DEMO).unwrap());
}

#[test]
fn v1_file_migrates_to_the_current_document() {
    // Lengths double (eighths -> sixteenths), everything else is unchanged. The v3 example also has
    // a slot lane, which v1 cannot have: compare without it.
    let mut current = from_json(SPEC_EXAMPLE_V3).unwrap();
    for d in current.decks.values_mut() {
        for s in &mut d.sequences {
            s.lanes.retain(|l| l.mode == LaneMode::Clip);
        }
    }
    assert_eq!(from_json(SPEC_EXAMPLE_V1).unwrap(), current);
}

#[test]
fn full_fixture_covers_all_variants() {
    let file = from_json(FULL).unwrap();
    let all: Vec<_> = file.decks.values().flat_map(|d| &d.sequences).collect();
    let repeats: Vec<_> = all.iter().map(|s| s.repeat).collect();
    assert!(repeats.contains(&Repeat::Once));
    assert!(repeats.contains(&Repeat::Infinite));
    assert!(repeats.contains(&Repeat::Count { count: 2 }));
    let ends: Vec<_> = all.iter().flat_map(|s| &s.lanes).map(|l| l.end).collect();
    for e in [LaneEnd::LoopToEnd, LaneEnd::Hold, LaneEnd::Clear] {
        assert!(ends.contains(&e), "{e:?} not covered");
    }
    assert!(file.decks["empty"].sequences.is_empty());
    let (deck, seq) = file
        .find_sequence("0b5e3a52-8f0e-4e8e-b1d2-7c4f6a9d1e03".parse().unwrap())
        .unwrap();
    assert_eq!(deck, "2132323");
    assert_eq!(seq.name, "§ odd name: \"quotes\" & ümlauts");
}

#[test]
fn invalid_fixture_reports_every_problem() {
    let Err(LoadError::Invalid(errors)) = from_json(INVALID) else {
        panic!("expected validation errors");
    };
    let kinds: Vec<_> = errors.iter().map(|e| &e.kind).collect();
    assert_eq!(errors.len(), 13, "{errors:#?}");
    assert!(matches!(
        kinds[0],
        ValidationErrorKind::CountTooSmall { count: 1 }
    ));
    assert!(matches!(kinds[1], ValidationErrorKind::ZeroLength));
    assert!(matches!(kinds[2], ValidationErrorKind::EmptyClipRef));
    assert!(matches!(kinds[3], ValidationErrorKind::ZeroColumn));
    assert!(matches!(
        kinds[4],
        ValidationErrorKind::DuplicateName { first_index: 0, .. }
    ));
    assert!(matches!(kinds[5], ValidationErrorKind::NoLanes));
    // Format v4 fields.
    let v4: Vec<_> = errors[6..]
        .iter()
        .map(|e| (e.path.as_str(), &e.kind))
        .collect();
    let at = |rest: &str| format!(r#"decks["Act 1"].sequences[2] "Drop B".{rest}"#);
    assert_eq!(
        v4,
        [
            (
                at("start.bars").as_str(),
                &ValidationErrorKind::StartBars { bars: 3 }
            ),
            (
                at("sections[1].at").as_str(),
                &ValidationErrorKind::DuplicateSection { at: 8 }
            ),
            (
                at("lanes[0].transition.length").as_str(),
                &ValidationErrorKind::TransitionTooLong { length: 300 }
            ),
            (
                at("lanes[0].steps[0].when").as_str(),
                &ValidationErrorKind::CycleOutOfRange { pass: 1, of: 1 }
            ),
            (
                at("lanes[0].steps[0].choices").as_str(),
                &ValidationErrorKind::TooManyChoices { count: 4 }
            ),
            (
                at("lanes[0].steps[0].choices[1]").as_str(),
                &ValidationErrorKind::EmptyClipRef
            ),
            (
                at("lanes[1].steps[0].choices[0]").as_str(),
                &ValidationErrorKind::ZeroColumn
            ),
        ]
    );
    let message = LoadError::Invalid(errors).to_string();
    assert!(
        message.starts_with("13 problem(s) in sequence file:"),
        "{message}"
    );
    assert!(message.contains(r#"decks["Act 1"].sequences[0] "Drop A".lanes[0].steps[0].length"#));
}
