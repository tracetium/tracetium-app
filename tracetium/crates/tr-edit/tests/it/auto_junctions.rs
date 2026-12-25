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

/// The measured rule (reference tool 26.10.1): the same table for wires, buses and signal harnesses, but only a wire
/// gets a record.
#[test]
fn wires_and_buses_have_dots_at_the_same_places() {
    let o = p(500.0, 500.0);
    let (w, e, n, s) = (
        p(0.0, 500.0),
        p(900.0, 500.0),
        p(500.0, 900.0),
        p(500.0, 0.0),
    );
    let table: [(&str, Vec<Vec<Point>>, bool); 9] = [
        ("an end on a line", vec![vec![w, e], vec![o, n]], true),
        (
            "an end on a corner point of a line",
            vec![vec![w, o, e], vec![o, n]],
            true,
        ),
        ("a crossing", vec![vec![w, e], vec![s, n]], false),
        (
            "a crossing, both with a vertex",
            vec![vec![w, o, e], vec![s, o, n]],
            true,
        ),
        ("three ends", vec![vec![w, o], vec![o, e], vec![o, n]], true),
        (
            "four ends",
            vec![vec![w, o], vec![o, e], vec![o, n], vec![o, s]],
            true,
        ),
        ("two ends in a line", vec![vec![w, o], vec![o, e]], false),
        ("a corner and an end", vec![vec![w, o, n], vec![o, e]], true),
        ("a corner", vec![vec![w, o, n]], false),
    ];
    for (what, lines, dot) in table {
        for bus in [false, true] {
            let mut ed = SheetEditor::new(empty());
            for l in &lines {
                let line = if bus { new::bus(l) } else { new::wire(l) };
                ed.add(line, "Place");
            }
            let drawn = tr_model::line_dots::line_dots(&ed.sheet);
            let drawn: Vec<Point> = drawn.into_iter().map(|d| d.0).collect();
            let want = if dot { vec![o] } else { vec![] };
            let stored: Vec<Point> = junctions(&ed).into_iter().map(|j| j.0).collect();
            let none = Vec::new();
            let (records, extra) = if bus { (&none, &want) } else { (&want, &none) };
            assert_eq!((&stored, &drawn), (records, extra), "{what}, bus {bus}");
        }
    }
}

#[test]
fn a_kicad_sheet_keeps_a_record_for_a_dot_on_a_bus() {
    let mut sheet = empty();
    sheet.file_name = "t.kicad_sch".into();
    let mut ed = SheetEditor::new(sheet);
    ed.add(new::bus(&[p(0.0, 0.0), p(1000.0, 0.0)]), "Place Bus");
    let stub = ed.add(new::bus(&[p(500.0, 0.0), p(500.0, 400.0)]), "Place Bus");
    assert_eq!(junctions(&ed), [(p(500.0, 0.0), false)]);
    assert!(tr_model::line_dots::line_dots(&ed.sheet).is_empty());
    ed.delete(&[stub], "Delete");
    assert!(junctions(&ed).is_empty());
}

/// Without a record to remove, the two halves of a cut bus still become one again, and a record an older version saved
/// on a bus goes with its joint.
#[test]
fn a_cut_bus_is_joined_again_and_an_old_record_goes() {
    let buses = |ed: &SheetEditor| ed.sheet.of_kind(SchKind::Bus).count();
    let mut ed = SheetEditor::new(empty());
    ed.break_wires = true;
    ed.add(new::bus(&[p(0.0, 0.0), p(1000.0, 0.0)]), "Place Bus");
    let stub = ed.add(new::bus(&[p(500.0, 0.0), p(500.0, 400.0)]), "Place Bus");
    assert_eq!((buses(&ed), junctions(&ed).len()), (3, 0));
    ed.delete(&[stub], "Delete");
    assert_eq!(buses(&ed), 1);
    assert!(ed.undo());
    assert_eq!(buses(&ed), 3);

    let mut sheet = ed.sheet.clone();
    let mut old = tr_edit::junctions::auto_junction(p(500.0, 0.0));
    old.id = SchId(sheet.objects.len() as u32);
    sheet.objects.push(old);
    // the dot of the bus lies over the record: the same place and colour, and it is not smaller
    let dots = tr_model::line_dots::line_dots(&sheet);
    let sizes = tr_model::line_dots::JunctionSizes::new(&sheet);
    let record = sizes.diameter(sheet.objects.last().unwrap());
    assert!(matches!(dots[..], [(at, size)] if at == p(500.0, 0.0) && size >= record));
    let mut ed = SheetEditor::new(sheet);
    ed.delete(&[stub], "Delete");
    assert!(junctions(&ed).is_empty());
}
