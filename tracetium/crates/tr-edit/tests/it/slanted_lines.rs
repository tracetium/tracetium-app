//! A slanted line of a symbol keeps its two ends when the part is turned or mirrored: it slopes the way the turned
//! picture does, whichever end is the location.

use tr_edit::{mirror_object, rotate_object_quarters};
use tr_model::{
    sch::{SchId, SchKind, SchObject},
    Point,
};

fn line(a: (f64, f64), b: (f64, f64)) -> SchObject {
    let mut o = SchObject::new(SchId(1), SchKind::Line);
    o.location = Point::mil(a.0, a.1);
    o.corner = Some(Point::mil(b.0, b.1));
    o
}

/// Both slopes, each from both ends.
fn slanted() -> [((f64, f64), (f64, f64)); 4] {
    let (low, high) = ((50.0, -200.0), (250.0, -100.0));
    let (left, right) = ((50.0, 0.0), (250.0, -100.0));
    [(low, high), (high, low), (left, right), (right, left)]
}

fn ends(o: &SchObject) -> (Point, Point) {
    (o.location, o.corner.expect("a line has two ends"))
}

#[test]
fn a_mirrored_line_slopes_the_other_way() {
    let centre = Point::mil(100.0, 40.0);
    for (a, b) in slanted() {
        let mut o = line(a, b);
        mirror_object(&mut o, centre, true);
        let x = |p: (f64, f64)| Point::mil(200.0 - p.0, p.1);
        assert_eq!(ends(&o), (x(a), x(b)), "left to right {a:?} {b:?}");

        let mut o = line(a, b);
        mirror_object(&mut o, centre, false);
        let y = |p: (f64, f64)| Point::mil(p.0, 80.0 - p.1);
        assert_eq!(ends(&o), (y(a), y(b)), "top to bottom {a:?} {b:?}");
    }
}

#[test]
fn a_turned_line_keeps_its_ends() {
    let centre = Point::mil(100.0, 40.0);
    let quarter = |p: (f64, f64)| (100.0 - (p.1 - 40.0), 40.0 + (p.0 - 100.0));
    for (a, b) in slanted() {
        let (mut wa, mut wb) = (a, b);
        for turns in 1..=3 {
            (wa, wb) = (quarter(wa), quarter(wb));
            let mut o = line(a, b);
            rotate_object_quarters(&mut o, centre, turns);
            let want = (Point::mil(wa.0, wa.1), Point::mil(wb.0, wb.1));
            assert_eq!(ends(&o), want, "{turns} quarter turns of {a:?} {b:?}");
        }
    }
}
