//! Differences with decisions, the mixed change order, sheet rows and component links (QUEUE Q-050). Support-case
//! scenarios carry their number (KB-<n> of the local parity notes).
use std::collections::BTreeSet;
use tr_conn::compare::*;
use tr_conn::sync::{self, ChangeKind, Footprint, FootprintSource, Placement, Probe, SyncOptions};
use tr_conn::{CompiledComponent, Netlist, PartFacts, SheetFacts, SheetModel};
use tr_model::sch::SchId;
use tr_model::{
    mm, Board, BoardBuilder, ComponentId, ComponentKind, Layer, PadShape, PadShapeKind, Point,
    Side, SourceLink,
};

const DOC: &str = "Sheet1.SchDoc";

/// Design component number `n` (its sheet objects: part 10n, designator 10n+1, comment 10n+2, model 10n+3).
pub(super) fn dcomp(
    n: u32,
    des: &str,
    uid: &str,
    fp: &str,
    pins: &[(&str, Option<&str>)],
) -> CompiledComponent {
    CompiledComponent {
        designator: des.into(),
        source_designator: des.into(),
        uid_path: uid.into(),
        uid_paths: vec![uid.into()],
        comment: format!("c{des}"),
        footprint: fp.into(),
        footprint_library: "Lib.PcbLib".into(),
        lib_reference: "PART".into(),
        kind: ComponentKind::Standard,
        doc: DOC.into(),
        objects: vec![(DOC.into(), SchId(10 * n))],
        pins: pins
            .iter()
            .map(|(p, n)| (p.to_string(), n.map(String::from)))
            .collect(),
        back: SheetFacts {
            designators: vec![(DOC.into(), SchId(10 * n + 1))],
            designator_locked: false,
            comments: vec![(DOC.into(), SchId(10 * n + 2))],
            comment_raw: Some(format!("c{des}")),
            models: vec![SheetModel {
                doc: DOC.into(),
                part: SchId(10 * n),
                id: SchId(10 * n + 3),
                name: fp.into(),
                library: "Lib.PcbLib".into(),
                current: true,
            }],
            shared: false,
            parts: vec![PartFacts {
                doc: DOC.into(),
                id: SchId(10 * n),
                current: 1,
                pins: pins
                    .iter()
                    .enumerate()
                    .map(|(i, (p, _))| (format!("P{p}"), p.to_string(), SchId(1000 * n + i as u32)))
                    .collect(),
            }],
            params: Vec::new(),
        },
        ..Default::default()
    }
}

pub(super) fn design(c: Vec<CompiledComponent>) -> Netlist {
    Netlist {
        components: c,
        ..Default::default()
    }
}

fn shape() -> PadShape {
    PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(1.0),
        size_y: mm(1.0),
        offset: Point::ORIGIN,
    }
}

pub(super) fn bcomp(
    b: &mut BoardBuilder,
    des: &str,
    uid: &str,
    fp: &str,
    at: (f64, f64),
    pads: &[(&str, Option<&str>)],
) -> ComponentId {
    let pos = Point::new(mm(at.0), mm(at.1));
    let id = b.add_component(des, fp, pos, 0.0, Side::Top);
    {
        let c = b.component_mut(id).unwrap();
        c.comment = format!("c{des}");
        if !uid.is_empty() {
            c.source = Some(SourceLink {
                unique_id: uid.into(),
                ..Default::default()
            });
        }
    }
    for (i, (name, net)) in pads.iter().enumerate() {
        let n = net.map(|n| b.net(n));
        b.add_smd_pad(
            Some(id),
            name,
            Point::new(pos.x + mm(2.0) * i as i64, pos.y),
            Layer::Copper(0),
            shape(),
            n,
        );
    }
    for (role, text) in [
        (tr_model::TextRole::Designator, des.to_string()),
        (tr_model::TextRole::Comment, format!("c{des}")),
    ] {
        let t = b.add_text(Layer::Overlay(Side::Top), pos, mm(1.0), &text);
        let x = b.text_mut(t).unwrap();
        x.component = Some(id);
        x.role = role;
    }
    id
}

pub(super) fn board() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(tr_model::Rect::new(
        Point::ORIGIN,
        Point::new(mm(50.0), mm(40.0)),
    ));
    b
}

pub(super) struct Lib;
impl FootprintSource for Lib {
    fn find(&self, name: &str, library: &str) -> Result<Footprint, String> {
        let pads: &[&str] = match name {
            "R0603" | "R0805" => &["1", "2"],
            "SOT23" => &["1", "2", "3"],
            _ => return Err(format!("footprint {name} not found (searched: {library})")),
        };
        let mut b = Board::builder(2, mm(1.6));
        let id = b.add_component("", name, Point::ORIGIN, 0.0, Side::Top);
        for (i, p) in pads.iter().enumerate() {
            b.add_smd_pad(
                Some(id),
                p,
                Point::new(mm(2.0) * i as i64, 0),
                Layer::Copper(0),
                shape(),
                None,
            );
        }
        let nb = b.build();
        Footprint::from_board(&nb, id).ok_or_else(|| "bad footprint".into())
    }
}

const R1: &[(&str, Option<&str>)] = &[("1", Some("VIN")), ("2", Some("MID"))];
const R2: &[(&str, Option<&str>)] = &[("1", Some("MID")), ("2", Some("GND"))];

/// Two resistors in series, in sync.
pub(super) fn in_sync() -> (Netlist, BoardBuilder) {
    let d = design(vec![
        dcomp(1, "R1", "\\AAA", "R0603", R1),
        dcomp(2, "R2", "\\BBB", "R0603", R2),
    ]);
    let mut b = board();
    bcomp(&mut b, "R1", "\\AAA", "R0603", (5.0, 5.0), R1);
    bcomp(&mut b, "R2", "\\BBB", "R0603", (15.0, 5.0), R2);
    (d, b)
}

fn cmp(d: &Netlist, b: &BoardBuilder) -> Differences {
    compare(d, b.board(), &SyncOptions::default())
}

pub(super) fn lines(x: &Differences) -> Vec<String> {
    x.items
        .iter()
        .map(|d| {
            format!(
                "{}: {} | {}",
                d.ty.title(),
                d.design.as_deref().unwrap_or("-"),
                d.board.as_deref().unwrap_or("-")
            )
        })
        .collect()
}

