//! Schematic → PCB change list (QUEUE Q-044): matching, every change kind, order and dependencies, validation on the
//! board as it will be, execution, and the support-case scenarios (KB-<n> of the local parity notes).
use tr_conn::sync::*;
use tr_conn::{CompiledComponent, Netlist};
use tr_model::{
    mm, Board, BoardBuilder, ComponentId, ComponentKind, Layer, PadShape, PadShapeKind, Point,
    Side, SourceLink,
};

pub(super) fn dcomp(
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
        hierarchy: vec![],
        comment: format!("c{des}"),
        footprint: fp.into(),
        footprint_library: "Lib.PcbLib".into(),
        lib_reference: "PART".into(),
        description: "A part".into(),
        kind: ComponentKind::Standard,
        doc: "Sheet1.SchDoc".into(),
        objects: vec![],
        pins: pins
            .iter()
            .map(|(p, n)| (p.to_string(), n.map(String::from)))
            .collect(),
        back: Default::default(),
        parameters: Vec::new(),
    }
}

pub(super) fn design(c: Vec<CompiledComponent>) -> Netlist {
    Netlist {
        components: c,
        ..Default::default()
    }
}

pub(super) fn shape() -> PadShape {
    PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(1.0),
        size_y: mm(1.0),
        offset: Point::ORIGIN,
    }
}

/// Board component with link `uid`, footprint `fp` and SMD pads (name, net) in a row; designator + comment strings.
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

/// Library: footprints by name → pad names.
pub(super) struct Lib(Vec<(&'static str, Vec<&'static str>)>);
impl FootprintSource for Lib {
    fn find(&self, name: &str, library: &str) -> Result<Footprint, String> {
        let pads = self
            .0
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| p.clone())
            .ok_or_else(|| format!("footprint {name} not found (searched: {library})"))?;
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
        // a footprint with vias of its own (Q-096 phase 5): one in the middle of pad 1, one beside the pads
        if name == "VIAPAD" {
            for at in [Point::ORIGIN, Point::new(0, mm(3.0))] {
                let v = b.add_via(at, mm(0.6), mm(0.3), None);
                b.via_mut(v).unwrap().component = Some(id);
            }
        }
        let nb = b.build();
        Footprint::from_board(&nb, id).ok_or_else(|| "bad footprint".into())
    }
}
pub(super) fn lib() -> Lib {
    Lib(vec![
        ("VIAPAD", vec!["1", "2"]),
        ("R0603", vec!["1", "2"]),
        ("R0805", vec!["1", "2"]),
        ("SOT23", vec!["1", "2", "3"]),
        ("ONEPAD", vec!["1"]),
        ("TWIN", vec!["1", "1", "2"]),
    ])
}

pub(super) fn rows(l: &ChangeList) -> Vec<String> {
    l.changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect()
}

pub(super) fn run_all(d: &Netlist, b: &mut BoardBuilder) -> ChangeList {
    let mut l = diff(d, b.board(), &SyncOptions::default());
    execute(&mut l, d, b, &lib(), &Placement::default());
    l
}

/// An in-sync pair: two resistors in series.
fn in_sync() -> (Netlist, BoardBuilder) {
    let d = design(vec![
        dcomp(
            "R1",
            "\\AAA",
            "R0603",
            &[("1", Some("VIN")), ("2", Some("MID"))],
        ),
        dcomp(
            "R2",
            "\\BBB",
            "R0603",
            &[("1", Some("MID")), ("2", Some("GND"))],
        ),
    ]);
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "\\AAA",
        "R0603",
        (5.0, 5.0),
        &[("1", Some("VIN")), ("2", Some("MID"))],
    );
    bcomp(
        &mut b,
        "R2",
        "\\BBB",
        "R0603",
        (15.0, 5.0),
        &[("1", Some("MID")), ("2", Some("GND"))],
    );
    (d, b)
}

#[test]
fn in_sync_design_and_board_have_no_differences() {
    let (d, b) = in_sync();
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert!(l.is_empty(), "{:?}", rows(&l));
    assert_eq!(l.matched.len(), 2);
}

#[test]
fn first_transfer_adds_components_nets_and_pins_in_order_and_then_is_in_sync() {
    let (d, _) = in_sync();
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Add Components: R1 (R0603)",
            "Add Components: R2 (R0603)",
            "Add Nets: GND",
            "Add Nets: MID",
            "Add Nets: VIN",
            "Add Pins To Nets: R1-1 to VIN",
            "Add Pins To Nets: R1-2 to MID",
            "Add Pins To Nets: R2-1 to MID",
            "Add Pins To Nets: R2-2 to GND",
        ]
    );
    // the pin rows need their component and their net
    let pin = l
        .changes
        .iter()
        .find(|c| c.kind.object() == "R1-1 to VIN")
        .unwrap();
    assert_eq!(pin.depends_on.len(), 2);
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert!(l.changes.iter().all(|c| c.check == Some(Ok(()))), "{l:?}");
    assert!(
        b.board().components().is_empty(),
        "Validate changes nothing"
    );
    let n = execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert_eq!(n, 9);
    let nb = b.board();
    let r1 = nb.component_by_designator("R1").unwrap();
    assert_eq!(r1.source.as_ref().unwrap().unique_id, "\\AAA");
    assert_eq!(r1.comment, "cR1");
    assert_eq!(r1.footprint, "R0603");
    // right of the outline, 5 mm away, top side, on the 0.1 mm grid
    let pads: Vec<_> = nb.pads_of(r1.id).collect();
    assert_eq!(pads.len(), 2);
    assert!(pads.iter().all(|p| p.position.x >= mm(55.0)), "{pads:?}");
    // … rounded to the unit a board file stores (1e-4 mil = 254 of ours)
    let off = r1.position.x.rem_euclid(mm(0.1));
    assert!(off.min(mm(0.1) - off) <= 254, "{off}");
    assert_eq!(nb.net_name(pads[0].net), Some("VIN"));
    assert_eq!(nb.net_name(pads[1].net), Some("MID"));
    // its designator and (hidden) comment strings exist
    let texts: Vec<_> = nb
        .texts()
        .iter()
        .filter(|t| t.component == Some(r1.id))
        .collect();
    assert!(texts
        .iter()
        .any(|t| t.role == tr_model::TextRole::Designator && t.text == "R1" && !t.hidden));
    assert!(texts
        .iter()
        .any(|t| t.role == tr_model::TextRole::Comment && t.text == "cR1" && t.hidden));
    // the two parts do not overlap
    let r2 = nb.component_by_designator("R2").unwrap();
    assert!(
        r2.position.x >= r1.position.x + mm(3.0) + mm(2.0),
        "{:?} {:?}",
        r1.position,
        r2.position
    );
    // acceptance 5: a second comparison reports nothing
    let again = diff(&d, nb, &SyncOptions::default());
    assert!(again.is_empty(), "{:?}", rows(&again));
    assert!(not_holding(&l, &again).is_empty());
}

