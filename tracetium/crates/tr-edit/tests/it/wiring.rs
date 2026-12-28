//! P-schematic-0054: wire placement modes 90 / 45 / Any Angle / Auto Wire, the Start / End sub-mode and
//! Backspace = undo the last segment.
use std::time::Duration;
use tr_edit::wiring::{auto_route, click_points, corner, ends_line, undo_segment, WireMode};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o
}

fn p(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

/// A component (0) with a body rectangle 1000,800 – 1400,1200 mil and a pin on its left (end at 900,1000) and an
/// existing wire 0,1600 – 2000,1600.
fn sheet() -> Sheet {
    let c = obj(0, SchKind::Component, p(1000.0, 800.0));
    let mut body = obj(1, SchKind::Rectangle, p(1000.0, 800.0));
    body.owner = Some(SchId(0));
    body.corner = Some(p(1400.0, 1200.0));
    let mut pin = obj(2, SchKind::Pin, p(1000.0, 1000.0));
    pin.owner = Some(SchId(0));
    pin.orientation = 2; // pointing left: end at 900,1000
    pin.pin_length = mil(100.0);
    let mut w = obj(3, SchKind::Wire, Point::ORIGIN);
    w.points = vec![p(0.0, 1600.0), p(2000.0, 1600.0)];
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![c, body, pin, w],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

const T: Duration = Duration::from_secs(3);

#[test]
fn ninety_degree_start_and_end_put_the_corner_first_or_last() {
    let s = sheet();
    let (a, b) = (p(100.0, 100.0), p(400.0, 300.0));
    assert_eq!(
        click_points(WireMode::Ortho90, false, a, b, &s, T),
        vec![p(400.0, 100.0), b],
        "Start: horizontal first"
    );
    assert_eq!(
        click_points(WireMode::Ortho90, true, a, b, &s, T),
        vec![p(100.0, 300.0), b],
        "End: vertical first"
    );
    // straight: no corner
    assert_eq!(
        click_points(WireMode::Ortho90, false, a, p(100.0, 700.0), &s, T),
        vec![p(100.0, 700.0)]
    );
}

#[test]
fn forty_five_degree_start_and_end() {
    let s = sheet();
    let (a, b) = (p(100.0, 100.0), p(600.0, 300.0));
    // Start: orthogonal 300 then 45° 200 × 200
    assert_eq!(
        click_points(WireMode::Diag45, false, a, b, &s, T),
        vec![p(400.0, 100.0), b]
    );
    // End: 45° first (200 × 200), orthogonal last
    assert_eq!(
        click_points(WireMode::Diag45, true, a, b, &s, T),
        vec![p(300.0, 300.0), b]
    );
    // exact diagonal: one segment
    assert_eq!(corner(WireMode::Diag45, false, a, p(300.0, 300.0)), None);
}

#[test]
fn any_angle_is_one_straight_segment() {
    let s = sheet();
    let (a, b) = (p(100.0, 100.0), p(430.0, 270.0));
    assert_eq!(
        click_points(WireMode::AnyAngle, false, a, b, &s, T),
        vec![b]
    );
    assert_eq!(click_points(WireMode::AnyAngle, true, a, b, &s, T), vec![b]);
    assert!(click_points(WireMode::AnyAngle, false, a, a, &s, T).is_empty());
}

#[test]
fn shift_space_cycles_four_modes_and_labels_name_them() {
    let mut m = WireMode::default();
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(m.label(false));
        m = m.next();
    }
    assert_eq!(m, WireMode::Ortho90);
    assert_eq!(
        seen,
        [
            "90 Degree Start",
            "45 Degree Start",
            "Any Angle",
            "Auto Wire"
        ]
    );
    assert_eq!(WireMode::Ortho90.label(true), "90 Degree End");
    assert!(WireMode::Diag45.has_sub_mode() && !WireMode::Auto.has_sub_mode());
}

#[test]
fn backspace_drops_the_whole_last_segment() {
    let s = sheet();
    let mut pts = vec![p(0.0, 0.0)];
    let mut marks = Vec::new();
    for to in [p(300.0, 200.0), p(500.0, 500.0)] {
        let add = click_points(WireMode::Ortho90, false, *pts.last().unwrap(), to, &s, T);
        marks.push(pts.len());
        pts.extend(add);
    }
    assert_eq!(pts.len(), 5);
    assert!(undo_segment(&mut pts, &mut marks));
    assert_eq!(pts, vec![p(0.0, 0.0), p(300.0, 0.0), p(300.0, 200.0)]);
    assert!(undo_segment(&mut pts, &mut marks));
    assert_eq!(pts, vec![p(0.0, 0.0)], "the start point stays");
    assert!(!undo_segment(&mut pts, &mut marks));
    assert_eq!(pts.len(), 1);
}

fn segs_hit_rect(route: &[Point], r: &Rect) -> bool {
    route.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        let steps = ((b.x - a.x).abs().max((b.y - a.y).abs()) / mil(10.0)).max(1);
        (0..=steps).any(|k| {
            let q = Point::new(a.x + (b.x - a.x) * k / steps, a.y + (b.y - a.y) * k / steps);
            r.contains(q)
        })
    })
}