pub(super) fn comp(b: &BoardBuilder, des: &str) -> ComponentId {
    b.board()
        .components()
        .iter()
        .find(|c| c.designator == des)
        .unwrap()
        .id
}

/// Apply the sheet edits of the executed rows to the design the way the editor's objects would compile next time.
fn apply_to_design(d: &mut Netlist, rows: &[SchRow]) {
    for r in rows {
        if !matches!(r.check, Some(Ok(()))) {
            continue;
        }
        let edits = design_edits(r, d);
        let c = &mut d.components[r.change.component];
        for e in edits {
            match (r.change.kind, e.key) {
                (SheetProp::Designator, "Text") => {
                    c.designator = e.value.clone().unwrap();
                    c.source_designator = e.value.unwrap();
                }
                (SheetProp::Comment, "Text") => {
                    c.comment = e.value.clone().unwrap();
                    c.back.comment_raw = e.value;
                }
                (SheetProp::Footprint, "ModelName") => {
                    c.footprint = e.value.clone().unwrap();
                    c.back
                        .models
                        .iter_mut()
                        .find(|m| m.id == e.id)
                        .unwrap()
                        .name = e.value.unwrap();
                }
                (SheetProp::Footprint, "ModelDatafileEntity0") => {
                    c.footprint_library = e.value.unwrap();
                }
                (SheetProp::Footprint, "IsCurrent") => {
                    let m = c.back.models.iter_mut().find(|m| m.id == e.id).unwrap();
                    m.current = e.value.is_some();
                    if m.current {
                        c.footprint = m.name.clone();
                    }
                }
                x => panic!("unexpected edit {x:?}"),
            }
        }
    }
}

#[test]
fn kb_0063_in_sync_has_no_differences_and_one_lost_pad_net_is_one_pin_difference() {
    let (d, mut b) = in_sync();
    let x = cmp(&d, &b);
    assert!(x.is_empty(), "{:?}", lines(&x));
    assert_eq!(x.compared, (2, 3));
    assert!(order(&x).is_empty());
    // one pad of the board loses its net
    let pad = b
        .board()
        .pads_of(comp(&b, "R2"))
        .find(|p| p.name == "2")
        .unwrap()
        .id;
    b.pad_mut(pad).unwrap().net = None;
    let x = cmp(&d, &b);
    assert_eq!(lines(&x), ["Extra Pins In Nets: R2-2 on GND | -"]);
    let p = &x.items[0];
    assert!(p.to_design.is_none());
    assert!(x.can(p.id, Decision::UpdateDesign).is_err());
    assert_eq!(p.probe_board, Some(Probe::BoardComponent(comp(&b, "R2"))));
    assert_eq!(
        p.probe_design,
        Some(Probe::Sheet(DOC.into(), vec![SchId(20)]))
    );
}

#[test]
fn a_pad_that_changes_net_is_one_difference_and_dependants_are_folded() {
    // R2-1 is on VIN on the board (design: MID); R3 is new in the design on a new net; the board has a net of its
    // own (OLD) on a component the design does not know (R9)
    let d = design(vec![
        dcomp(1, "R1", "\\AAA", "R0603", R1),
        dcomp(2, "R2", "\\BBB", "R0603", R2),
        dcomp(
            3,
            "R3",
            "\\CCC",
            "R0805",
            &[("1", Some("NEW")), ("2", Some("GND"))],
        ),
        dcomp(
            4,
            "R4",
            "\\DDD",
            "R0603",
            &[("1", Some("NEW")), ("2", Some("GND"))],
        ),
    ]);
    let mut b = board();
    bcomp(&mut b, "R1", "\\AAA", "R0603", (5.0, 5.0), R1);
    bcomp(
        &mut b,
        "R2",
        "\\BBB",
        "R0603",
        (15.0, 5.0),
        &[("1", Some("VIN")), ("2", Some("GND"))],
    );
    bcomp(
        &mut b,
        "R4",
        "\\DDD",
        "R0603",
        (25.0, 5.0),
        &[("1", None), ("2", Some("GND"))],
    );
    bcomp(
        &mut b,
        "R9",
        "\\ZZZ",
        "R0603",
        (35.0, 5.0),
        &[("1", Some("OLD")), ("2", Some("OLD"))],
    );
    let x = cmp(&d, &b);
    assert_eq!(
        lines(&x),
        [
            "Extra Components: R3 (R0805) | -",
            "Extra Components: - | R9 (R0603)",
            "Extra Nets: NEW | -",
            "Extra Nets: - | OLD",
            "Extra Pins In Nets: R2-1 on MID | R2-1 on VIN",
        ]
    );
    // every forward row belongs to exactly one difference
    let mut owned: Vec<u32> = x.items.iter().flat_map(|d| d.to_board.clone()).collect();
    owned.sort();
    let all: Vec<u32> = x.forward.changes.iter().map(|c| c.id).collect();
    assert_eq!(owned, all);
    // the pins of the added component, of the removed component and the lone pin of the added net are children
    assert_eq!(x.items[0].children, ["R3-1 to NEW", "R3-2 to GND"]);
    assert_eq!(x.items[1].children, ["R9-1 from OLD", "R9-2 from OLD"]);
    assert_eq!(x.items[2].children, ["R4-1"]);
    assert!(x.items[3].children.is_empty());
    // the pin difference holds the remove + the add row
    let kinds: Vec<bool> = x.items[4]
        .to_board
        .iter()
        .map(|r| {
            matches!(
                x.forward.get(*r).unwrap().kind,
                ChangeKind::RemovePinFromNet { .. }
            )
        })
        .collect();
    assert_eq!(kinds, [true, false]);
    // the mass-removal guard of the forward list does not pre-decide anything here
    assert!(x.forward.changes.iter().all(|c| c.enabled));
    assert!(x.items.iter().all(|d| d.decision == Decision::NoChange));
}