#[test]
fn each_component_change_kind_alone() {
    // footprint
    let (mut d, mut b) = in_sync();
    d.components[0].footprint = "R0805".into();
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        ["Change Component Footprints: R1: R0603 -> R0805"]
    );
    let old = b.board().component_by_designator("R1").unwrap().clone();
    let l = run_all(&d, &mut b);
    assert_eq!(l.changes[0].done, Some(Ok(())));
    let r1 = b.board().component_by_designator("R1").unwrap();
    assert_eq!(
        (r1.footprint.as_str(), r1.position, r1.rotation),
        ("R0805", old.position, 0.0)
    );
    assert_eq!(
        r1.source,
        Some(SourceLink {
            unique_id: "\\AAA".into(),
            footprint_library: "Lib.PcbLib".into(),
            ..Default::default()
        })
    );
    let nets: Vec<_> = b
        .board()
        .pads_of(r1.id)
        .map(|p| b.board().net_name(p.net))
        .collect();
    assert_eq!(
        nets,
        [Some("VIN"), Some("MID")],
        "pad nets follow the pad designators"
    );
    assert_eq!(
        b.board()
            .texts()
            .iter()
            .filter(|t| t.component == Some(r1.id))
            .count(),
        2,
        "strings kept"
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());

    // designator (the link holds the pair together) – the pin rows follow the new name
    let (mut d, mut b) = in_sync();
    d.components[0].designator = "R7".into();
    d.components[0].source_designator = "R7".into();
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(rows(&l), ["Change Component Designators: R1 -> R7"]);
    run_all(&d, &mut b);
    let r7 = b.board().component_by_designator("R7").unwrap();
    assert!(b
        .board()
        .texts()
        .iter()
        .any(|t| t.component == Some(r7.id) && t.text == "R7"));
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());

    // comment (a difference of case only is none)
    let (mut d, b) = in_sync();
    d.components[1].comment = "CR2".into();
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    let (mut d, mut b) = in_sync();
    d.components[1].comment = "10k".into();
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(rows(&l), ["Change Component Comments: R2: cR2 -> 10k"]);
    run_all(&d, &mut b);
    assert_eq!(
        b.board().component_by_designator("R2").unwrap().comment,
        "10k"
    );
    assert!(b.board().texts().iter().any(|t| t.text == "10k"));

    // removal: its pins leave the nets first, a net that keeps no pin goes too
    let (mut d, mut b) = in_sync();
    d.components.pop();
    d.components[0].pins[1].1 = None;
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Remove Pins From Nets: R1-2 from MID",
            "Remove Pins From Nets: R2-1 from MID",
            "Remove Pins From Nets: R2-2 from GND",
            "Remove Nets: GND",
            "Remove Nets: MID",
            "Remove Components: R2",
        ]
    );
    assert!(
        l.changes.iter().all(|c| c.enabled),
        "1 of 2 linked components is not a mass removal"
    );
    run_all(&d, &mut b);
    assert!(b.board().component_by_designator("R2").is_none());
    assert_eq!(
        b.board()
            .nets()
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["VIN"]
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn each_net_change_kind_alone() {
    // rename: same members, new name – one row, copper keeps its net (KB-0373)
    let (mut d, mut b) = in_sync();
    for c in &mut d.components {
        for p in &mut c.pins {
            if p.1.as_deref() == Some("MID") {
                p.1 = Some("FB".into());
            }
        }
    }
    let mid = b.net("MID");
    let t = b.add_track(
        Layer::Copper(0),
        Point::ORIGIN,
        Point::new(mm(1.0), 0),
        mm(0.2),
        Some(mid),
    );
    // a dangling piece of the same net
    let t2 = b.add_track(
        Layer::Copper(0),
        Point::new(mm(30.0), mm(30.0)),
        Point::new(mm(31.0), mm(30.0)),
        mm(0.2),
        Some(mid),
    );
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(rows(&l), ["Change Net Names: MID -> FB"]);
    run_all(&d, &mut b);
    let fb = b.board().net_by_name("FB").unwrap().id;
    assert_eq!(fb, mid);
    assert_eq!(b.board().track(t).unwrap().net, Some(fb));
    assert_eq!(b.board().track(t2).unwrap().net, Some(fb));
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());

    // a pin moves to another net
    let (mut d, mut b) = in_sync();
    d.components[1].pins[0].1 = Some("VIN".into());
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Remove Pins From Nets: R2-1 from MID",
            "Add Pins To Nets: R2-1 to VIN"
        ]
    );
    run_all(&d, &mut b);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());

    // a net loses its last pin but owns free copper: removal is an explicit row that says so (KB-0373)
    let (mut d, mut b) = in_sync();
    d.components[1].pins[1].1 = None;
    let gnd = b.net("GND");
    b.add_track(
        Layer::Copper(0),
        Point::ORIGIN,
        Point::new(mm(1.0), 0),
        mm(0.2),
        Some(gnd),
    );
    b.add_via(Point::ORIGIN, mm(0.6), mm(0.3), Some(gnd));
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Remove Pins From Nets: R2-2 from GND",
            "Remove Nets: GND (2 free primitives lose their net)"
        ]
    );
}

#[test]
fn disabling_a_row_holds_back_the_rows_that_need_it() {
    let (d, _) = in_sync();
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let add_r2 = l
        .changes
        .iter()
        .find(|c| c.kind.object() == "R2 (R0603)")
        .unwrap()
        .id;
    let add_gnd = l
        .changes
        .iter()
        .find(|c| c.kind.object() == "GND")
        .unwrap()
        .id;
    l.set_enabled(add_r2, false);
    let pin = l
        .changes
        .iter()
        .find(|c| c.kind.object() == "R2-2 to GND")
        .unwrap()
        .id;
    assert_eq!(l.blocked_by(pin), Some(add_r2));
    assert!(!l.active(pin));
    let n = execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert_eq!(n, 6, "R1, three nets, R1's two pins");
    assert!(b.board().component_by_designator("R2").is_none());
    assert_eq!(l.get(pin).unwrap().done, None);
    assert_eq!(l.get(add_gnd).unwrap().done, Some(Ok(())));
    // the rest is offered again
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&again),
        [
            "Add Components: R2 (R0603)",
            "Add Pins To Nets: R2-1 to MID",
            "Add Pins To Nets: R2-2 to GND"
        ]
    );
}

#[test]
fn kb_0296_validation_knows_the_board_after_the_earlier_rows() {
    // a new component and its pin nets validate; a pin the footprint does not have is a real unknown pin
    let d = design(vec![
        dcomp(
            "R1",
            "\\AAA",
            "R0603",
            &[("1", Some("A")), ("2", Some("B"))],
        ),
        dcomp(
            "Q1",
            "\\QQQ",
            "ONEPAD",
            &[("1", Some("A")), ("2", Some("B"))],
        ),
    ]);
    let b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    let by = |o: &str| {
        l.changes
            .iter()
            .find(|c| c.kind.object() == o)
            .unwrap()
            .check
            .clone()
    };
    assert_eq!(by("R1-1 to A"), Some(Ok(())));
    assert_eq!(by("R1-2 to B"), Some(Ok(())));
    assert_eq!(by("Q1-1 to A"), Some(Ok(())));
    assert_eq!(
        by("Q1-2 to B"),
        Some(Err(
            "unknown pin: footprint ONEPAD of Q1 has no pad 2".into()
        ))
    );
}

#[test]
fn kb_0045_new_footprint_must_have_every_netted_pad() {
    let d = design(vec![dcomp(
        "Q1",
        "\\QQQ",
        "ONEPAD",
        &[("1", Some("A")), ("2", Some("B")), ("3", None)],
    )]);
    let mut b = board();
    bcomp(
        &mut b,
        "Q1",
        "\\QQQ",
        "SOT23",
        (5.0, 5.0),
        &[("1", Some("A")), ("2", Some("B")), ("3", None)],
    );
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(
        rows(&l),
        ["Change Component Footprints: Q1: SOT23 -> ONEPAD"]
    );
    assert_eq!(
        l.changes[0].check,
        Some(Err("pads missing in ONEPAD: 1 (2)".into()))
    );
    // a footprint with MORE pads than the part has pins is fine
    let d = design(vec![dcomp(
        "R1",
        "\\AAA",
        "SOT23",
        &[("1", Some("A")), ("2", Some("B"))],
    )]);
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "\\AAA",
        "R0603",
        (5.0, 5.0),
        &[("1", Some("A")), ("2", Some("B"))],
    );
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(l.changes[0].check, Some(Ok(())));
    // a footprint the libraries do not have names itself
    let d = design(vec![dcomp(
        "R1",
        "\\AAA",
        "NOPE",
        &[("1", Some("A")), ("2", Some("B"))],
    )]);
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(
        l.changes[0].check,
        Some(Err("footprint NOPE not found (searched: Lib.PcbLib)".into()))
    );
}

