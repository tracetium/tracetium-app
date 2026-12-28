//! Connector references against a board read from its file.

use tr_model::assembly::{Assembly, ConnectorRef, ConnectorState, ErrorKind};
use tr_model::assembly_link::{
    board_components, connector_candidates, has_connector_prefix, is_referenced_by, resolve,
    BoardComponent, CandidateRule, Match,
};
use tr_model::our_id::{OurId, SeededIds};
use tr_model::units::{mm, Point};
use tr_model::{Board, BoardBuilder, ComponentId, Layer, PadShape, Side, SourceLink};

fn part(b: &mut BoardBuilder, designator: &str, key: &str, pins: &[&str]) -> ComponentId {
    let id = b.add_component(designator, "HDR", Point::mm(0.0, 0.0), 0.0, Side::Top);
    for (i, pin) in pins.iter().enumerate() {
        b.add_smd_pad(
            Some(id),
            pin,
            Point::mm(i as f64, 0.0),
            Layer::Copper(0),
            PadShape::rect(mm(1.0), mm(1.0)),
            None,
        );
    }
    if !key.is_empty() {
        b.component_mut(id).unwrap().source = Some(SourceLink {
            unique_id: key.into(),
            ..Default::default()
        });
    }
    id
}

fn component(designator: &str, key: Option<&str>, pins: &[&str]) -> BoardComponent {
    BoardComponent {
        designator: designator.into(),
        footprint: String::new(),
        comment: String::new(),
        source_key: key.map(str::to_string),
        pins: pins.iter().map(|p| p.to_string()).collect(),
        system_connector: false,
    }
}

/// An assembly with one board entry `MB2` and the connector references given as (designator, key, pins).
fn stored(refs: &[(&str, Option<&str>, &[&str])]) -> (Assembly, Vec<OurId>) {
    let mut ids = SeededIds::new(7);
    let mut asm = Assembly::new("Rack", &mut ids).unwrap();
    asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
    let b2 = asm
        .add_board(&mut ids, "b/B.kicad_pro", "B.kicad_pcb")
        .unwrap();
    let list = refs
        .iter()
        .map(|(d, k, p)| asm.add_connector(&mut ids, b2, d, *k, p).unwrap())
        .collect();
    (asm, list)
}

fn refs<'a>(asm: &'a Assembly, ids: &[OurId]) -> Vec<&'a ConnectorRef> {
    ids.iter().map(|id| asm.connector(*id).unwrap()).collect()
}

fn sample_board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    part(&mut b, "R1", "\\AAAA", &["1", "2"]);
    // pads in board order 10, 2, 1, a second pad "2" and one without a name
    part(&mut b, "J3", "\\SHEET\\KEYJ3", &["10", "2", "1", "2", ""]);
    let u1 = part(&mut b, "U1", "", &["A1"]);
    b.component_mut(u1).unwrap().user_parameters =
        Some(vec![("system".to_string(), " connector ".to_string())]);
    let j10 = part(&mut b, "J10", "", &["1"]);
    b.component_mut(j10)
        .unwrap()
        .parameters
        .insert("System".into(), "Connector".into());
    let other = part(&mut b, "J2", "", &["1"]);
    b.component_mut(other)
        .unwrap()
        .parameters
        .insert("System".into(), "Power".into());
    // not referable: no designator
    part(&mut b, "", "\\ZZZZ", &["1"]);
    b.build()
}

#[test]
fn a_board_gives_designator_key_pins_and_the_connector_mark() {
    let list = board_components(&sample_board());
    let names: Vec<&str> = list.iter().map(|c| c.designator.as_str()).collect();
    // designator order with digit runs as numbers; the component without a designator is left out
    assert_eq!(names, ["J2", "J3", "J10", "R1", "U1"]);
    let j3 = &list[1];
    assert_eq!(j3.source_key.as_deref(), Some("\\SHEET\\KEYJ3"));
    assert_eq!(j3.pins, ["1", "2", "10"]);
    assert!(!j3.system_connector);
    assert_eq!(list[0].source_key, None);
    assert!(!list[0].system_connector, "System = Power is no connector");
    assert!(list[2].system_connector, "parameter System = Connector");
    assert!(
        list[4].system_connector,
        "the file's own parameter list, compared without case"
    );
    assert_eq!(
        j3.state(),
        ConnectorState {
            designator: "J3".into(),
            source_key: Some("\\SHEET\\KEYJ3".into()),
            pins: vec!["1".into(), "2".into(), "10".into()],
        }
    );
}

