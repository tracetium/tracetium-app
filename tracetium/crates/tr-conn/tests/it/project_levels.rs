//! The Comparator and ECO Generation levels of a project file, by the numbers measured in RefEDA 26.10.1 (one line of
//! the dialog switched to Ignore Differences, the saved file read). The numbers stand here a second time on purpose.
use super::compare::{bcomp, board, comp, dcomp, design, in_sync, lines, Lib};
use tr_conn::classes::{ClassOrigin, DesignClass, DesignPair, DirectiveRule};
use tr_conn::compare::compare;
use tr_conn::sync::{self, Group, Placement, SyncOptions};
use tr_conn::Netlist;
use tr_model::sch::SchId;
use tr_model::BoardBuilder;

fn diff_off(n: u32) -> SyncOptions {
    SyncOptions::from_prjpcb(&format!("[Difference Levels]\r\nType{n}=0\r\n"))
}

fn eco_off(n: u32) -> SyncOptions {
    SyncOptions::from_prjpcb(&format!("[Modification Levels]\r\nType{n}=0\r\n"))
}

fn class(name: &str, members: &[&str]) -> DesignClass {
    DesignClass {
        name: name.into(),
        members: members.iter().map(|m| m.to_string()).collect(),
        origin: ClassOrigin::Sheet,
        sources: Vec::new(),
    }
}

fn pair(name: &str, positive: &str, negative: &str) -> DesignPair {
    DesignPair {
        name: name.into(),
        positive: positive.into(),
        negative: negative.into(),
        sources: Vec::new(),
    }
}

/// A design and a board that differ in every way Update PCB has a row for.
fn everything() -> (Netlist, BoardBuilder) {
    let mut d = design(vec![
        dcomp(
            1,
            "R1",
            "\\A1",
            "R0603",
            &[("1", Some("A")), ("2", Some("B"))],
        ),
        dcomp(
            2,
            "R2",
            "\\A2",
            "R0603",
            &[("1", Some("A")), ("2", Some("NEW"))],
        ),
        dcomp(
            3,
            "R3",
            "\\A3",
            "R0603",
            &[("1", Some("B")), ("2", Some("P2"))],
        ),
        dcomp(
            4,
            "R4",
            "\\A4",
            "R0603",
            &[("1", Some("A")), ("2", Some("ONLY"))],
        ),
        dcomp(
            5,
            "R5",
            "\\A5",
            "R0603",
            &[("1", Some("REN")), ("2", Some("N2"))],
        ),
        dcomp(
            6,
            "R6",
            "\\A6",
            "R0603",
            &[("1", Some("REN")), ("2", Some("P2"))],
        ),
    ]);
    d.components[0].parameters = vec![("Power".into(), "1W".into())];
    d.classes.component_classes = vec![class("CNEW", &["R1"]), class("CC", &["R1"])];
    d.classes.net_classes = vec![class("NNEW", &["A"]), class("NC", &["A"])];
    d.classes.diff_pairs = vec![pair("PNEW", "A", "B"), pair("PC", "P2", "N2")];
    d.classes.diff_pair_classes = vec![class("DNEW", &["PNEW"]), class("DC", &["PNEW"])];
    d.rooms = vec!["CC".into()];
    d.rules = vec![DirectiveRule {
        doc: "Sheet1.SchDoc".into(),
        directive: SchId(28),
        param: SchId(30),
        unique_id: "DUEYGSLA".into(),
        net: "A".into(),
        net_class: None,
        keys: [("RULEKIND", "Width"), ("NAME", "W1")]
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .to_vec(),
    }];
    let mut b = board();
    let r1 = bcomp(
        &mut b,
        "R1",
        "\\A1",
        "R0805",
        (5.0, 5.0),
        &[("1", Some("A")), ("2", Some("B"))],
    );
    b.component_mut(r1).unwrap().comment = "other".into();
    b.component_mut(r1).unwrap().user_parameters = Some(vec![("Power".into(), "2W".into())]);
    bcomp(
        &mut b,
        "R22",
        "\\A2",
        "R0603",
        (15.0, 5.0),
        &[("1", Some("A")), ("2", None)],
    );
    bcomp(
        &mut b,
        "R3",
        "\\A3",
        "R0603",
        (25.0, 5.0),
        &[("1", Some("A")), ("2", Some("P2"))],
    );
    bcomp(
        &mut b,
        "R5",
        "\\A5",
        "R0603",
        (5.0, 15.0),
        &[("1", Some("OLD")), ("2", Some("N2"))],
    );
    bcomp(
        &mut b,
        "R6",
        "\\A6",
        "R0603",
        (15.0, 15.0),
        &[("1", Some("OLD")), ("2", Some("P2"))],
    );
    bcomp(
        &mut b,
        "R9",
        "\\A9",
        "R0603",
        (25.0, 15.0),
        &[("1", Some("A")), ("2", Some("GONE"))],
    );
    let [a, bb, n2, gone] = ["A", "B", "N2", "GONE"].map(|n| b.net(n));
    b.add_component_class("CC", vec!["R3".into()], false);
    b.add_net_class("NC", vec![bb]);
    b.add_diff_pair("PC", a, n2);
    b.add_diff_pair("PX", a, gone);
    b.add_to_diff_pair_class("DC", "PC");
    (d, b)
}