/// R1 differs in footprint, designator (board: R7) and comment; R2 only by its link.
fn three_ways() -> (Netlist, BoardBuilder) {
    let d = design(vec![
        dcomp(1, "R1", "\\AAA", "R0603", R1),
        dcomp(2, "R2", "\\BBB", "R0603", R2),
    ]);
    let mut b = board();
    let r1 = bcomp(&mut b, "R7", "\\AAA", "R0805", (5.0, 5.0), R1);
    {
        let c = b.component_mut(r1).unwrap();
        c.comment = "10k".into();
        c.library = "Board.PcbLib".into();
    }
    bcomp(&mut b, "R2", "\\OTHER\\BBB", "R0603", (15.0, 5.0), R2);
    (d, b)
}

#[test]
fn only_footprint_designator_and_comment_can_go_to_the_schematic() {
    let (d, b) = three_ways();
    let x = cmp(&d, &b);
    assert_eq!(
        lines(&x),
        [
            "Different Footprints: R1: R0603 | R1: R0805",
            "Different Designators: R1 | R7",
            "Different Comments: R1: cR1 | R1: 10k",
            "Changed Component Links: R2 | R2",
        ]
    );
    let back: Vec<Option<String>> = x
        .items
        .iter()
        .map(|d| d.to_design.as_ref().map(|s| s.object()))
        .collect();
    assert_eq!(
        back,
        [
            Some("R1: R0603 -> R0805".to_string()),
            Some("R1 -> R7".to_string()),
            Some("R1: cR1 -> 10k".to_string()),
            None
        ]
    );
    assert_eq!(
        x.items[0].to_design.as_ref().unwrap().library,
        "Board.PcbLib"
    );
    assert_eq!(
        x.can(4, Decision::UpdateDesign),
        Err("the link is stored on the board only".into())
    );
    assert!(x.can(4, Decision::UpdateBoard).is_ok());
    // groups with counts
    let g: Vec<(&str, usize)> = x
        .groups()
        .iter()
        .map(|(t, v)| (t.title(), v.len()))
        .collect();
    assert_eq!(
        g,
        [
            ("Different Footprints", 1),
            ("Different Designators", 1),
            ("Different Comments", 1),
            ("Changed Component Links", 1)
        ]
    );
    // the change-order columns follow the decision
    let mut x = x;
    assert_eq!(x.action(1), ("No Action", String::new(), None));
    assert!(x.set(1, Decision::UpdateDesign));
    assert_eq!(
        x.action(1),
        ("Modify", "R1: R0603 -> R0805".to_string(), Some(false))
    );
    assert!(x.set(1, Decision::UpdateBoard));
    assert_eq!(
        x.action(1),
        ("Modify", "R1: R0805 -> R0603".to_string(), Some(true))
    );
}

#[test]
fn a_part_of_a_repeated_sheet_cannot_be_changed_from_the_board() {
    let (mut d, b) = three_ways();
    d.components[0].back.shared = true;
    // Q-104: without "Push Component Designator Changes to Annotation File" nothing goes back
    let mut opts = SyncOptions::default();
    opts.project.push_to_annotation = false;
    let x = compare(&d, b.board(), &opts);
    for id in 1..=3 {
        let e = x.can(id, Decision::UpdateDesign).unwrap_err();
        assert!(e.contains("annotation file"), "{e}");
    }
    // bulk commands skip what cannot be done and say how many
    let mut x = x;
    let ids: Vec<u32> = x.items.iter().map(|d| d.id).collect();
    assert_eq!(x.set_many(&ids, Decision::UpdateDesign), 4);
    assert_eq!(x.counts(), (0, 0, 4));
    assert_eq!(x.set_many(&ids, Decision::UpdateBoard), 0);
    assert_eq!(x.counts(), (4, 0, 0));
    // reverse: nothing can go back here – all fall back to No Change
    assert_eq!(x.reverse(&ids), 4);
    assert_eq!(x.counts(), (0, 0, 4));
}

#[test]
fn decisions_make_one_mixed_order_and_both_sides_end_in_sync() {
    // acceptance 4: a comment taken to the board and a footprint taken to the schematic from the SAME order
    let (mut d, mut b) = three_ways();
    let mut x = cmp(&d, &b);
    assert!(x.set(1, Decision::UpdateDesign)); // footprint → schematic
    assert!(x.set(2, Decision::UpdateDesign)); // designator → schematic
    assert!(x.set(3, Decision::UpdateBoard)); // comment → board
    assert_eq!(x.counts(), (1, 2, 1));
    let mut o = order(&x);
    let rows: Vec<String> = o
        .board
        .changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect();
    assert_eq!(rows, ["Change Component Comments: R1: 10k -> cR1"]);
    let sheet: Vec<String> = o
        .sheet
        .iter()
        .map(|r| format!("{} {}: {}", r.id, r.change.kind.title(), r.change.object()))
        .collect();
    let n = x.forward.changes.len() as u32;
    assert_eq!(
        sheet,
        [
            format!("{} Change Component Footprints: R1: R0603 -> R0805", n + 1),
            format!("{} Change Component Designators: R1 -> R7", n + 2),
        ]
    );
    assert_eq!(o.sheet_groups().len(), 2);
    // execute: the board rows through the Q-044 engine, the sheet rows as edits
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert!(o.sheet.iter().all(|r| r.check == Some(Ok(()))));
    let edits: Vec<(u32, &str, Option<String>)> = o
        .sheet
        .iter()
        .flat_map(|r| design_edits(r, &d))
        .map(|e| (e.id.0, e.key, e.value))
        .collect();
    assert_eq!(
        edits,
        [
            (13, "ModelName", Some("R0805".into())),
            (13, "ModelDatafileEntity0", Some("Board.PcbLib".into())),
            (11, "Text", Some("R7".into())),
        ]
    );
    let done = sync::execute(&mut o.board, &d, &mut b, &Lib, &Placement::default());
    assert_eq!(done, 1);
    assert_eq!(b.board().component(comp(&b, "R7")).unwrap().comment, "cR1");
    apply_to_design(&mut d, &o.sheet);
    // what is left: only the difference nobody decided (the link of R2)
    let again = cmp(&d, &b);
    assert_eq!(lines(&again), ["Changed Component Links: R2 | R2"]);
}

