//! Connectors of mechanical parts: in the assembly file, as the end of a cable, and what is refused.
use std::collections::BTreeMap;

use tr_model::assembly::{Assembly, Axis, ErrorKind, Transform};
use tr_model::assembly_harness::HarnessUse;
use tr_model::assembly_part::PartUse;
use tr_model::assembly_part_connector::PartConnector;
use tr_model::assembly_tubes::runs;
use tr_model::harness::{End, Harness, HarnessConnector, Wire};
use tr_model::our_id::{OurId, SeededIds};
use tr_model::units::UNITS_PER_MM;

const GOLDEN: &str = include_str!("../data/assembly_v1_part_connector.TrMbd");
const PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/assembly_v1_part_connector.TrMbd"
);

/// A battery and a motor, joined by a cable with two wires.
struct Joined {
    asm: Assembly,
    harness: Harness,
    parts: [OurId; 2],
    ends: [OurId; 2],
}

fn joined() -> Joined {
    let ids = &mut SeededIds::new(0x77);
    let mut asm = Assembly::new("Drive", ids).unwrap();
    let mut battery = PartUse::new(ids, "Battery", "mech/battery.step");
    let mut lead = PartConnector::new(ids, "Lead", [10 * UNITS_PER_MM, 0, 0]);
    lead.set_pins(vec!["10".into(), "2".into(), "1".into()]);
    battery.connectors.push(lead);
    // the motor lies on its side, its tags point along +X of its file
    let mut motor = PartUse::new(ids, "Motor", "mech/motor.step");
    motor.transform = Transform {
        origin: [0, 100 * UNITS_PER_MM, 0],
        ..Transform::IDENTITY
    }
    .quarter_turned(Axis::Z, 1);
    let mut tags = PartConnector::new(ids, &motor.next_connector(), [5 * UNITS_PER_MM, 0, 0]);
    tags.set_pins(vec!["1".into(), "2".into()]);
    assert!(tags.point_along([3.0, 0.0, 0.0]) && !tags.point_along([0.0; 3]));
    motor.connectors.push(tags);
    let parts = [battery.id(), motor.id()];
    let ends = [battery.connectors[0].id(), motor.connectors[0].id()];

    let mut harness = Harness::new("W1", ids);
    let sides = ["P1", "P2"].map(|name| HarnessConnector::new(ids, name, &["1", "2"]));
    let mut entry = HarnessUse::new(ids, "W1", "W1.TrHar");
    for (side, end) in sides.iter().zip(ends) {
        entry.plug(side.id, Some(end));
    }
    for pin in ["1", "2"] {
        let [a, b] = [&sides[0], &sides[1]].map(|c| End::at(c.id, pin));
        harness.wires.push(Wire::new(ids, a, b));
    }
    harness.connectors = sides.to_vec();
    asm.restore_part(battery).unwrap();
    asm.restore_part(motor).unwrap();
    asm.restore_harness(entry).unwrap();
    Joined {
        asm,
        harness,
        parts,
        ends,
    }
}

#[test]
fn connectors_of_parts_are_written_with_their_part_and_read_back() {
    let j = joined();
    let text = j.asm.to_text().unwrap();
    if std::env::var_os("TR_BLESS").is_some() {
        std::fs::write(PATH, &text).unwrap();
    }
    assert_eq!(text, GOLDEN);
    let read = Assembly::from_text(GOLDEN).unwrap();
    assert_eq!(read, j.asm);
    let (part, lead) = read.part_connector(j.ends[0]).unwrap();
    assert_eq!(
        (part.id(), lead.pins()),
        (j.parts[0], &["1", "2", "10"].map(String::from)[..])
    );
    assert_eq!(read.plug_name(j.ends[1]).as_deref(), Some("Motor:J1"));
    assert_eq!(read.part(j.parts[1]).unwrap().next_connector(), "J2");
}