/// Group of Update PCB rows, number in `[Modification Levels]`, number in `[Difference Levels]`.
const ROWS: [(Group, u32, u32); 26] = [
    (Group::AddComponents, 14, 2),
    (Group::RemoveComponents, 8, 2),
    (Group::ChangeDesignators, 11, 14),
    (Group::ChangeFootprints, 9, 15),
    (Group::ChangeComments, 10, 16),
    (Group::ChangeParameters, 40, 23),
    (Group::ChangeParameters, 90, 47),
    (Group::AddNets, 16, 3),
    (Group::RemoveNets, 7, 3),
    (Group::ChangeNetNames, 15, 18),
    (Group::AddPins, 17, 4),
    (Group::RemovePins, 2, 4),
    (Group::AddComponentClasses, 27, 5),
    (Group::AddNetClasses, 28, 6),
    (Group::AddComponentClassMembers, 31, 8),
    (Group::RemoveComponentClassMembers, 3, 8),
    (Group::AddNetClassMembers, 32, 9),
    (Group::RemoveNetClassMembers, 4, 9),
    (Group::AddDiffPairs, 29, 32),
    (Group::RemoveDiffPairs, 20, 32),
    (Group::ChangeDiffPairs, 24, 33),
    (Group::AddDiffPairClasses, 112, 63),
    (Group::AddDiffPairClassMembers, 115, 65),
    (Group::RemoveDiffPairClassMembers, 116, 65),
    (Group::AddRooms, 36, 12),
    (Group::AddRules, 42, 11),
];

fn groups(d: &Netlist, b: &BoardBuilder, o: &SyncOptions) -> Vec<Group> {
    let list = sync::diff(d, b.board(), o);
    list.groups().iter().map(|(g, _)| *g).collect()
}

#[test]
fn every_update_pcb_row_obeys_its_own_number_in_both_sections() {
    let (d, b) = everything();
    let all = groups(&d, &b, &SyncOptions::default());
    for (group, eco, diff) in ROWS {
        assert!(all.contains(&group), "the example has no row: {group:?}");
        assert!(
            !groups(&d, &b, &eco_off(eco)).contains(&group),
            "{group:?}, change {eco}"
        );
        assert!(
            !groups(&d, &b, &diff_off(diff)).contains(&group),
            "{group:?}, difference {diff}"
        );
    }
    // a number takes its own row away and no other one
    for n in 1..=171 {
        let own: Vec<Group> = ROWS.iter().filter(|r| r.1 == n).map(|r| r.0).collect();
        let left = groups(&d, &b, &eco_off(n));
        let gone: Vec<Group> = all.iter().filter(|g| !left.contains(g)).copied().collect();
        assert_eq!(gone, own, "change {n}");
    }
}

