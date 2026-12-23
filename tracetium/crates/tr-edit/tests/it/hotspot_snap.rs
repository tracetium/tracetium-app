//! QUEUE Q-016 (P-schematic-0036, P-schematic-0283): electrical grid – hot spots of a sheet and the snap of an object
//! being placed onto them.
use tr_edit::{electrical_hotspots, hotspot_snap};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o
}

/// Component (0, two parts, part 1 shown) with a pin of part 1 (end at 200,100 mil) and a pin of part 2 (end at
/// 200,300 – hidden), a wire (3) with a corner, a net label (4), a deleted power port (5).
fn sheet() -> Sheet {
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
    let mut gone = obj(5, SchKind::PowerPort, Point::mil(3000.0, 3000.0));
    gone.deleted = true;
    objects.push(gone);
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

#[test]
fn hotspots_are_shown_pin_ends_vertices_and_labels() {
    let h = electrical_hotspots(&sheet());
    assert!(
        h.contains(&Point::mil(200.0, 100.0)),
        "pin end of the shown part"
    );
    assert!(
        !h.contains(&Point::mil(200.0, 300.0)),
        "pin of the hidden part"
    );
    assert!(h.contains(&Point::mil(1000.0, 1500.0)), "wire corner");
    assert!(
        h.contains(&Point::mil(1730.0, 1500.0)),
        "wire end off the grid"
    );
    assert!(h.contains(&Point::mil(2000.0, 2000.0)), "net label");
    assert!(!h.contains(&Point::mil(3000.0, 3000.0)), "deleted object");
    assert_eq!(h.len(), 5);
}

#[test]
fn cursor_snaps_to_the_nearest_hotspot_in_range() {
    let h = electrical_hotspots(&sheet());
    let o = [Point::ORIGIN];
    // 30 mil from the off-grid wire end, range 40 mil → onto the wire end (the 100 mil grid would give 1700,1500)
    assert_eq!(
        hotspot_snap(&h, Point::mil(1760.0, 1500.0), &o, mil(40.0)),
        Some((Point::mil(1730.0, 1500.0), Point::mil(1730.0, 1500.0)))
    );
    // out of range → no snap (the snap grid applies)
    assert_eq!(
        hotspot_snap(&h, Point::mil(1790.0, 1500.0), &o, mil(40.0)),
        None
    );
    // diagonal distance counts (30,30 mil = 42 mil > 40)
    assert_eq!(
        hotspot_snap(&h, Point::mil(2030.0, 2030.0), &o, mil(40.0)),
        None
    );
    assert!(hotspot_snap(&h, Point::mil(2030.0, 2030.0), &o, mil(50.0)).is_some());
    // electrical grid off / range 0 → never
    assert_eq!(hotspot_snap(&h, Point::mil(2000.0, 2000.0), &o, 0), None);
    // the nearer of two hot spots wins
    let two = [Point::mil(0.0, 0.0), Point::mil(50.0, 0.0)];
    assert_eq!(
        hotspot_snap(&two, Point::mil(30.0, 0.0), &o, mil(40.0)).map(|x| x.1),
        Some(Point::mil(50.0, 0.0))
    );
}

#[test]
fn part_on_the_cursor_snaps_by_its_pin_ends() {
    let h = electrical_hotspots(&sheet());
    // a part whose pin ends sit 300 mil left and right of the cursor: the right pin end lands 20 mil from the net
    // label → the cursor moves so that pin end sits on the label
    let moving = [Point::mil(-300.0, 0.0), Point::mil(300.0, 0.0)];
    let raw = Point::mil(1720.0, 2000.0);
    assert_eq!(
        hotspot_snap(&h, raw, &moving, mil(40.0)),
        Some((Point::mil(1700.0, 2000.0), Point::mil(2000.0, 2000.0)))
    );
}