#[test]
fn a_difference_that_needs_one_left_out_falls_back_to_no_change() {
    // R3 is new and sits on a new net: the component needs the net
    let d = design(vec![
        dcomp(1, "R1", "\\AAA", "R0603", R1),
        dcomp(2, "R2", "\\BBB", "R0603", R2),
        dcomp(
            3,
            "R3",
            "\\CCC",
            "R0805",
            &[("1", Some("NEW")), ("2", Some("GND"))],
        ),
        dcomp(
            4,
            "R4",
            "\\DDD",
            "R0805",
            &[("1", Some("NEW")), ("2", Some("GND"))],
        ),
    ]);
    let mut b = board();
    bcomp(&mut b, "R1", "\\AAA", "R0603", (5.0, 5.0), R1);
    bcomp(&mut b, "R2", "\\BBB", "R0603", (15.0, 5.0), R2);
    let mut x = cmp(&d, &b);
    assert_eq!(
        lines(&x),
        [
            "Extra Components: R3 (R0805) | -",
            "Extra Components: R4 (R0805) | -",
            "Extra Nets: NEW | -",
        ]
    );
    assert!(x.set(1, Decision::UpdateBoard));
    assert_eq!(x.needs(1), Some(3));
    assert_eq!(x.effective(1), Decision::NoChange);
    assert_eq!(x.action(1).0, "No Action");
    assert!(order(&x).is_empty());
    assert!(x.set(3, Decision::UpdateBoard));
    assert_eq!(x.needs(1), None);
    let mut o = order(&x);
    // R4 was not decided: none of its rows is in the order
    assert!(o
        .board
        .changes
        .iter()
        .all(|c| !c.kind.object().starts_with("R4")));
    let n = sync::execute(&mut o.board, &d, &mut b, &Lib, &Placement::default());
    assert_eq!(n, o.board.changes.len());
    assert_eq!(n, 4, "add R3, add NEW, two pins");
    let again = cmp(&d, &b);
    assert_eq!(
        lines(&again),
        ["Extra Components: R4 (R0805) | -"],
        "the pins of R4 are its own; NEW exists now"
    );
}

#[test]
fn sheet_rows_are_checked_on_the_design_as_it_will_be() {
    // board: R1 and R2 swapped their designators
    let d = design(vec![
        dcomp(1, "R1", "\\AAA", "R0603", R1),
        dcomp(2, "R2", "\\BBB", "R0603", R2),
        dcomp(3, "R3", "\\CCC", "R0603", R2),
    ]);
    let mut b = board();
    bcomp(&mut b, "R2", "\\AAA", "R0603", (5.0, 5.0), R1);
    bcomp(&mut b, "R1", "\\BBB", "R0603", (15.0, 5.0), R2);
    bcomp(&mut b, "R3", "\\CCC", "R0603", (25.0, 5.0), R2);
    // (the board comments follow the board designators: cR2 on the component linked to R1 …)
    let mut x = cmp(&d, &b);
    let des: Vec<u32> = x
        .items
        .iter()
        .filter(|d| d.ty == DiffType::DifferentDesignator)
        .map(|d| d.id)
        .collect();
    assert_eq!(des.len(), 2);
    assert_eq!(x.set_many(&des, Decision::UpdateDesign), 0);
    let mut o = order(&x);
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert!(
        o.sheet.iter().all(|r| r.check == Some(Ok(()))),
        "a swap passes: {:?}",
        o.sheet
    );
    // only one of the two: the new designator is still held by the other component
    o.sheet[1].enabled = false;
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(
        o.sheet[0].check,
        Some(Err(
            "designator R2 is used by another component of the design".into()
        ))
    );
    assert_eq!(o.sheet[1].check, None);
    o.sheet[1].enabled = true;
    // a locked designator
    let mut d2 = d.clone();
    d2.components[0].back.designator_locked = true;
    validate_design(&mut o.sheet, &d2, &BTreeSet::new());
    assert_eq!(
        o.sheet[0].check,
        Some(Err("the designator of R1 is locked".into()))
    );
    // a read-only sheet
    let ro: BTreeSet<String> = [DOC.to_string()].into();
    validate_design(&mut o.sheet, &d, &ro);
    assert_eq!(
        o.sheet[0].check,
        Some(Err("Sheet1.SchDoc is read-only".into()))
    );
}

#[test]
fn kb_0371_comment_and_footprint_rows_say_why_they_cannot_be_done() {
    let (mut d, mut b) = in_sync();
    for des in ["R1", "R2"] {
        let c = comp(&b, des);
        let cm = b.component_mut(c).unwrap();
        cm.footprint = "R0805".into();
        cm.comment = "4k7".into();
    }
    // R2 has no footprint model at all – the design names no footprint for it, so the schematic → PCB list has no
    // footprint row; the difference is still found (KB-0371 a) – and its comment shows another parameter
    d.components[1].footprint = String::new();
    d.components[1].back.models.clear();
    d.components[1].back.comment_raw = Some("=Value".into());
    let mut x = cmp(&d, &b);
    assert_eq!(
        lines(&x)[..2],
        [
            "Different Footprints: R1: R0603 | R1: R0805",
            "Different Footprints: R2: (no footprint model) | R2: R0805"
        ]
    );
    let e = x.can(2, Decision::UpdateBoard).unwrap_err();
    assert!(e.contains("no footprint model"), "{e}");
    assert_eq!(
        sync::diff(&d, b.board(), &SyncOptions::default())
            .changes
            .len(),
        3
    );
    let ids: Vec<u32> = x.items.iter().map(|d| d.id).collect();
    assert_eq!(x.set_many(&ids, Decision::UpdateDesign), 0);
    let mut o = order(&x);
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    let res: Vec<String> = o
        .sheet
        .iter()
        .map(|r| {
            format!(
                "{}: {}",
                r.change.object(),
                match &r.check {
                    Some(Ok(())) => "ok".to_string(),
                    Some(Err(e)) => e.clone(),
                    None => "-".into(),
                }
            )
        })
        .collect();
    assert_eq!(
        res,
        [
            "R1: R0603 -> R0805: ok",
            // Q-104 (KB-0371): the model is added
            "R2: add R0805: ok",
            "R1: cR1 -> 4k7: ok",
            "R2: cR2 -> 4k7: comment shows =Value; change that parameter",
        ]
    );
    // a part without a Comment record
    d.components[1].back.comment_raw = None;
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(
        o.sheet[3].check,
        Some(Err("R2 has no Comment parameter".into()))
    );
}

