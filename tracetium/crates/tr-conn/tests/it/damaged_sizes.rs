//! Sheets of a damaged file whose sizes or places put a connection point outside the coordinate range (review of
//! QUEUE Q-303): compiling them must not overflow, and the netlist says what was left out.
use crate::classes::{harness_sheet, run, two_resistors, B, PRJ};
use tr_conn::Netlist;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::{mil, Point};

const HUGE: i64 = i64::MAX;

fn compiled(sheet: &Sheet) -> Netlist {
    run(&[("Main.SchDoc", sheet)], PRJ)
}

fn assert_said(nl: &Netlist, what: &str) {
    assert!(
        nl.classes
            .warnings
            .iter()
            .any(|w| w.contains(what) && w.contains("outside the coordinate range")),
        "{what}: {:?}",
        nl.classes.warnings
    );
}

fn scopes(nl: &Netlist) -> Vec<String> {
    nl.rules.iter().map(|r| r.scope()).collect()
}

/// A damaged connector elsewhere on the sheet is said; the rules of the healthy harness are the same as without it.
#[test]
fn a_damaged_harness_connector_beside_the_harness_changes_no_rule() {
    let healthy = scopes(&compiled(&harness_sheet(1)));
    assert_eq!(healthy.len(), 2);
    // (bracket side, key, value): every side adds or subtracts another pair of sizes
    for (side, key, value) in [
        (1, "XSize", HUGE),
        (0, "PrimaryConnectionPosition", HUGE),
        (0, "PrimaryConnectionPosition", -HUGE),
        (2, "PrimaryConnectionPosition", HUGE),
        (3, "PrimaryConnectionPosition", HUGE),
        (3, "YSize", HUGE),
    ] {
        let mut sh = harness_sheet(1);
        // both signs of the place, so that adding and subtracting leave the range
        for at in [mil(9000.0), -mil(9000.0)] {
            let mut c = B::obj(SchKind::Other(215), 0.0, 0.0);
            c.id = SchId(sh.additional.len() as u32);
            c.location = Point::new(at, at);
            c.props.set("HarnessConnectorSide", side.to_string());
            c.props.set(key, value.to_string());
            sh.additional.push(c);
        }
        let nl = compiled(&sh);
        assert_eq!(scopes(&nl), healthy, "side {side} {key}={value}");
        assert_said(&nl, "harness connector");
    }
}

/// The connector of the harness itself: no rule can be made, its board rules are not called extra.
#[test]
fn a_damaged_connector_of_the_harness_leaves_its_rule_out() {
    let mut sh = harness_sheet(1);
    sh.additional[0].props.set("XSize", HUGE.to_string());
    sh.additional[0].location.x = 1;
    let nl = compiled(&sh);
    assert!(nl.rules.is_empty());
    assert_eq!(nl.rules_left_out, ["ATDJUCGQ"]);
    assert_said(&nl, "1 harness connector");
}

#[test]
fn a_damaged_harness_entry_is_left_out_alone() {
    let mut sh = harness_sheet(1);
    // the first entry is on net E0
    sh.additional[1]
        .props
        .set("DistanceFromTop", (-HUGE).to_string());
    let nl = compiled(&sh);
    assert_eq!(scopes(&nl), ["InNet('E1')"]);
    assert_eq!(nl.rules_left_out, ["ATDJUCGQ"]);
    assert_said(&nl, "1 harness connector(s) or entries");
}

#[test]
fn a_pin_too_long_for_the_coordinate_range_connects_to_nothing() {
    for (orientation, length) in [(0, HUGE), (1, HUGE), (2, i64::MIN), (3, i64::MIN)] {
        let mut b = two_resistors();
        let pin = b.objs.iter_mut().find(|o| o.kind == SchKind::Pin);
        let pin = pin.expect("R1 has a pin");
        pin.location = Point::new(1, 1);
        pin.orientation = orientation;
        pin.pin_length = length;
        let nl = compiled(&b.sheet("Main.SchDoc"));
        assert_said(&nl, "pin 1 of R1");
        // R1-1 is off net VIN, the rest of the sheet is as drawn
        assert!(nl.net_of("R1", "1").is_none_or(|n| n.name != "VIN"));
        assert_eq!(nl.net_of("R2", "2").expect("R2-2").name, "OUT");
    }
}

