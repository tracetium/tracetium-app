//! Differential test of rooms and directive rules in Show Differences and Update PCB (QUEUE Q-303): every expected
//! value here was measured in the reference tool – the text of its window, or the record read back from the board it
//! saved. The designs are synthetic; sheets and the nets and UniqueIDs no measured value names are our own.
//!
//! What was not measured is not asserted here: what the board side offers for a changed or removed rule (our choice is
//! in `directive_rules.rs`). Left out on purpose: with many equally named harness rules (seen at 7, not at 4) the
//! reference tool departs from the descending order in ways no rule explains; here the order stays plainly descending.
use crate::classes::{bus_sheet, harness_sheet, named_harness_sheet, run, PRJ};
use crate::directive_rules::{board, dcomp, design, differences, pairs, rule, update};
use std::collections::BTreeSet;
use tr_conn::classes::{ClassOrigin, DesignClass};
use tr_conn::sync::{diff, SyncOptions};
use tr_conn::Netlist;
use tr_model::sch::{SchId, Sheet};
use tr_model::BoardBuilder;

/// A compiled sheet whose parts have a footprint, so that the whole change order can be executed.
fn compiled(sheet: &Sheet) -> Netlist {
    let mut d = run(&[("Main.SchDoc", sheet)], PRJ);
    for c in &mut d.components {
        c.footprint = "R0805".into();
    }
    d
}

/// The groups of the Differences window: title with its count, schematic side filled, board side filled.
fn groups(d: &Netlist, b: &BoardBuilder) -> Vec<(String, bool, bool)> {
    let x = differences(d, b);
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for i in &x.items {
        let n = x.items.iter().filter(|o| o.ty == i.ty).count();
        let row = (
            format!("{}({n})", i.ty.title()),
            i.design.is_some(),
            i.board.is_some(),
        );
        if !out.contains(&row) {
            out.push(row);
        }
    }
    out
}

fn group(title: &str, schematic: bool, board: bool) -> (String, bool, bool) {
    (title.to_string(), schematic, board)
}

/// The group titles of the change order that brings `d` to `b`.
fn order_groups(d: &Netlist, b: &BoardBuilder) -> BTreeSet<&'static str> {
    diff(d, b.board(), &SyncOptions::default())
        .changes
        .iter()
        .map(|c| c.kind.group().title())
        .collect()
}

/// `design` on a board after one change order.
fn updated(d: &Netlist) -> BoardBuilder {
    let mut b = board();
    update(d, &mut b);
    b
}

/// (SCOPE1EXPRESSION, UNIQUEID) of a board rule.
fn scope_and_uid<'a>(b: &'a BoardBuilder, name: &str) -> (&'a str, &'a str) {
    let r = rule(b, name);
    (
        r.param("SCOPE1EXPRESSION").unwrap_or(""),
        r.param("UNIQUEID").unwrap_or(""),
    )
}

/// Two rules of one name in one directive on net D1.
fn twin_width() -> Netlist {
    let mut d = design();
    for (_, net) in d.components.iter_mut().flat_map(|c| &mut c.pins) {
        if net.is_some() {
            *net = Some("D1".into());
        }
    }
    let first = &mut d.rules[0];
    first.net = "D1".into();
    first.keys = pairs("RULEKIND=Width|NAME=TwinWidth|MAXLIMIT=20mil");
    let mut second = first.clone();
    second.param = SchId(31);
    second.unique_id = "TWINBBBB".into();
    d.rules.push(second);
    d
}

