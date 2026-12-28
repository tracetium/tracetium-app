//! A click on the designator string beside a component takes the string; over the component it takes the component.
use tr_model::units::mil;
use tr_model::{BoardBuilder, Layer, ObjectId, Point, Side, TextRole};
use tr_render::board_pick::{pick_all_board_where, pick_board, pick_board_where};

#[test]
fn the_designator_string_is_picked_beside_its_component() {
    let overlay = Layer::Overlay(Side::Top);
    let mut b = BoardBuilder::new(2, 0);
    let part = b.add_component("R1", "R0603", Point::ORIGIN, 0.0, Side::Top);
    let line = b.add_track(
        overlay,
        Point::mil(-50.0, 0.0),
        Point::mil(50.0, 0.0),
        mil(20.0),
        None,
    );
    b.track_mut(line).unwrap().component = Some(part);
    let mut string = |at: Point| {
        let id = b.add_text(overlay, at, mil(40.0), "R1");
        let t = b.text_mut(id).unwrap();
        (t.component, t.role) = (Some(part), TextRole::Designator);
        ObjectId::from(id)
    };
    let beside = string(Point::mil(0.0, 100.0));
    let over = string(Point::mil(-20.0, -10.0));
    let board = b.build();
    let part = ObjectId::from(part);
    let pick = |x: f64, y: f64| pick_board(&board, Point::mil(x, y), 0, &|_| true);
    assert_eq!(pick(20.0, 120.0), Some(beside));
    assert_eq!(pick(0.0, 5.0), Some(part));
    // the list of overlapping objects and the Selection Filter reach the string over the component
    let at = Point::mil(0.0, 5.0);
    let all = pick_all_board_where(&board, at, 0, &|_| true, &|_| true);
    assert_eq!(all, [part, over]);
    let texts = |id: ObjectId| id != part;
    assert_eq!(
        pick_board_where(&board, at, 0, &|_| true, &texts),
        Some(over)
    );
    // not on a layer that is not shown
    let hidden = pick_board(&board, Point::mil(20.0, 120.0), 0, &|l| l != overlay);
    assert_eq!(hidden, None);
}