#[test]
fn auto_wire_routes_around_a_component_body() {
    let s = sheet();
    let body = Rect::new(p(1000.0, 800.0), p(1400.0, 1200.0));
    // straight through the body would be 600,1000 → 1800,1000; the router goes round it
    let (a, b) = (p(600.0, 900.0), p(1800.0, 1000.0));
    let r = auto_route(&s, a, b, T).expect("route");
    assert_eq!(r.first(), Some(&a));
    assert_eq!(r.last(), Some(&b));
    assert!(!segs_hit_rect(&r, &body), "route {r:?} cuts the body");
    // orthogonal only
    assert!(r.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y));
    // it does not touch the pin end 900,1000 of the component either
    assert!(!segs_hit_rect(
        &r,
        &Rect::new(p(900.0, 1000.0), p(900.0, 1000.0))
    ));
    // and click_points in Auto mode adds the route after the start point
    assert_eq!(
        click_points(WireMode::Auto, false, a, b, &s, T),
        r[1..].to_vec()
    );
}

#[test]
fn auto_wire_never_runs_along_an_existing_wire() {
    let s = sheet();
    // both ends just above the wire on y=1600: the route must not use y=1600 between them
    let (a, b) = (p(200.0, 1500.0), p(1800.0, 1700.0));
    let r = auto_route(&s, a, b, T).expect("route");
    for w in r.windows(2) {
        let along = w[0].y == mil(1600.0) && w[1].y == mil(1600.0);
        assert!(!along, "segment {w:?} overlaps the existing wire");
    }
}

#[test]
fn auto_wire_to_a_pin_end_reaches_it_from_outside() {
    let s = sheet();
    let r = auto_route(&s, p(300.0, 1000.0), p(900.0, 1000.0), T).expect("route");
    assert_eq!(r, vec![p(300.0, 1000.0), p(900.0, 1000.0)]);
    // a target inside a closed box of bodies has no route: the click falls back to the 90° corner
    let mut s2 = sheet();
    let mut cage = obj(9, SchKind::SheetSymbol, p(3000.0, 3000.0));
    cage.corner = Some(p(4000.0, 4000.0));
    s2.objects.push(cage);
    let target = p(3500.0, 3500.0);
    assert!(auto_route(&s2, p(100.0, 100.0), target, T).is_none());
    assert_eq!(
        click_points(WireMode::Auto, false, p(100.0, 100.0), target, &s2, T),
        vec![p(3500.0, 100.0), target]
    );
}