#[test]
fn a_footprint_the_part_already_has_as_another_model_becomes_the_current_one() {
    let (mut d, mut b) = in_sync();
    let c = comp(&b, "R1");
    b.component_mut(c).unwrap().footprint = "R0805".into();
    d.components[0].back.models.push(SheetModel {
        doc: DOC.into(),
        part: SchId(10),
        id: SchId(14),
        name: "R0805".into(),
        library: "Lib.PcbLib".into(),
        current: false,
    });
    let mut x = cmp(&d, &b);
    assert!(x.set(1, Decision::UpdateDesign));
    let mut o = order(&x);
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    let edits: Vec<(u32, &str, Option<String>)> = design_edits(&o.sheet[0], &d)
        .into_iter()
        .map(|e| (e.id.0, e.key, e.value))
        .collect();
    assert_eq!(
        edits,
        [(13, "IsCurrent", None), (14, "IsCurrent", Some("T".into()))]
    );
    apply_to_design(&mut d, &o.sheet);
    assert!(cmp(&d, &b).is_empty());
}

/// A board made without links (imported, pasted, hand-placed): the same two resistors + a logo.
fn unlinked() -> (Netlist, BoardBuilder) {
    let (d, _) = in_sync();
    let mut b = board();
    bcomp(&mut b, "R1", "", "R0603", (5.0, 5.0), R1);
    bcomp(&mut b, "R2", "", "R0603", (15.0, 5.0), R2);
    bcomp(&mut b, "LOGO", "", "LOGO", (25.0, 25.0), &[]);
    (d, b)
}

#[test]
fn kb_0334_kb_0384_kb_0061_unlinked_board_pairs_by_designator_and_then_has_no_component_differences(
) {
    let (d, mut b) = unlinked();
    let mut st = link_state(&d, b.board());
    assert!(st.matched.is_empty());
    assert_eq!(st.unmatched_design, [0, 1]);
    assert_eq!(st.unmatched_board, [comp(&b, "R1"), comp(&b, "R2")]);
    // KB-0013: art without pads is listed apart and cannot be picked
    assert_eq!(st.not_linkable, [comp(&b, "LOGO")]);
    assert!(!st.pair(&d, b.board(), 0, comp(&b, "LOGO")));
    assert_eq!(st.add_pairs(&d, b.board(), MatchBy::default()), (2, 0));
    assert!(st.unmatched_design.is_empty() && st.unmatched_board.is_empty());
    assert!(st.pending(&d, b.board(), 0, comp(&b, "R1")));
    let e = link_edits(&st, &d, b.board());
    assert_eq!(
        e.modified,
        [
            (comp(&b, "R1"), "R1".to_string(), "\\AAA".to_string()),
            (comp(&b, "R2"), "R2".to_string(), "\\BBB".to_string())
        ]
    );
    assert!(e.removed.is_empty());
    apply_link_edits(&mut b, &e);
    assert!(cmp(&d, &b).is_empty(), "{:?}", lines(&cmp(&d, &b)));
    let st = link_state(&d, b.board());
    assert_eq!(st.matched.len(), 2);
    assert!(link_edits(&st, &d, b.board()).is_empty());
    assert!(!st.pending(&d, b.board(), 0, comp(&b, "R1")));
}

#[test]
fn kb_0078_pasted_block_with_other_designators_is_paired_by_hand_or_by_footprint_and_comment() {
    // the pasted copy came with designators of its own and no links
    let (d, _) = in_sync();
    let mut b = board();
    let a = bcomp(&mut b, "R101", "", "R0603", (5.0, 5.0), R1);
    let c = bcomp(&mut b, "R102", "", "R0603", (15.0, 5.0), R2);
    b.component_mut(a).unwrap().comment = "CR1".into();
    b.component_mut(c).unwrap().comment = " cR2 ".into();
    let mut st = link_state(&d, b.board());
    assert_eq!(st.add_pairs(&d, b.board(), MatchBy::default()), (0, 0));
    // footprint alone fits both ways: ambiguous, nothing is paired
    let by_fp = MatchBy {
        designator: false,
        comment: false,
        footprint: true,
    };
    assert_eq!(st.add_pairs(&d, b.board(), by_fp), (0, 4));
    // comment + footprint is unique (the comment compares without case and blanks around it)
    let by = MatchBy {
        designator: false,
        comment: true,
        footprint: true,
    };
    assert_eq!(st.add_pairs(&d, b.board(), by), (2, 0));
    assert_eq!(st.matched, [(0, a), (1, c)]);
    // by hand: take one apart and match it again
    assert!(st.unpair(&d, b.board(), 1));
    assert_eq!(
        (st.unmatched_design.clone(), st.unmatched_board.clone()),
        (vec![1], vec![c])
    );
    assert!(st.pair(&d, b.board(), 1, c));
    let e = link_edits(&st, &d, b.board());
    assert_eq!(e.modified.len(), 2);
    apply_link_edits(&mut b, &e);
    // the links hold; what is left are the designators – no component is added or removed
    let x = cmp(&d, &b);
    assert!(
        x.items
            .iter()
            .all(|d| d.ty == DiffType::DifferentDesignator),
        "{:?}",
        lines(&x)
    );
    // nothing ticked pairs nothing
    let none = MatchBy {
        designator: false,
        comment: false,
        footprint: false,
    };
    st.unpair_all(&d, b.board());
    assert_eq!(st.add_pairs(&d, b.board(), none), (0, 0));
}