#[test]
fn kb_0078_kb_0137_unlinked_or_relinked_components_get_a_link_row_not_remove_and_add() {
    // KB-0078: the schematic part was cut and pasted – a new unique id, same designator and footprint
    let (mut d, mut b) = in_sync();
    d.components[0].uid_path = "\\NEW".into();
    d.components[0].uid_paths = vec!["\\NEW".into()];
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(rows(&l), ["Update Component Links: R1"]);
    run_all(&d, &mut b);
    assert_eq!(
        b.board()
            .component_by_designator("R1")
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .unique_id,
        "\\NEW"
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // KB-0137: a footprint placed by hand under the designator of a schematic part, with another footprint
    let d = design(vec![dcomp(
        "R1",
        "\\AAA",
        "R0805",
        &[("1", Some("A")), ("2", None)],
    )]);
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "",
        "R0603",
        (5.0, 5.0),
        &[("1", None), ("2", None)],
    );
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Update Component Links: R1",
            "Change Component Footprints: R1: R0603 -> R0805",
            "Add Nets: A",
            "Add Pins To Nets: R1-1 to A"
        ]
    );
    run_all(&d, &mut b);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // the sheet symbol was replaced: the part's own id still matches
    let (mut d, b) = in_sync();
    d.components[0].uid_path = "\\SYM2\\AAA".into();
    d.components[0].uid_paths = vec!["\\SYM2\\AAA".into()];
    assert_eq!(
        rows(&diff(&d, b.board(), &SyncOptions::default())),
        ["Update Component Links: R1"]
    );
}

#[test]
fn kb_0334_imported_board_without_links_pairs_by_designator_then_is_in_sync() {
    let (d, _) = in_sync();
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "",
        "R0603",
        (5.0, 5.0),
        &[("1", Some("VIN")), ("2", Some("MID"))],
    );
    bcomp(
        &mut b,
        "R2",
        "",
        "R0603",
        (15.0, 5.0),
        &[("1", Some("MID")), ("2", Some("GND"))],
    );
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        ["Update Component Links: R1", "Update Component Links: R2"]
    );
    run_all(&d, &mut b);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn kb_0013_board_art_without_link_is_never_removed() {
    let (d, mut b) = in_sync();
    // a logo: no pads, no link
    b.add_component("LOGO1", "LOGO", Point::ORIGIN, 0.0, Side::Top);
    // a mechanical part with a pad, no link
    let m = bcomp(&mut b, "MH1", "", "MH", (30.0, 30.0), &[("1", None)]);
    b.component_mut(m).unwrap().kind = ComponentKind::Mechanical;
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // a standard part placed by hand IS proposed for removal
    bcomp(
        &mut b,
        "X9",
        "",
        "R0603",
        (30.0, 20.0),
        &[("1", None), ("2", None)],
    );
    assert_eq!(
        rows(&diff(&d, b.board(), &SyncOptions::default())),
        ["Remove Components: X9"]
    );
}

#[test]
fn kb_0086_every_pad_with_the_pin_designator_gets_the_net() {
    let d = design(vec![dcomp(
        "U1",
        "\\UUU",
        "TWIN",
        &[("1", Some("A")), ("2", Some("B"))],
    )]);
    let mut b = board();
    let l = run_all(&d, &mut b);
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    let u1 = b.board().component_by_designator("U1").unwrap().id;
    let nets: Vec<_> = b
        .board()
        .pads_of(u1)
        .map(|p| (p.name.clone(), b.board().net_name(p.net).map(String::from)))
        .collect();
    assert_eq!(
        nets,
        [
            ("1".into(), Some("A".into())),
            ("1".into(), Some("A".into())),
            ("2".into(), Some("B".into()))
        ]
    );
    // one of the twin pads lost its net by hand: one row, both pads end on the net
    let p = b.board().pads_of(u1).next().unwrap().id;
    b.pad_mut(p).unwrap().net = None;
    assert_eq!(
        rows(&diff(&d, b.board(), &SyncOptions::default())),
        ["Add Pins To Nets: U1-1 to A"]
    );
    run_all(&d, &mut b);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn kb_0370_mass_removal_opens_disabled() {
    let (_, b) = in_sync();
    let d = design(vec![]);
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(l.mass_removal, Some((0, 2)));
    // an empty design: nothing that strips the board is enabled
    assert!(l.changes.iter().all(|c| !c.enabled), "{l:?}");
    assert!(l
        .changes
        .iter()
        .any(|c| matches!(c.kind, ChangeKind::RemoveComponent { .. })));
    // more than half of the linked components: only the component removals open disabled
    let (mut d1, b1) = in_sync();
    d1.components.pop();
    let mut b1 = b1;
    bcomp(
        &mut b1,
        "R3",
        "\\CCC",
        "R0603",
        (25.0, 5.0),
        &[("1", None), ("2", None)],
    );
    let l1 = diff(&d1, b1.board(), &SyncOptions::default());
    assert_eq!(l1.mass_removal, Some((1, 2)));
    for c in &l1.changes {
        let removal = matches!(c.kind, ChangeKind::RemoveComponent { .. });
        assert_eq!(c.enabled, !removal, "{:?}", c.kind);
    }
    // executed as opened, the components stay
    let mut b = b;
    let mut l = l;
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert_eq!(b.board().components().len(), 2);
}

#[test]
fn kb_0085_classes_pairs_and_rules_of_the_board_are_not_touched() {
    let (d, mut b) = in_sync();
    let (vin, mid) = (b.net("VIN"), b.net("MID"));
    b.add_net_class("Power", vec![vin]);
    b.add_diff_pair("P", vin, mid);
    b.add_component_class("Passives", vec!["R1".into(), "R2".into()], false);
    let before = b.board().clone();
    let l = run_all(&d, &mut b);
    assert!(l.is_empty());
    assert_eq!(b.board().net_classes().len(), before.net_classes().len());
    assert_eq!(b.board().diff_pairs().len(), 1);
    assert_eq!(b.board().component_classes(), before.component_classes());
}

#[test]
fn kb_0312_a_pair_net_missing_on_one_side_syncs_as_nets_only_and_does_not_repeat() {
    // the board has the pair object P (VIN / MID); the design renames MID – the pair object is left alone
    let (mut d, mut b) = in_sync();
    let (vin, mid) = (b.net("VIN"), b.net("MID"));
    b.add_diff_pair("P", vin, mid);
    for c in &mut d.components {
        for p in &mut c.pins {
            if p.1.as_deref() == Some("MID") {
                p.1 = Some("P_N".into());
            }
        }
    }
    let l = run_all(&d, &mut b);
    assert_eq!(rows(&l), ["Change Net Names: MID -> P_N"]);
    assert_eq!(b.board().diff_pairs().len(), 1);
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert!(again.is_empty() && not_holding(&l, &again).is_empty());
}

#[test]
pub(super) fn designators_that_would_collide_fail_validation() {
    // the linked board part R1 becomes R5 in the design and a NEW part takes the name R1
    let d = design(vec![
        dcomp("R1", "\\NEW", "R0603", &[("1", None), ("2", None)]),
        dcomp("R5", "\\AAA", "R0603", &[("1", None), ("2", None)]),
    ]);
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "\\AAA",
        "R0603",
        (5.0, 5.0),
        &[("1", None), ("2", None)],
    );
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Add Components: R1 (R0603)",
            "Change Component Designators: R1 -> R5",
            "Change Component Comments: R5: cR1 -> cR5"
        ]
    );
    // all rows: the names are unique at the end although R1 exists twice in between
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert!(l.changes.iter().all(|c| c.check == Some(Ok(()))), "{l:?}");
    // without the rename the new part would be a second R1
    let rename = l.changes[1].id;
    l.set_enabled(rename, false);
    assert!(
        l.changes.iter().all(|c| c.check.is_none()),
        "a changed selection clears the results"
    );
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(
        l.changes[0].check,
        Some(Err("designator R1 would be on the board twice".into()))
    );
    assert_eq!(l.changes[1].check, None);
    let n = execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert_eq!(n, 1, "only the comment row");
    assert_eq!(b.board().components().len(), 1);
}

