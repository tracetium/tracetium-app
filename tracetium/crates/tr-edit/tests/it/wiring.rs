//! QUEUE Q-017 (P-schematic-0054): wire placement modes 90 / 45 / Any Angle / Auto Wire, the Start / End sub-mode and
//! Backspace = undo the last segment.
use std::time::Duration;
use tr_edit::wiring::{auto_route, click_points, corner, undo_segment, WireMode};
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