/// The mix-up of the old numbers: Different Comments (16) ignored took nothing away, Different Footprints (15) ignored hid the
/// comments and let the footprints through.
#[test]
fn ignored_comments_and_footprints_are_not_mixed_up() {
    let (d, b) = everything();
    let has = |o: &SyncOptions, t: &str| {
        let x = lines(&compare(&d, b.board(), o));
        x.iter().any(|l| l.starts_with(t))
    };
    let (comments, footprints) = (diff_off(16), diff_off(15));
    assert!(!has(&comments, "Different Comments") && has(&comments, "Different Footprints"));
    assert!(has(&footprints, "Different Comments") && !has(&footprints, "Different Footprints"));
}

/// Extra Components, Add Components and Remove Components ignored, measured: only the rows of the components go, the
/// pins of the part that stays leave their nets and the net of the part that does not come is made.
#[test]
fn an_ignored_component_takes_its_own_row_only() {
    let (d, b) = everything();
    let rows = |o: &SyncOptions| -> Vec<String> {
        let list = sync::diff(&d, b.board(), o);
        let text = |c: &sync::Change| format!("{} {}", c.kind.action(), c.kind.object());
        list.changes.iter().map(text).collect()
    };
    let all = rows(&SyncOptions::default());
    let (new, gone) = ("Add R4 (R0603)", "Remove R9");
    for (o, own) in [
        (diff_off(2), vec![new, gone]),
        (eco_off(14), vec![new]),
        (eco_off(8), vec![gone]),
    ] {
        let left = rows(&o);
        let out: Vec<&String> = all.iter().filter(|r| !left.contains(r)).collect();
        assert_eq!(out, own);
        for r in ["Remove R9-1 from A", "Add R4-1 to A", "Add ONLY"] {
            assert!(left.iter().any(|l| l == r), "{r}: {left:?}");
        }
        let mut list = sync::diff(&d, b.board(), &o);
        let mut after = b.clone();
        sync::execute(&mut list, &d, &mut after, &Lib, &Placement::default());
        let there = |des: &str| {
            after
                .board()
                .components()
                .iter()
                .any(|c| c.designator == des)
        };
        assert_eq!(there("R4"), !own.contains(&new));
        assert_eq!(there("R9"), own.contains(&gone));
        assert!(after.board().net_by_name("ONLY").is_some());
    }
}

/// A pair whose positive net changes needs the positive number only.
#[test]
fn a_changed_pair_asks_for_the_net_that_changes() {
    let (mut d, b) = everything();
    let changed = |d: &Netlist, o: SyncOptions| groups(d, &b, &o).contains(&Group::ChangeDiffPairs);
    assert!(!changed(&d, eco_off(24)) && changed(&d, eco_off(25)) && changed(&d, diff_off(34)));
    d.classes.diff_pairs[1] = pair("PC", "A", "P2");
    assert!(changed(&d, eco_off(24)) && !changed(&d, eco_off(25)) && !changed(&d, diff_off(34)));
}

/// Level 1 compares designators and footprints without regard to case, level 2 with it.
#[test]
fn case_counts_at_level_two_only() {
    let (d, mut b) = in_sync();
    let (r1, r2) = (comp(&b, "R1"), comp(&b, "R2"));
    b.component_mut(r1).unwrap().footprint = "r0603".into();
    b.component_mut(r2).unwrap().designator = "r2".into();
    let count = |o: &SyncOptions| {
        let (list, x) = (sync::diff(&d, b.board(), o), compare(&d, b.board(), o));
        (list.changes.len(), x.items.len())
    };
    assert_eq!(count(&SyncOptions::default()), (0, 0));
    let exact = |n: u32| SyncOptions::from_prjpcb(&format!("[Difference Levels]\r\nType{n}=2\r\n"));
    assert_eq!(count(&exact(14)), (1, 1));
    assert_eq!(count(&exact(15)), (1, 1));
}