#[test]
fn marked_connectors_are_the_candidates_when_the_board_marks_any() {
    let list = board_components(&sample_board());
    let c = connector_candidates(&list);
    assert_eq!(c.rule, CandidateRule::System);
    let names: Vec<&str> = c.list.iter().map(|c| c.designator.as_str()).collect();
    assert_eq!(names, ["J10", "U1"]);
}

#[test]
fn without_a_mark_the_designator_prefix_offers_candidates() {
    let list: Vec<BoardComponent> = [
        "J1", "CN12", "P3", "X4", "PS1", "JP1", "XTAL1", "J", "R1", "cn2", "CNX1", "1J",
    ]
    .iter()
    .map(|d| component(d, None, &["1"]))
    .collect();
    let c = connector_candidates(&list);
    assert_eq!(c.rule, CandidateRule::Prefix);
    let names: Vec<&str> = c.list.iter().map(|c| c.designator.as_str()).collect();
    assert_eq!(names, ["J1", "CN12", "P3", "X4", "cn2"]);
    assert!(has_connector_prefix("J1A"));
    assert!(!has_connector_prefix(""));
    // nothing to offer is still the prefix rule with an empty list
    let none = [component("R1", None, &[])];
    let c = connector_candidates(&none);
    assert_eq!((c.rule, c.list.len()), (CandidateRule::Prefix, 0));
}

#[test]
fn already_referenced_goes_by_key_and_by_designator_without_one() {
    let j3 = component("J3", Some("k3"), &[]);
    assert!(is_referenced_by(&j3, "J5", Some("k3")), "same key");
    assert!(
        !is_referenced_by(&j3, "J3", Some("other")),
        "both have a key: the key decides"
    );
    assert!(is_referenced_by(&j3, "J3", None), "no stored key");
    let bare = component("J3", None, &[]);
    assert!(is_referenced_by(&bare, "J3", Some("k3")));
    assert!(!is_referenced_by(&bare, "J4", None));
}

#[test]
fn a_renamed_connector_with_the_same_key_is_followed() {
    let (asm, ids) = stored(&[("J3", Some("k3"), &["1", "2"])]);
    let board = [
        component("J1", Some("k1"), &["1"]),
        component("J5", Some("k3"), &["1", "2"]),
    ];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].connector, ids[0]);
    assert_eq!(out[0].how, Match::ByKey);
    assert!(out[0].is_resolved());
    assert_eq!(out[0].state.designator, "J5");
    assert_eq!(out[0].state.source_key.as_deref(), Some("k3"));
    assert_eq!(out[0].notes, ["J3 is now J5 on MB2"]);
}

#[test]
fn the_key_wins_over_a_designator_that_now_names_another_component() {
    // J3 and J5 swapped their designators on the board
    let (asm, ids) = stored(&[("J3", Some("k3"), &["1"]), ("J5", Some("k5"), &["1"])]);
    let board = [
        component("J3", Some("k5"), &["1"]),
        component("J5", Some("k3"), &["1"]),
    ];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out[0].state.designator, "J5");
    assert_eq!(out[1].state.designator, "J3");
    assert_eq!(out[0].notes, ["J3 is now J5 on MB2"]);
    assert_eq!(out[1].notes, ["J5 is now J3 on MB2"]);
}

#[test]
fn a_deleted_connector_stays_as_stored_and_is_reported() {
    let (asm, ids) = stored(&[("J3", Some("k3"), &["1", "2"])]);
    let board = [component("J1", Some("k1"), &["1"])];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out[0].how, Match::Unresolved);
    assert!(!out[0].is_resolved());
    assert_eq!(out[0].state, asm.connector(ids[0]).unwrap().state());
    assert_eq!(out[0].notes, ["J3 on MB2 is not on the board any more"]);
    // an empty board (not read, no components): every reference unresolved, none dropped
    let out = resolve("MB2", refs(&asm, &ids), &[]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].how, Match::Unresolved);
}

