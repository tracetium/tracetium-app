//! Q-493: a 3D body that the file puts on the other side of the board than its component is one warning per component;
//! a body whose side the file does not name, and a free body, are none.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, Severity, ViolationKind};
use tr_model::{BodyModel, ComponentId, Layer, Side};

#[test]
fn a_body_on_the_other_side_is_a_warning_of_its_component() {
    let mut b = empty_board();
    let mut add = |name: &str, x: i64, side: Side, says: &[Option<Side>]| {
        let id = b.add_component(name, "F", p(x, 5_000), 0.0, side);
        for s in says {
            body(&mut b, Some(id), side, p(x, 5_000), *s);
        }
        id
    };
    let (top, bottom) = (Some(Side::Top), Some(Side::Bottom));
    let b1 = add("B1", 5_000, Side::Bottom, &[top, top]);
    add("B2", 15_000, Side::Bottom, &[bottom]);
    add("B3", 25_000, Side::Bottom, &[None]);
    let t1 = add("T1", 35_000, Side::Top, &[bottom, top]);
    add("T2", 45_000, Side::Top, &[top]);
    body(&mut b, None, Side::Top, p(50_000, 30_000), bottom);
    let r = run_batch(
        &b.build(),
        &BatchOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    let found: Vec<_> = (r.violations.iter())
        .filter(|v| v.detail == ViolationKind::BodySide)
        .collect();
    let id = |c: ComponentId| vec![tr_model::ObjectId::from(c)];
    assert_eq!(
        found.iter().map(|v| v.objects.clone()).collect::<Vec<_>>(),
        [id(b1), id(t1)]
    );
    assert!(found.iter().all(|v| v.severity == Severity::Warning));
    assert_eq!(found[0].type_name(), "3D body on the other side");
    assert!(
        found[0]
            .message
            .contains("B1 is on the bottom side, the board file puts its 3D body on the top side"),
        "{}",
        found[0].message
    );
    assert!(found[1]
        .message
        .contains("T1 is on the top side, the board file puts its 3D body on the bottom side"));
}

fn body(
    b: &mut tr_model::BoardBuilder,
    of: Option<ComponentId>,
    side: Side,
    at: tr_model::Point,
    says: Option<Side>,
) {
    let model = BodyModel::Extruded;
    let x = b.add_body(of, Layer::Mechanical(13), side, model, at, [0.0; 3], 0);
    b.body_mut(x).unwrap().projection = says;
}