#[test]
fn net_match_threshold_is_one_constant() {
    assert_eq!(SyncOptions::default().net_match, 0.5);
    // 1 common member of 3 (0.33): not the same net – the old net goes, a new one comes
    let d = design(vec![
        dcomp("R1", "\\AAA", "R0603", &[("1", Some("NEW")), ("2", None)]),
        dcomp("R2", "\\BBB", "R0603", &[("1", None), ("2", None)]),
        dcomp("R3", "\\CCC", "R0603", &[("1", None), ("2", None)]),
    ]);
    let mut b = board();
    bcomp(
        &mut b,
        "R1",
        "\\AAA",
        "R0603",
        (5.0, 5.0),
        &[("1", Some("OLD")), ("2", None)],
    );
    bcomp(
        &mut b,
        "R2",
        "\\BBB",
        "R0603",
        (15.0, 5.0),
        &[("1", Some("OLD")), ("2", None)],
    );
    bcomp(
        &mut b,
        "R3",
        "\\CCC",
        "R0603",
        (25.0, 5.0),
        &[("1", Some("OLD")), ("2", None)],
    );
    assert_eq!(
        rows(&diff(&d, b.board(), &SyncOptions::default())),
        [
            "Add Nets: NEW",
            "Remove Pins From Nets: R1-1 from OLD",
            "Remove Pins From Nets: R2-1 from OLD",
            "Remove Pins From Nets: R3-1 from OLD",
            "Add Pins To Nets: R1-1 to NEW",
            "Remove Nets: OLD"
        ]
    );
    // 2 common of 3 (0.67): the same net under a new name
    let mut d2 = d.clone();
    d2.components[1].pins[0].1 = Some("NEW".into());
    assert_eq!(
        rows(&diff(&d2, b.board(), &SyncOptions::default())),
        [
            "Change Net Names: OLD -> NEW",
            "Remove Pins From Nets: R3-1 from OLD"
        ]
    );
}

#[test]
fn multi_part_component_matches_by_any_of_its_parts() {
    let mut u = dcomp(
        "U1",
        "\\P2",
        "SOT23",
        &[("1", Some("A")), ("2", Some("B")), ("3", None)],
    );
    u.uid_paths = vec!["\\P1".into(), "\\P2".into()];
    let d = design(vec![u]);
    for uid in ["\\P1", "\\P2"] {
        let mut b = board();
        bcomp(
            &mut b,
            "U1",
            uid,
            "SOT23",
            (5.0, 5.0),
            &[("1", Some("A")), ("2", Some("B")), ("3", None)],
        );
        assert!(
            diff(&d, b.board(), &SyncOptions::default()).is_empty(),
            "{uid}"
        );
    }
}

#[test]
fn bottom_side_turned_component_keeps_place_side_and_turn_on_a_footprint_change() {
    let d = design(vec![dcomp(
        "R1",
        "\\AAA",
        "R0805",
        &[("1", Some("A")), ("2", Some("B"))],
    )]);
    let mut b = board();
    let id = bcomp(
        &mut b,
        "R1",
        "\\AAA",
        "R0603",
        (10.0, 10.0),
        &[("1", Some("A")), ("2", Some("B"))],
    );
    b.flip_component(id, mm(10.0));
    b.rotate_component(id, Point::new(mm(10.0), mm(10.0)), 90.0);
    let old = b.board().component(id).unwrap().clone();
    let old_pad1 = b
        .board()
        .pads_of(id)
        .find(|p| p.name == "2")
        .unwrap()
        .position;
    run_all(&d, &mut b);
    let n = b.board().component_by_designator("R1").unwrap();
    assert_eq!(
        (n.side, n.rotation, n.position),
        (old.side, old.rotation, old.position)
    );
    assert_eq!(n.side, Side::Bottom);
    let p = b.board().pads_of(n.id).find(|p| p.name == "2").unwrap();
    // (a footprint taken from the board is rounded to the unit a board file stores – 254 of ours)
    assert!(
        (p.position.x - old_pad1.x).abs() <= 254 && (p.position.y - old_pad1.y).abs() <= 254,
        "same pad geometry in both footprints of this test: same place {:?} {old_pad1:?}",
        p.position
    );
    assert!(matches!(
        p.stack,
        tr_model::PadStack::Smd {
            layer: Layer::Copper(1),
            ..
        }
    ));
}