/// Q-477: the objects whose electrical point ends the wire, and those that end the bus (measured in RefEDA).
/// UNVERIFIED for the bus: a pin, a power port, a No ERC marker and a bus entry.
#[test]
fn a_wire_and_a_bus_end_on_the_measured_objects() {
    use tr_io_refeda::schdoc::new;
    let mut s = sheet();
    let pw = |a: Point, b: Point| vec![a, b];
    let symbol = new::sheet_symbol(p(5000.0, 3000.0), mil(1000.0), mil(800.0), "S", "S.SchDoc")
        .swap_remove(0);
    let entry = new::sheet_entry(SchId(4), 0, mil(300.0), "IN", 2);
    let mut bus = obj(0, SchKind::Bus, Point::ORIGIN);
    bus.points = pw(p(0.0, 4000.0), p(2000.0, 4000.0));
    let mut other_part = obj(0, SchKind::Pin, p(3000.0, 5000.0));
    other_part.pin_length = mil(100.0);
    other_part.owner = Some(SchId(0));
    other_part.owner_part = 2;
    let more = [
        symbol,
        entry,
        bus,
        other_part,
        new::port(p(3000.0, 3000.0), "PA"),
        new::port(p(3000.0, 3200.0), "BP[0..1]"),
        new::net_label(p(3000.0, 3400.0), "NL"),
        new::net_label(p(3000.0, 3600.0), "BL[0..1]"),
        new::power_port(p(3000.0, 3800.0), "GND", 0, 0),
        new::no_erc(p(3000.0, 4000.0)),
        new::bus_entry(p(3000.0, 4200.0), p(3100.0, 4300.0)),
    ];
    for mut o in more {
        o.id = SchId(s.objects.len() as u32);
        s.objects.push(o);
    }
    let far = |y: f64| {
        tr_conn::port_points(
            s.objects
                .iter()
                .find(|o| o.location == p(3000.0, y))
                .unwrap(),
        )[1]
    };
    let cases = [
        ("pin end", p(900.0, 1000.0), true, false),
        ("pin body", p(950.0, 1000.0), false, false),
        ("pin of another part", p(3100.0, 5000.0), false, false),
        ("wire middle", p(1000.0, 1600.0), true, false),
        ("wire end", p(2000.0, 1600.0), true, false),
        ("bus middle", p(1000.0, 4000.0), true, true),
        ("bus end", p(2000.0, 4000.0), true, true),
        ("sheet entry", p(5000.0, 2700.0), true, true),
        ("port, left", p(3000.0, 3000.0), true, true),
        ("port, right", far(3000.0), true, true),
        ("bus port, left", p(3000.0, 3200.0), true, true),
        ("bus port, right", far(3200.0), true, true),
        ("net label", p(3000.0, 3400.0), true, true),
        ("bus label", p(3000.0, 3600.0), true, true),
        ("power port", p(3000.0, 3800.0), true, false),
        ("No ERC", p(3000.0, 4000.0), true, false),
        ("bus entry", p(3100.0, 4300.0), true, false),
        ("empty sheet", p(7000.0, 7000.0), false, false),
    ];
    for (what, at, wire, bus) in cases {
        assert_eq!(ends_line(&s, at, false), wire, "wire on {what}");
        assert_eq!(ends_line(&s, at, true), bus, "bus on {what}");
    }
}

#[test]
fn a_wire_ends_on_a_harness_entry_and_a_damaged_entry_is_left_out() {
    let mut s = sheet();
    let mut c = obj(0, SchKind::Other(215), p(1000.0, 6000.0));
    for (k, v) in [
        ("XSize", "80"),
        ("YSize", "100"),
        ("HarnessConnectorSide", "1"),
    ] {
        c.props.set(k, v);
    }
    let mut e = obj(1, SchKind::Other(216), Point::ORIGIN);
    e.owner = Some(SchId(0));
    e.props.set("DistanceFromTop", "2");
    s.additional = vec![c, e];
    let at = p(1000.0, 5800.0);
    assert!(ends_line(&s, at, false));
    assert!(!ends_line(&s, at, true));
    s.additional[0].location.y = i64::MIN;
    assert!(!ends_line(&s, at, false));
    s.additional[0].location.y = at.y + mil(200.0);
    s.additional[1].owner = Some(SchId(99));
    assert!(!ends_line(&s, at, false));
}

/// A damaged file: a line longer than the range of a coordinate (`X1=-360000000000`, `X2=360000000000` in units of
/// 10 mil). A wire is placed on it as on any other line, in every mode.
#[test]
fn a_wire_is_placed_on_a_line_longer_than_the_range() {
    let far = 360_000_000_000 * mil(10.0);
    let y = mil(1600.0);
    for (from, to) in [
        (Point::new(-far, y), Point::new(far, y)),
        (Point::new(far, y), Point::new(-far, y)),
    ] {
        let mut s = sheet();
        s.objects[3].points = vec![from, to];
        assert!(ends_line(&s, p(500.0, 1600.0), false));
        assert!(!ends_line(&s, p(500.0, 1700.0), false));
        assert!(!ends_line(&s, p(500.0, 1600.0), true));
        // the router crosses the line, but does not run along it
        let start = p(500.0, 2000.0);
        let route = auto_route(&s, start, p(500.0, 1300.0), T).unwrap();
        assert_eq!(route, [start, p(500.0, 1300.0)]);
        // the joint gets its junction
        let mut ed = tr_edit::SheetEditor::new(s);
        ed.add(
            tr_io_refeda::schdoc::new::wire(&[start, p(500.0, 1600.0)]),
            "Place Wire",
        );
        let dots: Vec<Point> = (ed.sheet.of_kind(SchKind::Junction))
            .map(|o| o.location)
            .collect();
        assert_eq!(dots, [p(500.0, 1600.0)]);
    }
    // a slanted one
    let mut s = sheet();
    s.objects[3].points = vec![Point::new(-far, -far), Point::new(far, far)];
    assert!(ends_line(&s, p(3000.0, 3000.0), false));
    assert!(!ends_line(&s, p(3000.0, 3100.0), false));
}