#[test]
fn a_port_too_wide_for_the_coordinate_range_connects_at_its_location() {
    for style in [0, 4] {
        let mut b = two_resistors();
        let mut port = B::obj(SchKind::Port, 1800.0, 0.0);
        port.location.y = 0;
        port.name = "FAR".into();
        port.style = style;
        port.radius = HUGE;
        // the vertical one starts above the origin, so that its far end leaves the range too
        if style == 4 {
            b.line(SchKind::Wire, &[(1800.0, 0.0), (1800.0, 100.0)]);
            port.location.y = mil(100.0);
        }
        b.add(port);
        let nl = compiled(&b.sheet("Main.SchDoc"));
        assert_said(&nl, "port FAR");
        assert!(nl.net_of("R2", "2").is_some());
    }
}

#[test]
fn a_sheet_entry_outside_the_coordinate_range_is_left_out() {
    // the whole range, and what a reader holds a too large `DistanceFromTop` at (32 bits of 100 mil)
    let held = mil(100.0) * i64::from(i32::MAX);
    for (style, radius) in (0..4).flat_map(|s| [(s, HUGE), (s, held), (s, -held)]) {
        let mut b = two_resistors();
        let mut s = B::obj(SchKind::SheetSymbol, 5000.0, -5000.0);
        s.corner = Some(Point::mil(6000.0, -6000.0));
        let s = b.add(s);
        let mut e = B::obj(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = "IN".into();
        e.style = style;
        e.radius = radius;
        b.add(e);
        assert_said(&compiled(&b.sheet("Main.SchDoc")), "sheet entry IN");
    }
}

/// Wires from one end of the coordinate range to the other, and a bus range as wide.
#[test]
fn a_wire_across_the_whole_coordinate_range_and_a_huge_bus_range_do_not_overflow() {
    let mut b = two_resistors();
    for (from, to) in [
        (
            Point::new(i64::MIN, i64::MIN),
            Point::new(i64::MAX, i64::MAX),
        ),
        (Point::new(i64::MIN, 0), Point::new(i64::MAX, i64::MAX)),
    ] {
        let mut w = B::obj(SchKind::Wire, 0.0, 0.0);
        w.points = vec![from, to];
        b.add(w);
    }
    let nl = compiled(&b.sheet("Main.SchDoc"));
    assert_eq!(nl.net_of("R2", "2").expect("R2-2").name, "OUT");
    let range = format!("D[{}..{}]", i64::MIN, i64::MAX);
    assert_eq!(tr_conn::bus_elements(&range), None);
}

/// PR 200 r1-3: a named harness (no directive) whose first entry is damaged gives its class of the other entry and says
/// what was left out.
#[test]
fn a_damaged_entry_of_a_named_harness_is_said() {
    let mut sh = harness_sheet(1);
    for o in &mut sh.objects {
        if matches!(o.kind, SchKind::ParameterSet | SchKind::Parameter) {
            o.deleted = true;
        }
    }
    let mut label = B::obj(SchKind::NetLabel, 1200.0, 300.0);
    label.id = SchId(sh.objects.len() as u32);
    label.text = "HNAME".into();
    sh.objects.push(label);
    sh.additional[1]
        .props
        .set("DistanceFromTop", (-HUGE).to_string());
    let project = format!("{PRJ}[PrjClassGen]\r\nNetClassAutoNamedHarnessEnabled=1\r\n");
    let nl = run(&[("Main.SchDoc", &sh)], &project);
    let class = nl.classes.net_classes.iter().find(|c| c.name == "HNAME");
    assert_eq!(
        class.map(|c| c.members.clone()),
        Some(vec!["E1".to_string()])
    );
    assert_said(&nl, "1 harness connector(s) or entries");
}

/// PR 200 r1-3: a directive with only a ClassName on such a harness says the damaged entry too.
#[test]
fn a_damaged_entry_under_a_class_name_directive_is_said() {
    let mut sh = harness_sheet(1);
    for o in &mut sh.objects {
        if o.kind == SchKind::Parameter && o.name.trim().eq_ignore_ascii_case("Rule") {
            o.deleted = true;
        }
    }
    let set = sh.objects.iter().find(|o| o.kind == SchKind::ParameterSet);
    let owner = set.expect("the harness has a directive").id;
    let mut p = B::obj(SchKind::Parameter, 0.0, 0.0);
    p.id = SchId(sh.objects.len() as u32);
    p.owner = Some(owner);
    p.name = "ClassName".into();
    p.text = "HC".into();
    sh.objects.push(p);
    sh.additional[1]
        .props
        .set("DistanceFromTop", (-HUGE).to_string());
    let nl = compiled(&sh);
    assert!(nl.rules.is_empty());
    assert_said(&nl, "1 harness connector(s) or entries");
}