#[test]
fn kb_0354_one_broken_link_is_one_unmatched_pair_and_unmatching_removes_a_link() {
    let (d, mut b) = in_sync();
    let r2 = comp(&b, "R2");
    b.component_mut(r2)
        .unwrap()
        .source
        .as_mut()
        .unwrap()
        .unique_id = "\\GONE".into();
    let mut st = link_state(&d, b.board());
    assert_eq!(st.matched, [(0, comp(&b, "R1"))]);
    assert_eq!(
        (st.unmatched_design.clone(), st.unmatched_board.clone()),
        (vec![1], vec![r2])
    );
    // left alone, Perform Update would take the unknown link away
    assert_eq!(
        link_edits(&st, &d, b.board()).removed,
        [(r2, "R2".to_string())]
    );
    assert_eq!(st.add_pairs(&d, b.board(), MatchBy::default()), (1, 0));
    let e = link_edits(&st, &d, b.board());
    assert_eq!(e.modified, [(r2, "R2".to_string(), "\\BBB".to_string())]);
    assert!(e.removed.is_empty());
    apply_link_edits(&mut b, &e);
    assert!(cmp(&d, &b).is_empty());
    // unmatch R1 and update: its link is removed, the component stays
    let mut st = link_state(&d, b.board());
    assert!(st.unpair(&d, b.board(), 0));
    let e = link_edits(&st, &d, b.board());
    assert_eq!(e.removed, [(comp(&b, "R1"), "R1".to_string())]);
    apply_link_edits(&mut b, &e);
    let r1 = b.board().component(comp(&b, "R1")).unwrap().clone();
    assert_eq!(r1.source.unwrap().unique_id, "");
    let st = link_state(&d, b.board());
    assert_eq!(st.unmatched_board, [comp(&b, "R1")]);
}