/// Parts without a unique id of their own (placed by a tool that gives none): the id-less path "\\" is on every one
/// of them, on the sheet and on the board. It identifies nothing – they match by designator, and a board that is in
/// sync stays without rows (no Update Component Link that would come back at every comparison).
#[test]
fn parts_without_a_unique_id_match_by_designator_and_stay_in_sync() {
    let d = design(vec![
        dcomp("R1", "\\", "R0603", &[("1", Some("A")), ("2", Some("B"))]),
        dcomp("R2", "\\", "R0603", &[("1", Some("B")), ("2", Some("C"))]),
        dcomp("R3", "\\", "R0603", &[("1", Some("C")), ("2", Some("A"))]),
    ]);
    let mut b = board();
    // the board lists them in another order
    bcomp(
        &mut b,
        "R3",
        "\\",
        "R0603",
        (10.0, 10.0),
        &[("1", Some("C")), ("2", Some("A"))],
    );
    bcomp(
        &mut b,
        "R1",
        "\\",
        "R0603",
        (20.0, 10.0),
        &[("1", Some("A")), ("2", Some("B"))],
    );
    bcomp(
        &mut b,
        "R2",
        "\\",
        "R0603",
        (30.0, 10.0),
        &[("1", Some("B")), ("2", Some("C"))],
    );
    let l = diff(&d, &b.build(), &SyncOptions::default());
    assert_eq!(
        l.changes
            .iter()
            .map(|c| c.kind.object())
            .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
    assert_eq!(l.matched.len(), 3);
}

// ---------------------------------------------------------------------------------------------------------------
// Classes and differential pairs (QUEUE Q-054)
// ---------------------------------------------------------------------------------------------------------------
use tr_conn::classes::{ClassOrigin, DesignClass, DesignClasses, DesignPair};

fn dclass(name: &str, members: &[&str]) -> DesignClass {
    DesignClass {
        name: name.into(),
        members: members.iter().map(|m| m.to_string()).collect(),
        origin: ClassOrigin::Directive,
        sources: Vec::new(),
    }
}

/// The in-sync pair with classes: both resistors in component class `Filter`, VIN in net class `Power`, the pair
/// `D` (D_P / D_N on a third part) in pair class `Fast`.
fn with_classes() -> (Netlist, BoardBuilder) {
    let (mut d, mut b) = in_sync();
    d.components.push(dcomp(
        "J1",
        "\\CCC",
        "R0603",
        &[("1", Some("D_P")), ("2", Some("D_N"))],
    ));
    bcomp(
        &mut b,
        "J1",
        "\\CCC",
        "R0603",
        (25.0, 5.0),
        &[("1", Some("D_P")), ("2", Some("D_N"))],
    );
    d.classes = DesignClasses {
        component_classes: vec![dclass("Filter", &["R1", "R2"])],
        net_classes: vec![dclass("Power", &["VIN"])],
        diff_pairs: vec![DesignPair {
            name: "D".into(),
            positive: "D_P".into(),
            negative: "D_N".into(),
            sources: Vec::new(),
        }],
        diff_pair_classes: vec![dclass("Fast", &["D"])],
        warnings: Vec::new(),
        ..Default::default()
    };
    (d, b)
}

#[test]
fn classes_and_pairs_of_the_design_come_to_the_board_in_order_and_then_hold() {
    let (d, mut b) = with_classes();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Add Component Classes: Filter",
            "Add Component Class Members: R1 to Filter",
            "Add Component Class Members: R2 to Filter",
            "Add Net Classes: Power",
            "Add Net Class Members: VIN to Power",
            "Add Differential Pairs: D (D_P, D_N)",
            "Add Differential Pair Classes: Fast",
            "Add Differential Pair Class Members: D to Fast",
        ]
    );
    // members wait for their class, the pair class member for its pair
    assert_eq!(l.changes[1].depends_on, [1]);
    assert_eq!(l.changes[4].depends_on, [4]);
    assert_eq!(l.changes[7].depends_on, [7, 6]);
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert!(
        l.changes.iter().all(|c| c.check == Some(Ok(()))),
        "{:?}",
        l.changes
            .iter()
            .map(|c| c.check.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        execute(&mut l, &d, &mut b, &lib(), &Placement::default()),
        8
    );
    let bd = b.board();
    let cc = bd
        .component_classes()
        .iter()
        .find(|c| c.name == "Filter")
        .unwrap();
    assert_eq!(cc.members, ["R1", "R2"]);
    let nc = bd.net_classes().iter().find(|c| c.name == "Power").unwrap();
    assert_eq!(nc.nets, [bd.net_by_name("VIN").unwrap().id]);
    let p = bd.diff_pairs().iter().find(|p| p.name == "D").unwrap();
    assert_eq!(
        (p.positive, p.negative),
        (
            bd.net_by_name("D_P").unwrap().id,
            bd.net_by_name("D_N").unwrap().id
        )
    );
    assert_eq!(bd.diff_pair_classes()[0].members, ["D"]);
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert!(again.is_empty(), "{:?}", rows(&again));
}

#[test]
fn a_disabled_class_row_holds_its_members_back() {
    let (d, mut b) = with_classes();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    l.set_enabled(4, false); // Add Net Classes: Power
    assert_eq!(l.blocked_by(5), Some(4));
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert!(b.board().net_classes().iter().all(|c| c.name != "Power"));
    assert_eq!(l.changes[4].done, None);
}

#[test]
fn members_are_added_and_removed_only_in_classes_the_schematic_names() {
    let (d, mut b) = with_classes();
    run_all(&d, &mut b);
    // the board gets its own classes and pair, and a schematic-named class is edited on the board
    let (mid, gnd, vin) = (b.net("MID"), b.net("GND"), b.net("VIN"));
    b.add_net_class("BoardOnly", vec![mid]);
    b.add_component_class("Mine", vec!["R2".into()], false);
    b.add_component_class("Top Side Components", vec!["R1".into()], true);
    b.add_diff_pair("Own", mid, gnd);
    b.add_to_diff_pair_class("Fast", "Own");
    let power = b
        .board()
        .net_classes()
        .iter()
        .find(|c| c.name == "Power")
        .unwrap()
        .id;
    b.net_class_mut(power).unwrap().nets = vec![mid];
    b.remove_from_component_class("Filter", "R2");
    b.add_to_component_class("Filter", "J1");
    let _ = vin;
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Add Component Class Members: R2 to Filter",
            "Remove Component Class Members: J1 from Filter",
            "Add Net Class Members: VIN to Power",
            "Remove Net Class Members: MID from Power",
            "Remove Differential Pair Class Members: Own from Fast",
        ]
    );
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // KB-0085 / KB-0084 / KB-0168 / KB-0307: what the board made itself is still there
    let bd = b.board();
    assert!(bd
        .net_classes()
        .iter()
        .any(|c| c.name == "BoardOnly" && c.nets == [mid]));
    assert!(bd
        .component_classes()
        .iter()
        .any(|c| c.name == "Mine" && c.members == ["R2"]));
    assert!(bd
        .component_classes()
        .iter()
        .any(|c| c.auto && c.members == ["R1"]));
    assert!(bd.diff_pairs().iter().any(|p| p.name == "Own"));
}

