//! QUEUE Q-033 (P-schematic-0283): the electrical grid while dragging placed objects and for the paste handle – a
//! dragged hot spot snaps onto a hot spot of an object that stays, as an object being placed does (Q-016).
use tr_edit::{clip_hotspots, SheetEditor};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o
}

/// Component (0, part 1 shown) with a pin of part 1 (end 200,100 mil) and a pin of part 2 (end 200,300 – hidden), a
/// wire (3) 1000,1000 → 1000,1500 → 1730,1500, a net label (4) at 2000,2000 and one (5) at 1000,1990.
fn editor() -> SheetEditor {
    let mut c = obj(0, SchKind::Component, Point::mil(100.0, 100.0));
    c.current_part = 1;
    c.part_count = 3;
    let mut objects = vec![c];
    for (id, part, y) in [(1, 1, 100.0), (2, 2, 300.0)] {
        let mut pin = obj(id, SchKind::Pin, Point::mil(100.0, y));
        pin.owner = Some(SchId(0));
        pin.owner_part = part;
        pin.pin_length = mil(100.0);
        objects.push(pin);
    }
    let mut w = obj(3, SchKind::Wire, Point::ORIGIN);
    w.points = vec![
        Point::mil(1000.0, 1000.0),
        Point::mil(1000.0, 1500.0),
        Point::mil(1730.0, 1500.0),
    ];
    objects.push(w);
    objects.push(obj(4, SchKind::NetLabel, Point::mil(2000.0, 2000.0)));
    objects.push(obj(5, SchKind::NetLabel, Point::mil(1000.0, 1990.0)));
    SheetEditor::new(Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(10.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    })
}

#[test]
fn a_dragged_net_label_snaps_onto_a_wire_end_in_range() {
    let mut ed = editor();
    assert_eq!(
        ed.drag_hotspot_snap(Point::ORIGIN, mil(40.0)),
        None,
        "no drag"
    );
    ed.drag_begin(&[SchId(4)], "Move");
    // label at 1760,1520: 36 mil from the off-grid wire end 1730,1500 → the delta puts it there
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(-240.0, -480.0), mil(40.0)),
        Some((Point::mil(-270.0, -500.0), Point::mil(1730.0, 1500.0)))
    );
    // out of range, or the electrical grid range 0 → the snap grid applies
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(100.0, 100.0), mil(40.0)),
        None
    );
    assert_eq!(ed.drag_hotspot_snap(Point::mil(-240.0, -480.0), 0), None);
    // the label does not snap onto where it started (its own hot spot travels with it)
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(10.0, 10.0), mil(40.0)),
        None
    );
    let (d, _) = ed
        .drag_hotspot_snap(Point::mil(-240.0, -480.0), mil(40.0))
        .unwrap();
    ed.drag_to(d);
    ed.drag_end();
    assert_eq!(ed.sheet.objects[4].location, Point::mil(1730.0, 1500.0));
}

#[test]
fn a_dragged_part_snaps_by_the_pin_ends_of_its_shown_part_only() {
    let mut ed = editor();
    ed.drag_begin(&[SchId(0)], "Move");
    // pin 1 end 200,100 → 1000,1480: 20 mil from the wire corner
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(800.0, 1380.0), mil(40.0)),
        Some((Point::mil(800.0, 1400.0), Point::mil(1000.0, 1500.0)))
    );
    // the hidden part's pin end (200,300) would land 20 mil from the corner – it does not count
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(800.0, 1180.0), mil(40.0)),
        None
    );
}

#[test]
fn a_dragged_wire_vertex_snaps_and_its_own_other_vertices_stay_targets() {
    let mut ed = editor();
    ed.drag_vertices_begin(SchId(3), &[2], "Move");
    // vertex 1730,1500 → 1980,1980: 28 mil from the net label
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(250.0, 480.0), mil(40.0)),
        Some((Point::mil(270.0, 500.0), Point::mil(2000.0, 2000.0)))
    );
    ed.drag_end();
    // a dragged horizontal segment follows y only: a hot spot on the vertical line of one of its vertices counts
    let mut ed = editor();
    ed.drag_vertices_begin(SchId(3), &[1, 2], "Move");
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(15.0, 470.0), mil(40.0)),
        Some((Point::mil(0.0, 490.0), Point::mil(1000.0, 1990.0)))
    );
    // the label 2000,2000 is off both vertical lines (x 1000 / 1730) → no snap near it
    assert_eq!(
        ed.drag_hotspot_snap(Point::mil(0.0, 300.0), mil(40.0)),
        None
    );
}

#[test]
fn the_paste_handle_snaps_by_the_hot_spots_of_the_clip() {
    let ed = editor();
    let clip = ed.copy(&[SchId(0)]);
    assert_eq!(clip_hotspots(&clip), vec![Point::mil(200.0, 100.0)]);
    let clip = ed.copy(&[SchId(3), SchId(4)]);
    assert_eq!(clip_hotspots(&clip).len(), 4);
}