#[test]
fn a_cable_runs_between_two_parts_as_they_are_placed() {
    let j = joined();
    let entry = j.asm.harnesses().next().unwrap().id();
    let read = BTreeMap::from([(entry, Ok(j.harness.clone()))]);
    let runs = runs(&j.asm, &BTreeMap::new(), &read);
    assert_eq!(runs.len(), 1);
    let of = |c: OurId| runs[0].exits.iter().find(|e| e.connector == c).unwrap();
    assert_eq!(
        (of(j.ends[0]).at, of(j.ends[0]).out),
        ([10.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    );
    // +X of the file is +Y of the assembly
    assert_eq!(
        (of(j.ends[1]).at, of(j.ends[1]).out),
        ([0.0, 105.0, 0.0], [0.0, 1.0, 0.0])
    );
    // the wires end beside each other, as thick as they are
    let [a, b] = [&runs[0].strands[0], &runs[0].strands[1]];
    for side in 0..2 {
        let apart = (0..3)
            .map(|k| (a.pins[side][k] - b.pins[side][k]).powi(2))
            .sum::<f64>();
        assert!((apart.sqrt() - a.radius - b.radius).abs() < 1e-9);
    }
}

#[test]
fn a_connector_with_a_cable_in_it_stays_until_the_cable_is_out() {
    let mut j = joined();
    let before = j.asm.clone();
    let e = j.asm.remove_part(j.parts[1]).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Referenced);
    let mut bare = j.asm.part(j.parts[1]).unwrap().clone();
    bare.connectors.clear();
    let e = j.asm.set_part(bare.clone()).unwrap_err();
    assert!(e.message.contains("W1 is plugged into it"), "{e:?}");
    assert_eq!(j.asm, before);
    let mut w = j.asm.harnesses().next().unwrap().clone();
    let end = w
        .ends()
        .iter()
        .find(|(_, c)| **c == j.ends[1])
        .map(|(e, _)| *e);
    w.plug(end.unwrap(), None);
    j.asm.set_harness(w).unwrap();
    j.asm.set_part(bare).unwrap();
    assert!(!j.asm.takes_plug(j.ends[1]) && j.asm.takes_plug(j.ends[0]));
    j.asm.validate().unwrap();
}

#[test]
fn a_damaged_connector_is_refused_with_its_place() {
    let cases = [
        (
            "\"out\": [0, 0, 1000000000]",
            "\"out\": [0, 0, 0]",
            "length",
        ),
        (
            "\"out\": [0, 0, 1000000000]",
            "\"out\": [0, 0, 9223372036854775807]",
            "outside",
        ),
        (
            "\"out\": [0, 0, 1000000000]",
            "\"out\": [0, 0, -9223372036854775808]",
            "outside",
        ),
        (
            "\"at\": [1000000000, 0, 0]",
            "\"at\": [9223372036854775807, 0, 0]",
            "10 000 mm",
        ),
        ("\"Lead\"", "\"\"", "empty"),
        ("[\"1\", \"2\", \"10\"]", "[\"1\", \"1\"]", "listed twice"),
    ];
    for (from, to, why) in cases {
        let text = GOLDEN.replacen(from, to, 1);
        assert_ne!(text, GOLDEN, "{from}");
        let e = Assembly::from_text(&text).unwrap_err();
        assert!(e.field.starts_with("parts["), "{to}: {e:?}");
        assert!(e.message.contains(why) && e.line.is_some(), "{to}: {e:?}");
    }
    // an end that leads to a connector no part has
    let j = joined();
    let (head, parts) = GOLDEN.split_once("\"parts\"").unwrap();
    let other = GOLDEN.split("mcn_").nth(1).unwrap()[..32].to_string();
    let gone = head.replacen(&other, &"0".repeat(32), 1);
    let e = Assembly::from_text(&format!("{gone}\"parts\"{parts}")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnknownReference, "{e:?}");
    // two parts with one connector
    let [a, b] = j.ends.map(|c| c.to_string());
    let twice = parts.replace(&a, &b);
    let e = Assembly::from_text(&format!("{head}\"parts\"{twice}")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::DuplicateId, "{e:?}");
}

/// The two tags of a motor are apart: each wire goes to its own.
#[test]
fn pins_with_places_of_their_own_are_stored_and_their_wires_end_there() {
    let mut j = joined();
    let mut motor = j.asm.part(j.parts[1]).unwrap().clone();
    let tags = &mut motor.connectors[0];
    let place = [5 * UNITS_PER_MM, 7 * UNITS_PER_MM, -UNITS_PER_MM];
    assert!(tags.set_pin_place("2", Some(place)) && !tags.set_pin_place("3", Some(place)));
    j.asm.set_part(motor).unwrap();
    let text = j.asm.to_text().unwrap();
    let written =
        "\"places\": [\n            [\"2\", [500000000, 700000000, -100000000]]\n          ]";
    assert!(text.contains(written), "{text}");
    let read = Assembly::from_text(&text).unwrap();
    assert_eq!(read, j.asm);
    assert_eq!(read.to_text().unwrap(), text);

    let entry = read.harnesses().next().unwrap().id();
    let runs = runs(
        &read,
        &BTreeMap::new(),
        &BTreeMap::from([(entry, Ok(j.harness.clone()))]),
    );
    let side = runs[0].exits.iter().position(|e| e.connector == j.ends[1]);
    let side = side.unwrap();
    let ends: Vec<_> = runs[0]
        .strands
        .iter()
        .map(|s| (s.pins[side], s.to_pin))
        .collect();
    let mut own = [false; 2];
    own[side] = true;
    // the motor is turned: +X of the file is +Y of the assembly, +Y is −X
    assert!(ends.contains(&([-7.0, 105.0, -1.0], own)), "{ends:?}");
    // the other wire stays at the connector
    let other = ends.iter().find(|e| e.1 == [false; 2]).unwrap().0;
    let far = (0..3)
        .map(|k| (other[k] - [0.0, 105.0, 0.0][k]).powi(2))
        .sum::<f64>();
    assert!(far.sqrt() < 1.0, "{ends:?}");

    // a pin that goes takes its place with it
    let mut motor = read.part(j.parts[1]).unwrap().clone();
    motor.connectors[0].set_pins(vec!["1".into()]);
    motor.connectors[0].set_pins(vec!["1".into(), "2".into()]);
    assert_eq!(motor.connectors[0].pin_place("2"), None);

    for (row, why) in [
        ("[\"9\", [0, 0, 0]]", "no pin 9"),
        ("[\"2\", [0, 0, 0]], [\"2\", [0, 0, 0]]", "two places"),
        ("[\"2\", [9223372036854775807, 0, 0]]", "10 000 mm"),
        ("[\"2\"]", "must be [pin, [x, y, z]]"),
        ("[\"2\", [0, 0]]", ""),
    ] {
        let bad = text.replacen("[\"2\", [500000000, 700000000, -100000000]]", row, 1);
        assert_ne!(bad, text);
        let e = Assembly::from_text(&bad).unwrap_err();
        assert!(
            e.field.starts_with("parts[") && e.line.is_some(),
            "{row}: {e:?}"
        );
        assert!(e.message.contains(why), "{row}: {e:?}");
    }
}