#[test]
fn measured_rule_and_room_missing_on_the_board() {
    let d = design();
    let mut b = updated(&Netlist {
        rules: Vec::new(),
        rooms: Vec::new(),
        ..d.clone()
    });
    assert_eq!(
        groups(&d, &b),
        [
            group("Extra Rules(1)", true, false),
            group("Extra Room Definitions(1)", true, false),
        ]
    );
    assert_eq!(
        order_groups(&d, &b),
        BTreeSet::from(["Add Rooms", "Add Rules"])
    );
    update(&d, &mut b);
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn measured_directive_removed_from_the_sheet() {
    let mut d = design();
    let b = updated(&d);
    d.rules.clear();
    assert_eq!(groups(&d, &b), [group("Extra Rules(1)", false, true)]);
}

#[test]
fn measured_room_generation_switched_off() {
    let mut d = design();
    let b = updated(&d);
    d.rooms.clear();
    assert_eq!(
        groups(&d, &b),
        [group("Extra Room Definitions(1)", false, true)]
    );
}

#[test]
fn measured_width_maximum_changed_from_25_to_30_mil() {
    let mut d = design();
    let b = updated(&d);
    let max = d.rules[0].keys.iter_mut().find(|k| k.0 == "MAXLIMIT");
    let max = max.expect("the design's rule has a maximum");
    assert_eq!(max.1, "25mil");
    max.1 = "30mil".into();
    assert_eq!(groups(&d, &b), [group("Changed Rule(1)", true, true)]);
}

#[test]
fn measured_directive_on_a_bus() {
    let d = compiled(&bus_sheet());
    let param_uid = "BUSRULEA";
    let before = order_groups(&d, &board());
    assert!(before.is_superset(&BTreeSet::from(["Add Net Classes", "Add Rules"])));
    let b = updated(&d);
    // ONE rule, under the UniqueID of the rule parameter
    let made: Vec<&str> = b
        .board()
        .rules()
        .iter()
        .filter(|r| r.param("DEFINEDBYLOGICALDOCUMENT") == Some("TRUE"))
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(made, ["W"]);
    assert_eq!(scope_and_uid(&b, "W"), ("InNetClass('D[0..1]')", param_uid));
    // the net class of the bus: members D0, D1 in this order
    let board = b.board();
    let class = board
        .net_classes()
        .iter()
        .find(|c| c.name == "D[0..1]")
        .expect("the change order adds the class of the bus");
    let members: Vec<&str> = class
        .nets
        .iter()
        .map(|n| board.net(*n).map_or("", |n| n.name.as_str()))
        .collect();
    assert_eq!(members, ["D0", "D1"]);
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn measured_directive_on_a_signal_harness() {
    let d = compiled(&harness_sheet(1));
    let b = updated(&d);
    let made: Vec<_> = b
        .board()
        .rules()
        .iter()
        .filter(|r| r.param("DEFINEDBYLOGICALDOCUMENT") == Some("TRUE"))
        .collect();
    // one rule per net; the parameter's UniqueID with the net behind it
    let nets: BTreeSet<(&str, &str)> = made.iter().map(|r| scope_and_uid(&b, &r.name)).collect();
    assert_eq!(
        nets,
        BTreeSet::from([
            ("InNet('E0')", "ATDJUCGQ-E0"),
            ("InNet('E1')", "ATDJUCGQ-E1"),
        ])
    );
    assert_eq!(made.len(), 2);
    // the entry E1 keeps the name, E0 gets the suffix
    assert_eq!(scope_and_uid(&b, "W").0, "InNet('E1')");
    assert_eq!(scope_and_uid(&b, "W_1").0, "InNet('E0')");
    assert_eq!(b.board().net_classes().iter().count(), 0);
    assert!(differences(&d, &b).is_empty());
}

/// The names of the ENTRIES order the rules of a harness, descending: digits by value, case ignored. Neither the names
/// of the nets nor the places of the entries count.
#[test]
fn measured_order_of_the_rules_of_a_harness() {
    let cases: [&[(&str, &str)]; 3] = [
        &[("N_NA", "EA"), ("N_NB", "EB"), ("N_NC", "EC")],
        &[("N_NA", "EB"), ("N_NB", "EC"), ("N_NC", "EA")],
        &[("N1", "E1"), ("N2", "E2"), ("N9", "E9"), ("N10", "E10")],
    ];
    // nets in the order W, W_1, W_2, W_3
    let expected: [&[&str]; 3] = [
        &["N_NC", "N_NB", "N_NA"],
        &["N_NB", "N_NA", "N_NC"],
        &["N10", "N9", "N2", "N1"],
    ];
    for (nets, want) in cases.into_iter().zip(expected) {
        for side in [1, 0] {
            let d = compiled(&named_harness_sheet(side, nets));
            let b = updated(&d);
            for (i, net) in want.iter().enumerate() {
                let name = match i {
                    0 => "W".to_string(),
                    n => format!("W_{n}"),
                };
                assert_eq!(scope_and_uid(&b, &name).0, format!("InNet('{net}')"));
                // the last added is first
                let priority = (want.len() - i).to_string();
                assert_eq!(rule(&b, &name).param("PRIORITY"), Some(priority.as_str()));
            }
            assert!(differences(&d, &b).is_empty());
        }
    }
    let mixed = compiled(&named_harness_sheet(
        1,
        &[("N1", "eb"), ("N2", "EA"), ("N3", "EC")],
    ));
    let nets: Vec<&str> = mixed.rules.iter().map(|r| r.net.as_str()).collect();
    assert_eq!(nets, ["N3", "N1", "N2"]);
}

#[test]
fn measured_two_rules_of_one_name_on_different_sheets() {
    let mut d = design();
    d.components
        .push(dcomp("R3", &[("1", Some("OTHER")), ("2", None)]));
    d.components
        .push(dcomp("R4", &[("1", Some("OTHER")), ("2", None)]));
    d.classes.component_classes[0]
        .members
        .extend(["R3".to_string(), "R4".to_string()]);
    let mut later = d.rules[0].clone();
    later.doc = "Sheet2.SchDoc".into();
    later.unique_id = "SECONDUI".into();
    later.net = "OTHER".into();
    d.rules.push(later);
    let b = updated(&d);
    assert_eq!(
        scope_and_uid(&b, "Schematic Width Constraint"),
        ("InNet('SIG')", "DUEYGSLA")
    );
    assert_eq!(
        scope_and_uid(&b, "Schematic Width Constraint_1"),
        ("InNet('OTHER')", "SECONDUI")
    );
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn measured_two_rules_of_one_name_in_one_directive_and_their_priorities() {
    let d = twin_width();
    let b = updated(&d);
    let of = |name: &str| (scope_and_uid(&b, name).0, rule(&b, name).param("PRIORITY"));
    // the last added is first, the board's default Width rule last
    assert_eq!(of("TwinWidth_1"), ("InNet('D1')", Some("1")));
    assert_eq!(of("TwinWidth"), ("InNet('D1')", Some("2")));
    assert_eq!(rule(&b, "Width").param("PRIORITY"), Some("3"));
    // "No Differences Detected" although the board has the suffix
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn measured_priority_of_a_second_room() {
    let mut d = design();
    let mut b = updated(&d);
    d.components.push(dcomp("R3", &[("1", None), ("2", None)]));
    d.classes.component_classes.push(DesignClass {
        name: "Second".into(),
        members: vec!["R3".into()],
        origin: ClassOrigin::Sheet,
        sources: Vec::new(),
    });
    d.rooms.push("Second".into());
    let groups = order_groups(&d, &b);
    assert!(groups.is_superset(&BTreeSet::from(["Add Rooms", "Add Component Classes"])));
    update(&d, &mut b);
    let priority = |name: &str| rule(&b, name).param("PRIORITY");
    assert_eq!(
        (priority("Second"), priority("Sheet1")),
        (Some("1"), Some("2"))
    );
    // rooms and Width rules are numbered apart
    assert_eq!(priority("Schematic Width Constraint"), Some("1"));
    assert_eq!(priority("Width"), Some("2"));
    assert!(differences(&d, &b).is_empty());
}