#[test]
fn without_a_key_match_the_designator_decides_and_the_new_key_is_taken() {
    let (asm, ids) = stored(&[
        ("J3", Some("gone"), &["1"]),
        ("J4", None, &["1"]),
        ("J6", Some("k6"), &["1"]),
    ]);
    let board = [
        component("J3", Some("new3"), &["1"]),
        component("J4", Some("k4"), &["1"]),
        component("J6", None, &["1"]),
    ];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out[0].how, Match::ByDesignator);
    assert_eq!(out[0].state.source_key.as_deref(), Some("new3"));
    assert_eq!(
        out[0].notes,
        ["J3 on MB2: matched by designator (its source key changed)"]
    );
    // a reference stored without a key learns the component's key silently
    assert_eq!(out[1].how, Match::ByDesignator);
    assert_eq!(out[1].state.source_key.as_deref(), Some("k4"));
    assert!(out[1].notes.is_empty());
    // the component lost its key: the stored key is kept
    assert_eq!(out[2].how, Match::ByDesignator);
    assert_eq!(out[2].state.source_key.as_deref(), Some("k6"));
    assert!(out[2].notes.is_empty());
}

#[test]
fn an_ambiguous_match_is_unresolved() {
    let (asm, ids) = stored(&[
        ("J3", Some("dup"), &["1"]),
        ("J9", Some("dup"), &["1"]),
        ("J7", None, &["1"]),
    ]);
    let board = [
        component("J3", Some("dup"), &["1", "2"]),
        component("J4", Some("dup"), &["1"]),
        component("J7", None, &["1"]),
        component("J7", None, &["1"]),
    ];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    // the key is on two components: the stored designator tells which
    assert_eq!(out[0].how, Match::ByKey);
    assert_eq!(out[0].state.pins, ["1", "2"]);
    // … and cannot for J9
    assert_eq!(out[1].how, Match::Unresolved);
    // two components named J7
    assert_eq!(out[2].how, Match::Unresolved);
}

#[test]
fn a_changed_pin_list_is_taken_and_noted() {
    let (asm, ids) = stored(&[("J3", Some("k3"), &["1", "2", "3", "4"])]);
    let board = [component("J3", Some("k3"), &["1", "2", "3", "5", "6", "7"])];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out[0].state.pins, ["1", "2", "3", "5", "6", "7"]);
    assert_eq!(
        out[0].notes,
        ["J3 on MB2: pins changed (4 to 6; 3 added, 1 removed)"]
    );
    // nothing changed: resolved, same state, no note
    let same = [component("J3", Some("k3"), &["1", "2", "3", "4"])];
    let out = resolve("MB2", refs(&asm, &ids), &same);
    assert_eq!(out[0].how, Match::ByKey);
    assert_eq!(out[0].state, asm.connector(ids[0]).unwrap().state());
    assert!(out[0].notes.is_empty());
}

#[test]
fn two_references_to_one_component_both_resolve() {
    let (asm, ids) = stored(&[("J3", Some("k3"), &["1"]), ("J3", None, &["1"])]);
    let board = [component("J3", Some("k3"), &["1"])];
    let out = resolve("MB2", refs(&asm, &ids), &board);
    assert_eq!(out[0].how, Match::ByKey);
    assert_eq!(out[1].how, Match::ByDesignator);
}

#[test]
fn set_state_checks_everything_before_it_changes_anything() {
    let (mut asm, ids) = stored(&[("J3", Some("k3"), &["1", "2"])]);
    let before = asm.connector(ids[0]).unwrap().clone();
    let bad = [
        (
            ConnectorState {
                designator: String::new(),
                source_key: None,
                pins: vec!["1".into()],
            },
            "designator",
        ),
        (
            ConnectorState {
                designator: "J5".into(),
                source_key: Some("a\nb".into()),
                pins: vec!["1".into()],
            },
            "source_key",
        ),
        (
            ConnectorState {
                designator: "J5".into(),
                source_key: None,
                pins: vec!["1".into(), "1".into()],
            },
            "pins",
        ),
    ];
    for (state, field) in bad {
        let err = asm
            .connector_mut(ids[0])
            .unwrap()
            .set_state(&state)
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Value);
        assert!(err.field.ends_with(field), "{} / {field}", err.field);
        assert!(err.field.contains(&ids[0].to_string()));
        assert_eq!(*asm.connector(ids[0]).unwrap(), before);
    }
    // pins in any order are stored in pin order
    asm.connector_mut(ids[0])
        .unwrap()
        .set_state(&ConnectorState {
            designator: "J5".into(),
            source_key: None,
            pins: vec!["10".into(), "2".into(), "1".into()],
        })
        .unwrap();
    let now = asm.connector(ids[0]).unwrap();
    assert_eq!(now.id(), before.id());
    assert_eq!(now.designator, "J5");
    assert_eq!(now.source_key, None);
    assert_eq!(now.pins(), ["1", "2", "10"]);
    asm.validate().unwrap();
}