#[test]
fn a_design_class_named_like_a_class_the_board_keeps_itself_is_left_alone() {
    let (mut d, mut b) = in_sync();
    b.add_component_class("Inside Board Components", vec!["R1".into()], true);
    d.classes.component_classes = vec![
        dclass("Inside Board Components", &["R1", "R2"]),
        dclass("All Components", &["R1"]),
        dclass("<x>", &["R1"]),
    ];
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn members_are_compared_under_the_names_the_list_itself_gives() {
    // the design renames R2 -> R9 and MID -> CENTRE; the classes list the new names
    let (mut d, mut b) = with_classes();
    run_all(&d, &mut b);
    let mid = b.net("MID");
    let power = b
        .board()
        .net_classes()
        .iter()
        .find(|c| c.name == "Power")
        .unwrap()
        .id;
    b.net_class_mut(power).unwrap().nets.push(mid);
    d.components[1].designator = "R9".into();
    d.components[1].source_designator = "R9".into();
    for c in &mut d.components {
        for p in &mut c.pins {
            if p.1.as_deref() == Some("MID") {
                p.1 = Some("CENTRE".into());
            }
        }
    }
    d.classes.component_classes = vec![dclass("Filter", &["R1", "R9"])];
    d.classes.net_classes = vec![dclass("Power", &["CENTRE", "VIN"])];
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Change Component Designators: R2 -> R9",
            "Change Net Names: MID -> CENTRE"
        ]
    );
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let cc = b
        .board()
        .component_classes()
        .iter()
        .find(|c| c.name == "Filter")
        .unwrap()
        .clone();
    assert_eq!(
        cc.members,
        ["R1", "R9"],
        "the class follows the renamed component"
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn two_components_swapping_designators_keep_their_classes() {
    let (mut d, mut b) = in_sync();
    b.add_component_class("A", vec!["R1".into()], false);
    b.add_component_class("B", vec!["R2".into()], false);
    d.components[0].designator = "R2".into();
    d.components[1].designator = "R1".into();
    for c in &mut d.components {
        c.source_designator = c.designator.clone();
    }
    d.components.swap(0, 1);
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let m = |n: &str| {
        b.board()
            .component_classes()
            .iter()
            .find(|c| c.name == n)
            .unwrap()
            .members
            .clone()
    };
    assert_eq!(
        (m("A"), m("B")),
        (vec!["R2".to_string()], vec!["R1".to_string()])
    );
}

#[test]
fn a_pair_is_matched_by_its_nets_then_by_its_name() {
    let (mut d, mut b) = with_classes();
    d.classes.diff_pair_classes.clear();
    d.classes.component_classes.clear();
    d.classes.net_classes.clear();
    // same nets under another name: the board's name stays (pairs are renamed on the board only)
    let (p, n, mid) = (b.net("D_P"), b.net("D_N"), b.net("MID"));
    let own = b.add_diff_pair("USB", p, n);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // a pair class of the design then lists the pair under the board's name
    d.classes.diff_pair_classes = vec![dclass("Fast", &["D"])];
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        [
            "Add Differential Pair Classes: Fast",
            "Add Differential Pair Class Members: USB to Fast"
        ]
    );
    d.classes.diff_pair_classes.clear();
    // same name, other nets (also: polarity exchanged) -> the pair's nets change
    b.remove(own);
    let own = b.add_diff_pair("D", n, mid);
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(rows(&l), ["Change Differential Pairs: D: nets D_P, D_N"]);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let x = b.board().diff_pairs().get(own).unwrap();
    assert_eq!((x.positive, x.negative), (p, n));
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_pair_cannot_take_a_net_of_another_pair_or_an_unknown_net() {
    let (mut d, mut b) = with_classes();
    d.classes.diff_pair_classes.clear();
    d.classes.component_classes.clear();
    d.classes.net_classes.clear();
    let (p, mid) = (b.net("D_P"), b.net("MID"));
    b.add_diff_pair("Other", p, mid);
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(
        l.changes[0].check,
        Some(Err("net D_P is in differential pair Other already".into()))
    );
    d.classes.diff_pairs[0].negative = "NOWHERE".into();
    d.classes.diff_pairs[0].positive = "VIN".into();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(l.changes[0].check, Some(Err("unknown net NOWHERE".into())));
}

#[test]
fn class_members_wait_for_the_components_and_nets_the_same_list_adds() {
    // first transfer onto an empty board: everything in ONE list, validated on the board as it will be (KB-0296)
    let (d, _) = with_classes();
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let id = |text: &str| {
        l.changes
            .iter()
            .find(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()) == text)
            .unwrap_or_else(|| panic!("no row {text}"))
            .id
    };
    let member = l
        .get(id("Add Component Class Members: R1 to Filter"))
        .unwrap();
    assert!(member
        .depends_on
        .contains(&id("Add Components: R1 (R0603)")));
    let member = l.get(id("Add Net Class Members: VIN to Power")).unwrap();
    assert!(member.depends_on.contains(&id("Add Nets: VIN")));
    let pair = l.get(id("Add Differential Pairs: D (D_P, D_N)")).unwrap();
    assert!(
        pair.depends_on.contains(&id("Add Nets: D_P"))
            && pair.depends_on.contains(&id("Add Nets: D_N"))
    );
    let n = l.changes.len();
    assert_eq!(
        execute(&mut l, &d, &mut b, &lib(), &Placement::default()),
        n
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_pair_goes_before_a_net_the_list_removes_and_leaves_its_class() {
    let (mut d, mut b) = with_classes();
    run_all(&d, &mut b);
    // J1 leaves the design: its nets go, and with them the pair the board holds on them
    d.components.pop();
    d.classes.diff_pairs.clear();
    d.classes.diff_pair_classes.clear();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let r = rows(&l);
    assert!(
        r.contains(&"Remove Differential Pairs: D".to_string()),
        "{r:?}"
    );
    let pair = l
        .changes
        .iter()
        .find(|c| matches!(c.kind, ChangeKind::RemoveDiffPair { .. }))
        .unwrap()
        .id;
    for c in l
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::RemoveNet { .. }))
    {
        assert!(c.depends_on.contains(&pair), "{:?}", c.kind);
    }
    for c in &mut l.changes {
        c.enabled = true; // the mass-removal guard opened the removal of 1 of 3 components enabled anyway
    }
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert!(b.board().diff_pairs().is_empty());
    assert!(b.board().diff_pair_classes()[0].members.is_empty());
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_class_member_that_names_nothing_on_the_board_is_no_difference() {
    // corpus: sheet classes of unchanged boards list a few designators no component has
    let (d, mut b) = with_classes();
    run_all(&d, &mut b);
    b.add_to_component_class("Filter", "R77");
    b.add_to_diff_pair_class("Fast", "GONE");
    let l = diff(&d, b.board(), &SyncOptions::default());
    assert!(l.is_empty(), "{:?}", rows(&l));
}

// ---- component parameters (QUEUE Q-054 phase 6) ----

fn params(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// The in-sync pair with parameter lists: R1 on the board keeps a list, R2 keeps none.
fn with_parameters() -> (Netlist, BoardBuilder) {
    let (mut d, mut b) = in_sync();
    d.components[0].parameters = params(&[
        ("Comment", "cR1"),
        ("Value", "10k"),
        ("Tolerance", "1%"),
        ("Note", "*"),
    ]);
    d.components[1].parameters = params(&[("Comment", "cR2"), ("Value", "22k")]);
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    b.component_mut(r1).unwrap().user_parameters =
        Some(params(&[("TOLERANCE", "1%"), ("Value", "10k")]));
    (d, b)
}

#[test]
fn parameters_in_line_with_the_sheet_make_no_row_and_a_board_component_without_a_list_never_gets_one(
) {
    let (d, b) = with_parameters();
    let l = diff(&d, b.board(), &SyncOptions::default());
    // R1: other order, other case of a name, no Comment, `*` = no parameter; R2: the board keeps no list
    assert!(l.is_empty(), "{:?}", rows(&l));
}

#[test]
fn changed_new_and_removed_parameters_are_one_row_per_component_and_hold_after_execute() {
    let (mut d, mut b) = with_parameters();
    d.components[0].parameters = params(&[
        ("Comment", "cR1"),
        ("Value", "4k7"),
        ("Rating", "0.1W"),
        ("tolerance", "1%"),
    ]);
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    b.component_mut(r1)
        .unwrap()
        .user_parameters
        .as_mut()
        .unwrap()
        .push(("Old".into(), "x".into()));
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(
        rows(&l),
        ["Change Component Parameters: R1: 1 changed (Value), 1 new (Rating), 1 removed (Old)"]
    );
    assert_eq!(l.changes[0].kind.action(), "Modify");
    assert_eq!(l.changes[0].probe, Some(Probe::BoardComponent(r1)));
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(l.changes[0].check, Some(Ok(())));
    assert_eq!(
        execute(&mut l, &d, &mut b, &lib(), &Placement::default()),
        1
    );
    // board order and spelling kept, the new name at the end
    assert_eq!(
        b.board().component(r1).unwrap().user_parameters,
        Some(params(&[
            ("TOLERANCE", "1%"),
            ("Value", "4k7"),
            ("Rating", "0.1W")
        ]))
    );
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert!(again.is_empty(), "{:?}", rows(&again));
    assert!(not_holding(&l, &again).is_empty());
}

#[test]
fn a_parameters_row_follows_a_designator_change_of_the_same_list() {
    let (mut d, mut b) = with_parameters();
    d.components[0].designator = "R7".into();
    d.components[0].source_designator = "R7".into();
    d.components[0].parameters = params(&[("Value", "4k7"), ("Tolerance", "1%")]);
    let l = run_all(&d, &mut b);
    assert_eq!(
        rows(&l),
        [
            "Change Component Designators: R1 -> R7",
            "Change Component Parameters: R7: 1 changed (Value)",
        ]
    );
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    let r7 = b.board().component_by_designator("R7").unwrap();
    assert_eq!(
        r7.user_parameters,
        Some(params(&[("TOLERANCE", "1%"), ("Value", "4k7")]))
    );
}

#[test]
fn a_component_the_list_adds_takes_the_parameters_of_its_sheet_component_where_the_board_keeps_lists(
) {
    let (mut d, mut b) = with_parameters();
    let mut r3 = dcomp(
        "R3",
        "\\CCC",
        "R0603",
        &[("1", Some("VIN")), ("2", Some("GND"))],
    );
    r3.parameters = params(&[("Comment", "cR3"), ("Value", "1k"), ("Note", "*")]);
    d.components.push(r3);
    let l = run_all(&d, &mut b);
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    let r3 = b.board().component_by_designator("R3").unwrap();
    assert_eq!(
        r3.user_parameters,
        Some(params(&[("Value", "1k"), ("Note", "")]))
    );
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert!(again.is_empty(), "{:?}", rows(&again));
    // a board without any list: the new component keeps none (nothing to compare later)
    let (d, _) = in_sync();
    let mut b = board();
    run_all(&d, &mut b);
    assert!(b
        .board()
        .components()
        .iter()
        .all(|c| c.user_parameters.is_none()));
}

#[test]
fn a_parameter_list_with_a_name_twice_fails_validation() {
    let (d, b) = with_parameters();
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    let mut l = ChangeList {
        changes: vec![Change {
            id: 1,
            kind: ChangeKind::ChangeParameters {
                board: r1,
                designator: "R1".into(),
                set: params(&[("Value", "1"), ("VALUE", "2")]),
                summary: String::new(),
            },
            enabled: true,
            depends_on: vec![],
            check: None,
            done: None,
            probe: None,
        }],
        ..Default::default()
    };
    validate(&mut l, &d, b.board(), &lib(), &Placement::default());
    assert_eq!(
        l.changes[0].check,
        Some(Err("parameter VALUE is listed twice".into()))
    );
}

#[test]
fn the_first_transfer_begins_parameter_lists_where_the_board_file_keeps_them() {
    let (mut d, _) = in_sync();
    d.components[0].parameters = params(&[("Comment", "cR1"), ("Value", "10k")]);
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let pl = Placement {
        parameter_lists: true,
        ..Default::default()
    };
    execute(&mut l, &d, &mut b, &lib(), &pl);
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    let nb = b.board();
    assert_eq!(
        nb.component_by_designator("R1").unwrap().user_parameters,
        Some(params(&[("Value", "10k")]))
    );
    assert_eq!(
        nb.component_by_designator("R2").unwrap().user_parameters,
        Some(Vec::new())
    );
    assert!(diff(&d, nb, &SyncOptions::default()).is_empty());
}

/// QUEUE Q-096 phase 5: a footprint's via comes without a net. One that sits on a pad of its component is copper
/// of that pad's net and follows it; a via beside the pads keeps no net; a via somebody gave another net is left
/// alone.
#[test]
fn a_via_of_a_footprint_on_a_pad_follows_the_net_of_that_pad() {
    let part = |n1: &str| {
        design(vec![dcomp(
            "U1",
            "\\UUU",
            "VIAPAD",
            &[("1", Some(n1)), ("2", Some("SIG"))],
        )])
    };
    let run = |d: &Netlist, b: &mut BoardBuilder| {
        let mut l = diff(d, b.board(), &SyncOptions::default());
        execute(&mut l, d, b, &lib(), &Placement::default());
        for c in &l.changes {
            assert_eq!(c.done, Some(Ok(())), "{:?} {:?}", c.kind, c.check);
        }
    };
    // (net of the via on pad 1, net of the via beside the pads) by name
    let nets = |b: &BoardBuilder| {
        let brd = b.board();
        let u1 = brd.component_by_designator("U1").unwrap();
        let pad1 = brd.pads_of(u1.id).find(|p| p.name == "1").unwrap().position;
        let parts = brd.component_parts(u1.id);
        assert_eq!(parts.vias.len(), 2, "the vias came with the footprint");
        let name = |on: bool| {
            let v = parts
                .vias
                .iter()
                .find(|v| (v.position == pad1) == on)
                .unwrap();
            assert_eq!(v.component, Some(u1.id));
            brd.net_name(v.net).map(String::from)
        };
        (name(true), name(false))
    };
    let mut b = board();
    run(&part("GND"), &mut b);
    assert_eq!(nets(&b), (Some("GND".into()), None));
    // the pin moves to another net: the via on its pad goes with it
    run(&part("VCC"), &mut b);
    assert_eq!(nets(&b), (Some("VCC".into()), None));
    // a second comparison finds nothing to do
    assert!(diff(&part("VCC"), b.board(), &SyncOptions::default())
        .changes
        .is_empty());
    // the via gets another net by hand: the next change of the pad's net leaves it alone
    let sig = b.board().net_by_name("SIG").unwrap().id;
    let u1 = b.board().component_by_designator("U1").unwrap().id;
    let pad1 = b
        .board()
        .pads_of(u1)
        .find(|p| p.name == "1")
        .unwrap()
        .position;
    let via = b
        .board()
        .component_parts(u1)
        .vias
        .iter()
        .find(|v| v.position == pad1)
        .unwrap()
        .id;
    b.via_mut(via).unwrap().net = Some(sig);
    run(&part("GND"), &mut b);
    assert_eq!(nets(&b), (Some("SIG".into()), None));
}

/// A library whose footprints come from a damaged file: pad 2 is at the end of the coordinate range.
struct DamagedLib(i64);
impl FootprintSource for DamagedLib {
    fn find(&self, name: &str, library: &str) -> Result<Footprint, String> {
        let mut fp = lib().find(name, library)?;
        fp.parts.pads[1].position.x = self.0;
        Ok(fp)
    }
}

const OUTSIDE: [i64; 4] = [
    i64::MIN,
    i64::MAX,
    tr_model::bounds::LIMIT + 1,
    -tr_model::bounds::LIMIT - 1,
];

/// What is on the board: designator, footprint, place.
fn placed(b: &BoardBuilder) -> Vec<(String, String, Point)> {
    let c = b.board().components().iter();
    c.map(|c| (c.designator.clone(), c.footprint.clone(), c.position))
        .collect()
}

/// QUEUE Q-434: a footprint with a place outside the range is an error of its row; the other rows run.
#[test]
fn a_damaged_footprint_is_an_error_of_its_row_and_is_not_placed() {
    for v in OUTSIDE {
        // added
        let (d, _) = in_sync();
        let mut b = board();
        let mut l = diff(&d, b.board(), &SyncOptions::default());
        execute(&mut l, &d, &mut b, &DamagedLib(v), &Placement::default());
        let said = |l: &ChangeList| {
            l.changes
                .iter()
                .filter_map(|c| c.check.clone()?.err())
                .filter(|e| e.contains("outside the coordinate range"))
                .count()
        };
        assert_eq!(said(&l), 2, "{v}: {l:?}");
        assert_eq!(placed(&b), [], "{v}");
        // changed
        let (mut d, mut b) = in_sync();
        d.components[0].footprint = "R0805".into();
        let before = placed(&b);
        let mut l = diff(&d, b.board(), &SyncOptions::default());
        execute(&mut l, &d, &mut b, &DamagedLib(v), &Placement::default());
        assert_eq!(said(&l), 1, "{v}: {l:?}");
        assert_eq!(placed(&b), before, "{v}");
    }
}

/// A component of the board that lies outside the range keeps its footprint, and the row says why.
#[test]
fn the_footprint_of_a_component_outside_the_range_is_not_changed() {
    for v in OUTSIDE {
        let (mut d, mut b) = in_sync();
        d.components[0].footprint = "R0805".into();
        let id = b.board().component_by_designator("R1").unwrap().id;
        b.component_mut(id).unwrap().position = Point::new(v, v);
        let before = placed(&b);
        let l = run_all(&d, &mut b);
        assert!(
            l.changes
                .iter()
                .filter_map(|c| c.check.clone()?.err())
                .any(|e| e == "the place of R1 on the board is outside the coordinate range"),
            "{v}: {l:?}"
        );
        assert_eq!(placed(&b), before, "{v}");
        assert!(Footprint::from_board(b.board(), id).is_none(), "{v}");
        // the comparison of two boards says that it moved
        let (_, other) = in_sync();
        assert_eq!(tr_conn::physical::boards(b.board(), other.board()).len(), 1);
    }
}

/// With a damaged board outline new parts are placed as on a board without one.
#[test]
fn new_parts_beside_a_damaged_outline_go_where_they_go_without_one() {
    let (d, _) = in_sync();
    let place = |outline: Option<i64>| {
        let mut b = Board::builder(2, mm(1.6));
        if let Some(v) = outline {
            let ring = [Point::ORIGIN, Point::new(v, 0), Point::new(0, v)];
            b.outline(tr_model::Contour::from_points(ring));
        }
        run_all(&d, &mut b);
        placed(&b)
    };
    let without = place(None);
    assert_eq!(without.len(), 2);
    for v in OUTSIDE {
        assert_eq!(place(Some(v)), without, "{v}");
    }
}

/// Two sheet nets of one name (a net label the scope keeps on its sheet): on the board they would be one, so no pin is
/// moved. The rest of the list is done.
#[test]
fn pins_of_two_nets_of_one_name_are_not_joined_on_the_board() {
    let net = |name: &str, des: &str, sheet: &str| tr_conn::Net {
        name: name.into(),
        named: true,
        pins: vec![tr_conn::PinRef {
            designator: des.into(),
            pin: "1".into(),
            name: String::new(),
            sheet: sheet.into(),
            electrical: None,
            object: None,
        }],
        identifiers: Vec::new(),
        no_erc: false,
    };
    let mut d = design(vec![
        dcomp("R1", "\\A", "RES", &[("1", Some("LBL")), ("2", Some("X"))]),
        dcomp("R2", "\\B", "RES", &[("1", Some("LBL")), ("2", Some("X"))]),
    ]);
    d.nets = vec![net("LBL", "R1", "A.SchDoc"), net("LBL", "R2", "B.SchDoc")];
    // R1-1 and R2-1 are two nets on the board; the second pins have none yet
    let mut b = Board::builder(2, mm(1.6));
    let r1 = bcomp(
        &mut b,
        "R1",
        "\\A",
        "RES",
        (0.0, 0.0),
        &[("1", Some("OLD1")), ("2", None)],
    );
    let r2 = bcomp(
        &mut b,
        "R2",
        "\\B",
        "RES",
        (5.0, 0.0),
        &[("1", Some("OLD2")), ("2", None)],
    );
    let before = b.build();
    let mut list = diff(&d, &before, &SyncOptions::default());
    let mut b = BoardBuilder::from_board(before);
    let done = execute(&mut list, &d, &mut b, &Lib(vec![]), &Placement::default());
    assert!(done > 0);
    let after = b.build();
    let of = |c: ComponentId, pin: &str| after.pads_of(c).find(|p| p.name == pin).unwrap().net;
    assert!(
        of(r1, "1").is_some() && of(r2, "1").is_some(),
        "no pin loses its net"
    );
    assert_ne!(of(r1, "1"), of(r2, "1"), "{list:?}");
    assert!(of(r1, "2").is_some() && of(r1, "2") == of(r2, "2"));
    let refused: Vec<&String> = list
        .changes
        .iter()
        .filter_map(|c| c.check.as_ref()?.as_ref().err())
        .collect();
    let said = "LBL: 2 separate nets have this name – A.SchDoc (R1-1), B.SchDoc (R2-1);";
    assert!(refused.iter().any(|why| why.starts_with(said)));
    // the old nets keep their pins, so their removal waits
    for why in refused {
        assert!(
            why.starts_with(said) || why.starts_with("needs change #"),
            "{why}"
        );
    }
}

/// The same with a part that is removed while another takes its designator: only the pin of the part that stays keeps its
/// net.
#[test]
fn a_removed_part_gives_up_its_net_when_its_designator_goes_to_a_net_name_of_two_nets() {
    let net = |des: &str, sheet: &str| tr_conn::Net {
        name: "LBL".into(),
        named: true,
        pins: vec![tr_conn::PinRef {
            designator: des.into(),
            pin: "1".into(),
            name: String::new(),
            sheet: sheet.into(),
            electrical: None,
            object: None,
        }],
        identifiers: Vec::new(),
        no_erc: false,
    };
    let mut d = design(vec![
        dcomp("R1", "\\B", "RES", &[("1", Some("LBL"))]),
        dcomp("R2", "\\C", "RES", &[("1", Some("LBL"))]),
    ]);
    d.nets = vec![net("R1", "A.SchDoc"), net("R2", "B.SchDoc")];
    let mut b = Board::builder(2, mm(1.6));
    bcomp(
        &mut b,
        "R1",
        "\\A",
        "RES",
        (0.0, 0.0),
        &[("1", Some("GONE"))],
    );
    let r5 = bcomp(
        &mut b,
        "R5",
        "\\B",
        "RES",
        (5.0, 0.0),
        &[("1", Some("STAYS"))],
    );
    bcomp(
        &mut b,
        "R2",
        "\\C",
        "RES",
        (9.0, 0.0),
        &[("1", Some("LBL"))],
    );
    let before = b.build();
    let mut list = diff(&d, &before, &SyncOptions::default());
    let mut b = BoardBuilder::from_board(before);
    execute(&mut list, &d, &mut b, &Lib(vec![]), &Placement::default());
    let after = b.build();
    assert_eq!(after.component(r5).unwrap().designator, "R1");
    assert!(after.net_by_name("GONE").is_none(), "{list:?}");
    let stays = after.net_by_name("STAYS").unwrap().id;
    assert_eq!(after.pads_of(r5).next().unwrap().net, Some(stays));
}

/// PR 200 r1-1: a member the board has no net for is kept by its name; taking it out of the design's class takes it
/// out of the board's class too, so that a later net of that name does not join the class.
#[test]
fn a_member_without_a_net_leaves_the_class_with_the_design() {
    let design = |members: &[&str]| {
        let mut d = Netlist::default();
        d.classes.net_classes.push(dclass("Power", members));
        // a design of one sheet; the classes of a larger one do not tell which members have no net
        d.classes.lists_absent = true;
        d
    };
    let mut b = Board::builder(2, mm(1.6));
    let l = run_all(&design(&["FUTURE"]), &mut b);
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    let power = |b: &BoardBuilder| {
        let mut all = b.board().net_classes().iter();
        all.find(|c| c.name == "Power").unwrap().clone()
    };
    assert_eq!(power(&b).absent, ["FUTURE"]);

    let gone = design(&[]);
    let l = diff(&gone, b.board(), &SyncOptions::default());
    let rows: Vec<_> = l.changes.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        rows,
        [ChangeKind::RemoveClassMember {
            kind: ClassKind::Net,
            class: "Power".into(),
            member: "FUTURE".into(),
        }]
    );
    let l = run_all(&gone, &mut b);
    assert!(l.changes.iter().all(|c| c.done == Some(Ok(()))), "{l:?}");
    assert!(power(&b).absent.is_empty());
    assert!(diff(&gone, b.board(), &SyncOptions::default())
        .changes
        .is_empty());
    let n = b.net("FUTURE");
    assert!(
        !power(&b).nets.contains(&n),
        "a removed member caught a later net"
    );
}
