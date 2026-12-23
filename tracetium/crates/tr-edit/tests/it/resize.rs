//! Handle resize of rectangle-like objects (owner 2026-11-07: text frames could not be resized): corner = both axes,
//! side = one axis, the opposite side stays, never narrower than 10 mil, location / corner keep their roles.
use tr_edit::{resize_handles, resize_rect};
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::{mil, Point};

fn frame(l: Point, c: Point) -> SchObject {
    let mut o = SchObject::new(SchId(1), SchKind::TextFrame);
    o.location = l;
    o.corner = Some(c);
    o
}

#[test]
fn corner_and_side_handles() {
    let l = Point::new(mil(1000.0), mil(1000.0));
    let c = Point::new(mil(2000.0), mil(1500.0));
    let o = frame(l, c);
    let hs = resize_handles(&o).unwrap();
    assert_eq!(hs[0], Point::new(mil(1000.0), mil(1500.0)));
    assert_eq!(hs[4], Point::new(mil(2000.0), mil(1000.0)));
    // bottom-right corner: both axes; location keeps its x, corner keeps its y
    let mut a = o.clone();
    resize_rect(&mut a, 4, Point::new(mil(100.0), -mil(200.0)));
    assert_eq!(a.location, Point::new(mil(1000.0), mil(800.0)));
    assert_eq!(a.corner, Some(Point::new(mil(2100.0), mil(1500.0))));
    // top side: y only
    let mut b = o.clone();
    resize_rect(&mut b, 1, Point::new(mil(300.0), mil(50.0)));
    assert_eq!(b.location, l);
    assert_eq!(b.corner, Some(Point::new(mil(2000.0), mil(1550.0))));
    // left side dragged past the right side: stops 10 mil short
    let mut d = o.clone();
    resize_rect(&mut d, 7, Point::new(mil(5000.0), 0));
    assert_eq!(d.location.x, mil(1990.0));
    // a frame stored the other way round (location = top-right) keeps that orientation
    let mut e = frame(c, l);
    resize_rect(&mut e, 0, Point::new(-mil(100.0), mil(100.0)));
    assert_eq!(e.location, Point::new(mil(2000.0), mil(1600.0)));
    assert_eq!(e.corner, Some(Point::new(mil(900.0), mil(1000.0))));
    // wires have no handles
    assert!(resize_handles(&SchObject::new(SchId(2), SchKind::Wire)).is_none());
}