#[test]
fn kb_0307_board_only_classes_are_not_reported() {
    let (d, mut b) = in_sync();
    let (vin, mid) = (b.net("VIN"), b.net("MID"));
    b.add_net_class("Power", vec![vin]);
    b.add_diff_pair("P", vin, mid);
    b.add_component_class("Passives", vec!["R1".into(), "R2".into()], false);
    assert!(cmp(&d, &b).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------
// QUEUE Q-104
// ---------------------------------------------------------------------------------------------------------------

const PRJ_LEVELS: &str = "[Design]\r\nPinSwapBy_Netlabel=1\r\nPinSwapBy_Pin=1\r\nPushECOToAnnotationFile=1\r\n\r\n[Modification Levels]\r\nType1=1\r\nType9=0\r\n\r\n[Difference Levels]\r\nType1=1\r\nType16=0\r\n\r\n[Comparison Options]\r\nComparisonOptions0=Kind=Net|MinPercent=75|MinMatch=3|ShowMatch=-1|UseName=0|InclAllRules=0\r\n";

const CORPUS_NET: &str = "[Comparison Options]\r\nComparisonOptions0=Kind=Net|MinPercent=75|MinMatch=3|ShowMatch=0|UseName=-1|InclAllRules=0\r\n";

#[test]
fn project_options_are_read_from_the_file() {
    let o = SyncOptions::from_prjpcb(PRJ_LEVELS);
    assert_eq!(o.project.levels.diff_level(16), 0);
    assert_eq!(o.project.levels.diff_level(15), 1);
    assert!(!o.project.levels.eco_on(9));
    // a modification type whose comparison is ignored is not generated either
    assert!(!o.project.levels.eco_on(10));
    assert!((o.net_match - 0.75).abs() < 1e-9);
    assert_eq!(o.min_members, 3);
    assert!(!o.use_name && o.show_net_match());
    let d = SyncOptions::from_prjpcb("[Design]\r\n");
    assert!(d.use_name && d.min_members == 1 && !d.show_net_match());
    assert!(d.project.pin_swap_by_pin && d.project.push_to_annotation);
}

#[test]
fn comparator_hides_and_eco_generation_greys() {
    let (d, b) = three_ways();
    let o = SyncOptions::from_prjpcb(PRJ_LEVELS);
    let x = compare(&d, b.board(), &o);
    let l = lines(&x);
    assert!(
        l.iter().all(|s| !s.starts_with("Different Comments")),
        "{l:?}"
    );
    let fp = x
        .items
        .iter()
        .find(|d| d.ty == DiffType::DifferentFootprint)
        .unwrap();
    assert!(fp.to_board.is_empty());
    let e = x.can(fp.id, Decision::UpdateBoard).unwrap_err();
    assert!(
        e.contains("ECO Generation ignores Change Component Footprints"),
        "{e}"
    );
    // the modification type is the same in both directions: the schematic cannot take it either
    let e = x.can(fp.id, Decision::UpdateDesign).unwrap_err();
    assert!(
        e.contains("ECO Generation ignores Change Component Footprints"),
        "{e}"
    );
    let des = x
        .items
        .iter()
        .find(|d| d.ty == DiffType::DifferentDesignator)
        .unwrap();
    assert!(x.can(des.id, Decision::UpdateDesign).is_ok());
    // Update PCB Document: no footprint row, no comment row
    let list = sync::diff(&d, b.board(), &o);
    assert!(list.changes.iter().all(|c| !matches!(
        c.kind,
        ChangeKind::ChangeFootprint { .. } | ChangeKind::ChangeComment { .. }
    )));
    assert!(list
        .changes
        .iter()
        .any(|c| matches!(c.kind, ChangeKind::ChangeDesignator { .. })));
}

#[test]
fn a_comment_compared_case_sensitive_only_at_level_two() {
    let (d, mut b) = in_sync();
    let c = comp(&b, "R1");
    b.component_mut(c).unwrap().comment = "CR1".into();
    assert!(cmp(&d, &b).is_empty());
    let o = SyncOptions::from_prjpcb("[Difference Levels]\r\nType16=2\r\n");
    let x = compare(&d, b.board(), &o);
    assert_eq!(lines(&x), ["Different Comments: R1: cR1 | R1: CR1"]);
}

#[test]
fn nets_matched_by_hand_are_renamed_instead_of_added_and_removed() {
    // design net MID becomes NEW and is re-wired; the board keeps MID: with name matching off and 3 members needed,
    // nothing pairs them – the user pairs NEW with MID
    let d = design(vec![
        dcomp(
            1,
            "R1",
            "\\AAA",
            "R0603",
            &[("1", Some("VIN")), ("2", Some("NEW"))],
        ),
        dcomp(
            2,
            "R2",
            "\\BBB",
            "R0603",
            &[("1", Some("NEW")), ("2", Some("GND"))],
        ),
    ]);
    let (_, b) = in_sync();
    let mut o = SyncOptions::from_prjpcb(PRJ_LEVELS);
    o.project.levels = Default::default();
    let list = sync::diff(&d, b.board(), &o);
    assert!(list
        .changes
        .iter()
        .any(|c| matches!(&c.kind, ChangeKind::AddNet { name } if name == "NEW")));
    o.net_pairs = vec![("NEW".into(), "MID".into())];
    let list = sync::diff(&d, b.board(), &o);
    let names: Vec<String> = list.changes.iter().map(|c| c.kind.object()).collect();
    assert!(
        list.changes.iter().any(|c| matches!(&c.kind, ChangeKind::ChangeNetName { from, to, .. } if from == "MID" && to == "NEW")),
        "{names:?}"
    );
    // (VIN and GND have one member each: with name matching off they cannot pair at all – the options say so)
    assert!(
        list.changes
            .iter()
            .all(|c| !matches!(&c.kind, ChangeKind::AddNet { name } if name == "NEW")),
        "{names:?}"
    );
}

#[test]
fn a_pin_swap_on_the_board_goes_back_as_swapped_pin_designators() {
    let (d, mut b) = in_sync();
    // R1's pads 1 and 2 exchange their nets on the board
    let r1 = comp(&b, "R1");
    let (vin, mid) = (b.net("VIN"), b.net("MID"));
    let pads: Vec<_> = b
        .board()
        .pads_of(r1)
        .map(|p| (p.id, p.name.clone()))
        .collect();
    for (id, name) in pads {
        b.pad_mut(id).unwrap().net = Some(if name == "1" { mid } else { vin });
    }
    // two nets that would swap their names are a pin swap, not two renames – with our defaults and the corpus
    // criteria alike
    let corpus = SyncOptions::from_prjpcb(CORPUS_NET);
    assert_eq!(lines(&compare(&d, b.board(), &corpus)), lines(&cmp(&d, &b)));
    let mut x = cmp(&d, &b);
    assert_eq!(
        lines(&x),
        ["Extra Pins In Nets: R1-1 on VIN, R1-2 on MID | R1-1 on MID, R1-2 on VIN (swapped)"]
    );
    assert!(x.set(1, Decision::UpdateDesign));
    let mut o = order(&x);
    assert_eq!(o.sheet.len(), 1);
    assert_eq!(o.sheet[0].change.object(), "R1: pins 1 <-> 2");
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(o.sheet[0].check, Some(Ok(())));
    let e = design_edits(&o.sheet[0], &d);
    let got: Vec<(SchId, &str, Option<&str>)> = e
        .iter()
        .map(|x| (x.id, x.key, x.value.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (SchId(1000), KEY_PIN_DESIGNATOR, Some("2")),
            (SchId(1001), KEY_PIN_DESIGNATOR, Some("1"))
        ]
    );
    // the option off: greyed with the sentence
    let mut opts = SyncOptions::from_prjpcb(CORPUS_NET);
    opts.project.pin_swap_by_pin = false;
    opts.project.pin_swap_by_label = false;
    let x = compare(&d, b.board(), &opts);
    assert!(x
        .can(1, Decision::UpdateDesign)
        .unwrap_err()
        .contains("Allow Pin-Swapping"));
}

/// QUEUE Q-134: with only the net-label method allowed a pin swap goes back as ONE row that exchanges the texts of
/// the two net labels that alone name the pins' nets; without such labels the row is greyed with the sentence.
#[test]
fn a_pin_swap_goes_back_by_net_labels_when_only_that_method_is_allowed() {
    let (mut d, mut b) = in_sync();
    let r1 = comp(&b, "R1");
    let (vin, mid) = (b.net("VIN"), b.net("MID"));
    let pads: Vec<_> = b
        .board()
        .pads_of(r1)
        .map(|p| (p.id, p.name.clone()))
        .collect();
    for (id, name) in pads {
        b.pad_mut(id).unwrap().net = Some(if name == "1" { mid } else { vin });
    }
    let mut opts = SyncOptions::from_prjpcb(CORPUS_NET);
    opts.project.pin_swap_by_pin = false;
    opts.project.pin_swap_by_label = true;
    // no label of its own on the pins' nets: greyed
    let x = compare(&d, b.board(), &opts);
    let e = x.can(1, Decision::UpdateDesign).unwrap_err();
    assert!(e.contains("net-label method"), "{e}");
    // the two pins' nets named by a label of their own
    let doc = d.components[0].back.parts[0].doc.clone();
    d.sole_labels
        .insert((doc.clone(), SchId(1000)), (SchId(2000), "VIN".into()));
    d.sole_labels
        .insert((doc.clone(), SchId(1001)), (SchId(2001), "MID".into()));
    let mut x = compare(&d, b.board(), &opts);
    assert!(x.set(1, Decision::UpdateDesign));
    let mut o = order(&x);
    assert_eq!(o.sheet.len(), 1);
    assert_eq!(o.sheet[0].change.kind, SheetProp::SwapLabels);
    assert_eq!(o.sheet[0].change.object(), "R1: pins 1 <-> 2 (net labels)");
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(o.sheet[0].check, Some(Ok(())));
    let e = design_edits(&o.sheet[0], &d);
    let got: Vec<(SchId, &str, Option<&str>)> = e
        .iter()
        .map(|x| (x.id, x.key, x.value.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (SchId(2000), "Text", Some("MID")),
            (SchId(2001), "Text", Some("VIN"))
        ]
    );
    // both methods allowed: the pins (as before)
    opts.project.pin_swap_by_pin = true;
    let mut x = compare(&d, b.board(), &opts);
    assert!(x.set(1, Decision::UpdateDesign));
    assert_eq!(order(&x).sheet[0].change.kind, SheetProp::SwapPins);
}

#[test]
fn a_part_swap_on_the_board_goes_back_as_swapped_parts() {
    // U1 = two identical gates: part 1 pins 1 (IN) / 2 (OUT), part 2 pins 3 (IN) / 4 (OUT)
    let pins: &[(&str, Option<&str>)] = &[
        ("1", Some("A")),
        ("2", Some("B")),
        ("3", Some("C")),
        ("4", Some("D")),
    ];
    let mut u = dcomp(1, "U1", "\\UUU", "SOT23", pins);
    u.objects.push((DOC.into(), SchId(20)));
    u.back.parts = vec![
        PartFacts {
            doc: DOC.into(),
            id: SchId(10),
            current: 1,
            pins: vec![
                ("IN".into(), "1".into(), SchId(101)),
                ("OUT".into(), "2".into(), SchId(102)),
            ],
        },
        PartFacts {
            doc: DOC.into(),
            id: SchId(20),
            current: 2,
            pins: vec![
                ("IN".into(), "3".into(), SchId(103)),
                ("OUT".into(), "4".into(), SchId(104)),
            ],
        },
    ];
    let d = design(vec![u]);
    let mut b = board();
    // on the board the gates are swapped: pads 1/2 carry C/D, pads 3/4 carry A/B
    bcomp(
        &mut b,
        "U1",
        "\\UUU",
        "SOT23",
        (5.0, 5.0),
        &[
            ("1", Some("C")),
            ("2", Some("D")),
            ("3", Some("A")),
            ("4", Some("B")),
        ],
    );
    let mut x = cmp(&d, &b);
    assert_eq!(x.items.len(), 1, "{:?}", lines(&x));
    assert!(x.items[0]
        .board
        .as_deref()
        .unwrap()
        .contains("parts A <-> B swapped"));
    assert!(x.set(1, Decision::UpdateDesign));
    let mut o = order(&x);
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(o.sheet[0].change.kind, SheetProp::SubPart);
    assert_eq!(o.sheet[0].check, Some(Ok(())));
    let e = design_edits(&o.sheet[0], &d);
    let got: Vec<(SchId, &str, Option<&str>)> = e
        .iter()
        .map(|x| (x.id, x.key, x.value.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (SchId(10), KEY_CURRENT_PART, Some("2")),
            (SchId(20), KEY_CURRENT_PART, Some("1"))
        ]
    );
}

#[test]
fn kb_0371_a_part_without_a_model_gets_one() {
    let (mut d, mut b) = in_sync();
    let c = comp(&b, "R2");
    b.component_mut(c).unwrap().footprint = "R0805".into();
    b.component_mut(c).unwrap().library = "Board.PcbLib".into();
    d.components[1].footprint = String::new();
    d.components[1].back.models.clear();
    let mut x = cmp(&d, &b);
    assert!(x.set(1, Decision::UpdateDesign));
    let mut o = order(&x);
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(o.sheet[0].check, Some(Ok(())));
    let e = design_edits(&o.sheet[0], &d);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].key, KEY_ADD_MODEL);
    assert_eq!(e[0].id, SchId(20));
    assert_eq!(e[0].value.as_deref(), Some("R0805\u{1}Board.PcbLib"));
    // the ECO Generation tab can ignore Add Component Implementations
    let o2 = SyncOptions::from_prjpcb("[Modification Levels]\r\nType47=0\r\n");
    let x = compare(&d, b.board(), &o2);
    assert!(x
        .can(1, Decision::UpdateDesign)
        .unwrap_err()
        .contains("Add Component Implementations"));
}

