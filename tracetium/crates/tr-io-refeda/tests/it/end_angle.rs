//! Only a curve on a sheet has an end angle: no other new object gets one in its record.
use tr_io_refeda::schdoc::{object_from_props, sync_props};
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::Point;

fn written(kind: SchKind) -> SchObject {
    let mut o = SchObject::new(SchId(0), kind);
    o.props.set("RECORD", kind.record().to_string());
    o.location = Point::mil(100.0, 200.0);
    sync_props(&mut o);
    o
}

#[test]
fn a_new_object_that_is_no_curve_has_no_end_angle() {
    use SchKind::*;
    for kind in [
        Wire,
        Component,
        PowerPort,
        NetLabel,
        Junction,
        Implementation,
    ] {
        assert_eq!(written(kind).props.get("EndAngle"), None, "{kind:?}");
    }
}

#[test]
fn a_new_arc_keeps_its_end_angle() {
    let mut arc = written(SchKind::Arc);
    assert_eq!(object_from_props(0, arc.props.clone()).end_angle, 0.0);
    arc.end_angle = 90.0;
    sync_props(&mut arc);
    assert_eq!(object_from_props(0, arc.props).end_angle, 90.0);
}
