//! Arcs of a sheet turned and mirrored: a full circle keeps its angles, a part of one takes its ends along.

use tr_edit::{mirror_object, rotate_object_quarters};
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::Point;

fn arc(start: f64, end: f64) -> SchObject {
    let mut o = SchObject::new(SchId(0), SchKind::Arc);
    (o.start_angle, o.end_angle) = (start, end);
    o
}

fn ends(o: &SchObject) -> (f64, f64) {
    (o.start_angle, o.end_angle)
}

#[test]
fn a_full_circle_keeps_its_angles_in_every_direction() {
    for kind in [SchKind::Arc, SchKind::EllipticalArc] {
        for turns in 1..4 {
            let mut o = arc(0.0, 360.0);
            o.kind = kind;
            rotate_object_quarters(&mut o, Point::ORIGIN, turns);
            assert_eq!(ends(&o), (0.0, 360.0));
            mirror_object(&mut o, Point::ORIGIN, turns == 1);
            assert_eq!(ends(&o), (0.0, 360.0));
        }
    }
}

#[test]
fn a_part_of_a_circle_turns_with_its_ends() {
    let mut o = arc(20.0, 110.0);
    rotate_object_quarters(&mut o, Point::ORIGIN, 3);
    assert_eq!(ends(&o), (290.0, 20.0));
    // in X: 180 - 20 and 180 - 290
    mirror_object(&mut o, Point::ORIGIN, true);
    assert_eq!(ends(&o), (160.0, 250.0));
    // in Y: 0 - 250 and 0 - 160
    mirror_object(&mut o, Point::ORIGIN, false);
    assert_eq!(ends(&o), (110.0, 200.0));
}