#[test]
fn a_designator_of_a_repeated_sheet_goes_to_the_annotation_file() {
    let (mut d, b) = three_ways();
    d.components[0].back.shared = true;
    let mut x = cmp(&d, &b);
    let des = x
        .items
        .iter()
        .find(|i| i.ty == DiffType::DifferentDesignator)
        .unwrap()
        .id;
    assert!(x.set(des, Decision::UpdateDesign));
    // footprint and comment of a shared part still cannot go back
    let fp = x
        .items
        .iter()
        .find(|i| i.ty == DiffType::DifferentFootprint)
        .unwrap()
        .id;
    assert!(x.can(fp, Decision::UpdateDesign).is_err());
    let mut o = order(&x);
    assert_eq!(o.sheet[0].change.kind, SheetProp::BoardDesignator);
    assert_eq!(o.sheet[0].change.uid_path, "\\AAA");
    assert_eq!(o.sheet[0].change.object(), "R1 -> R7");
    validate_design(&mut o.sheet, &d, &BTreeSet::new());
    assert_eq!(o.sheet[0].check, Some(Ok(())));
    assert!(design_edits(&o.sheet[0], &d).is_empty());
    // compiled with the annotation file, the design carries R7 and the designator difference is gone
    let map: std::collections::BTreeMap<String, String> =
        tr_conn::parse_board_designators(&tr_conn::board_designators_text(
            &[("\\AAA".to_string(), "R7".to_string())]
                .into_iter()
                .collect(),
        ));
    tr_conn::apply_board_designators(&mut d, &map);
    assert_eq!(d.components[0].designator, "R7");
    let x = cmp(&d, &b);
    assert!(
        x.items
            .iter()
            .all(|i| i.ty != DiffType::DifferentDesignator),
        "{:?}",
        lines(&x)
    );
}

#[test]
fn advanced_mode_compares_two_boards_with_every_decision_greyed() {
    let (_, a) = in_sync();
    let (_, mut b) = in_sync();
    let r2 = comp(&b, "R2");
    b.component_mut(r2).unwrap().footprint = "R0805".into();
    let gnd = b.net("GND2");
    let pads: Vec<_> = b
        .board()
        .pads_of(r2)
        .filter(|p| p.name == "2")
        .map(|p| p.id)
        .collect();
    for p in pads {
        b.pad_mut(p).unwrap().net = Some(gnd);
    }
    let x = compare_snapshots(
        &Snapshot::of_board(a.board()),
        &Snapshot::of_board(b.board()),
        &SyncOptions::default(),
    );
    assert_eq!(
        lines(&x),
        [
            "Different Footprints: R2: R0603 | R2: R0805",
            "Changed Net Names: GND | GND2",
        ]
    );
    for d in &x.items {
        assert!(x
            .can(d.id, Decision::UpdateBoard)
            .unwrap_err()
            .contains("Advanced Mode"));
        assert!(x.can(d.id, Decision::UpdateDesign).is_err());
    }
    // a Protel netlist of the same design has no differences with the first board
    let text = "[\r\nR1\r\nR0603\r\ncR1\r\n]\r\n[\r\nR2\r\nR0603\r\ncR2\r\n]\r\n(\r\nVIN\r\nR1-1\r\n)\r\n(\r\nMID\r\nR1-2\r\nR2-1\r\n)\r\n(\r\nGND\r\nR2-2\r\n)\r\n";
    let n = compare_snapshots(
        &Snapshot::of_protel(text),
        &Snapshot::of_board(a.board()),
        &SyncOptions::default(),
    );
    assert!(n.is_empty(), "{:?}", lines(&n));
}
