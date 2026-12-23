//! QUEUE Q-018 (P-schematic-0061, P-schematic-0057): auto-junctions follow the edits inside the same undo step, the
//! "Break Wires At Autojunctions" option cuts the through wire, junction-aware delete removes the dot and merges the
//! two remaining collinear wires, manual (Locked) junctions are never touched.
use tr_edit::junctions::is_manual;
use tr_edit::SheetEditor;
use tr_io_refeda::schdoc::new;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn p(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

fn empty() -> Sheet {
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet)],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn junctions(ed: &SheetEditor) -> Vec<(Point, bool)> {
    ed.sheet
        .live()
        .filter(|o| o.kind == SchKind::Junction)
        .map(|o| (o.location, is_manual(o)))
        .collect()
}

fn wires(ed: &SheetEditor) -> Vec<Vec<Point>> {
    let mut v: Vec<Vec<Point>> = ed
        .sheet
        .live()
        .filter(|o| o.kind == SchKind::Wire)
        .map(|o| o.points.clone())
        .collect();
    v.sort();
    v
}

#[test]
fn a_t_joint_gets_an_auto_junction_in_the_same_undo_step() {
    let mut ed = SheetEditor::new(empty());
    ed.add(new::wire(&[p(0.0, 0.0), p(1000.0, 0.0)]), "Place Wire");
    assert!(junctions(&ed).is_empty());
    // a crossing is not a connection: no junction
    ed.add(
        new::wire(&[p(300.0, -300.0), p(300.0, 300.0)]),
        "Place Wire",
    );
    assert!(junctions(&ed).is_empty(), "plain crossing");
    // a wire ending on the middle of another = T
    let depth = ed.undo_depth();
    ed.add(new::wire(&[p(500.0, 0.0), p(500.0, 400.0)]), "Place Wire");
    assert_eq!(ed.undo_depth(), depth + 1, "one undo step");
    assert_eq!(
        junctions(&ed),
        vec![(p(500.0, 0.0), false)],
        "auto-junction"
    );
    // the through wire is NOT cut (option off)
    assert_eq!(wires(&ed).len(), 3);
    assert!(ed.undo());
    assert!(junctions(&ed).is_empty(), "undo removes wire and junction");
    assert!(ed.redo());
    assert_eq!(junctions(&ed).len(), 1);
}

#[test]
fn break_wires_cuts_and_delete_merges_back() {
    let mut ed = SheetEditor::new(empty());
    ed.break_wires = true;
    ed.add(new::wire(&[p(0.0, 0.0), p(1000.0, 0.0)]), "Place Wire");
    let stub = ed.add(new::wire(&[p(500.0, 0.0), p(500.0, 400.0)]), "Place Wire");
    assert_eq!(junctions(&ed), vec![(p(500.0, 0.0), false)]);
    assert_eq!(
        wires(&ed),
        vec![
            vec![p(0.0, 0.0), p(500.0, 0.0)],
            vec![p(500.0, 0.0), p(500.0, 400.0)],
            vec![p(500.0, 0.0), p(1000.0, 0.0)],
        ],
        "the through wire is cut at the junction"
    );
    // junction-aware delete: the stub goes, the junction goes, the two halves become one wire again
    ed.delete(&[stub], "Delete");
    assert!(junctions(&ed).is_empty());
    assert_eq!(wires(&ed), vec![vec![p(0.0, 0.0), p(1000.0, 0.0)]]);
    assert!(ed.undo());
    assert_eq!(wires(&ed).len(), 3, "undo restores the cut state");
    assert_eq!(junctions(&ed).len(), 1);
}

#[test]
fn a_wire_through_a_pin_end_gets_a_junction() {
    let mut s = empty();
    let comp = SchObject::new(SchId(1), SchKind::Component);
    let mut pin = SchObject::new(SchId(2), SchKind::Pin);
    pin.owner = Some(SchId(1));
    pin.location = p(500.0, 300.0);
    pin.orientation = 3; // pointing down: end at 500,200
    pin.pin_length = mil(100.0);
    s.objects.push(comp);
    s.objects.push(pin);
    let mut ed = SheetEditor::new(s);
    ed.add(new::wire(&[p(0.0, 200.0), p(1000.0, 200.0)]), "Place Wire");
    assert_eq!(
        junctions(&ed),
        vec![(p(500.0, 200.0), false)],
        "pin end on the wire"
    );
    // a wire END on a pin end is a plain connection (2): no junction
    let mut ed2 = SheetEditor::new(ed.sheet.clone());
    ed2.add(new::wire(&[p(500.0, 200.0), p(500.0, 0.0)]), "Place Wire");
    assert_eq!(junctions(&ed2).len(), 1, "still only the first one");
}

#[test]
fn manual_junctions_stay_and_a_drag_removes_a_stale_auto_junction() {
    let mut ed = SheetEditor::new(empty());
    // a manual junction on a corner (2 connections) stays
    ed.add(new::junction(p(2000.0, 2000.0)), "Place Junction");
    ed.add(
        new::wire(&[p(2000.0, 1500.0), p(2000.0, 2000.0), p(2500.0, 2000.0)]),
        "Place Wire",
    );
    assert_eq!(junctions(&ed), vec![(p(2000.0, 2000.0), true)]);
    // T joint, then drag the stub away along x: the junction moves with the T
    ed.add(new::wire(&[p(0.0, 0.0), p(1000.0, 0.0)]), "Place Wire");
    let stub = ed.add(new::wire(&[p(500.0, 0.0), p(500.0, 400.0)]), "Place Wire");
    assert!(junctions(&ed).contains(&(p(500.0, 0.0), false)));
    ed.drag_begin(&[stub], "Move");
    ed.drag_to(p(0.0, 200.0));
    ed.drag_end();
    // the stub now floats at y 200..600: no T any more
    assert_eq!(
        junctions(&ed),
        vec![(p(2000.0, 2000.0), true)],
        "stale auto-junction removed, manual kept"
    );
    assert!(ed.undo());
    assert!(junctions(&ed).contains(&(p(500.0, 0.0), false)));
}
