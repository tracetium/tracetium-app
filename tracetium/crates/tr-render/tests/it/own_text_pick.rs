//! A click on the designator string beside a component takes the string; over the component it takes the component.
use tr_model::units::mil;
use tr_model::{BoardBuilder, Layer, ObjectId, Point, Side, TextRole};
use tr_render::board_pick::{grab_board_where, pick_all_board_where, pick_board, pick_board_where};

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

/// Strings are drawn over the copper: one that crosses a track is what the pointer is on, also when it shows the
/// designator of its component in place of ".Designator".
#[test]
fn a_string_over_copper_is_picked_before_the_copper() {
    let overlay = Layer::Overlay(Side::Top);
    let mut b = BoardBuilder::new(2, 0);
    let part = b.add_component("R1", "R0603", Point::mil(0.0, 500.0), 0.0, Side::Top);
    let (from, to) = (Point::mil(-500.0, 20.0), Point::mil(500.0, 20.0));
    let track: ObjectId = (b.add_track(Layer::Copper(0), from, to, mil(10.0), None)).into();
    let own = b.add_text(overlay, Point::ORIGIN, mil(40.0), ".Designator");
    let t = b.text_mut(own).unwrap();
    (t.component, t.role) = (Some(part), TextRole::Designator);
    // the empty comment string of a component hides nothing
    let empty = b.add_text(overlay, Point::mil(-200.0, 0.0), mil(40.0), "");
    let t = b.text_mut(empty).unwrap();
    (t.component, t.role) = (Some(part), TextRole::Comment);
    let free: ObjectId = (b.add_text(overlay, Point::mil(200.0, 0.0), mil(40.0), "A")).into();
    let board = b.build();
    let (own, all) = (ObjectId::from(own), |_| true);
    let pick = |x: f64, tol: f64| pick_board(&board, Point::mil(x, 20.0), mil(tol), &|_| true);
    for tol in [0.0, 30.0] {
        assert_eq!(pick(20.0, tol), Some(own));
        assert_eq!(pick(210.0, tol), Some(free));
        assert_eq!(pick(-190.0, tol), Some(track));
        // "R1" is two characters wide; beside a string the copper under the pointer is taken
        assert_eq!(pick(70.0, tol), Some(track));
        assert_eq!(pick(190.0, tol), Some(track));
    }
    // a string near the pointer does not come before the copper beside it either
    let near = pick_board(&board, Point::mil(20.0, 42.0), mil(30.0), &|_| true);
    assert_eq!(near, Some(track));
    let at = Point::mil(20.0, 20.0);
    let list = pick_all_board_where(&board, at, 0, &|_| true, &|_| true);
    assert_eq!(list, [own, track]);
    // a press drags the selected one of the two
    let grab = |sel: &[ObjectId]| grab_board_where(&board, at, mil(5.0), &|_| true, &all, sel);
    assert_eq!(grab(&[]), Some(own));
    assert_eq!(grab(&[own]), Some(own));
    assert_eq!(grab(&[track]), Some(track));
    assert_eq!(grab(&[free]), Some(own));
}

/// The board is drawn from below: a string on the bottom overlay lies under the copper, one on the top overlay over it.
#[test]
fn a_string_below_the_copper_is_picked_after_it() {
    let mut b = BoardBuilder::new(2, 0);
    let part = b.add_component("R1", "R0603", Point::mil(0.0, 900.0), 0.0, Side::Bottom);
    let mut string = |layer: Layer, x: f64, own: bool| {
        let id = b.add_text(layer, Point::mil(x, 0.0), mil(40.0), "R1");
        if own {
            let t = b.text_mut(id).unwrap();
            (t.component, t.role) = (Some(part), TextRole::Designator);
        }
        ObjectId::from(id)
    };
    let below = string(Layer::Overlay(Side::Bottom), 0.0, true);
    let above = string(Layer::Overlay(Side::Top), 200.0, false);
    let copper = string(Layer::Copper(1), 400.0, false);
    let same = string(Layer::Copper(0), 600.0, false);
    let under_via = string(Layer::Overlay(Side::Bottom), 800.0, false);
    let (from, to) = (Point::mil(-500.0, 20.0), Point::mil(700.0, 20.0));
    let track = b.add_track(Layer::Copper(0), from, to, mil(10.0), None);
    let via = b.add_via(Point::mil(820.0, 20.0), mil(30.0), mil(12.0), None);
    let (track, via) = (ObjectId::from(track), ObjectId::from(via));
    let board = b.build();
    let pick = |x: f64, y: f64| pick_board(&board, Point::mil(x, y), mil(8.0), &|_| true);
    assert_eq!(pick(20.0, 20.0), Some(track));
    assert_eq!(pick(220.0, 20.0), Some(above));
    assert_eq!(pick(420.0, 20.0), Some(track));
    assert_eq!(pick(620.0, 20.0), Some(same));
    assert_eq!(pick(820.0, 20.0), Some(via));
    // beside the copper the string is in sight
    assert_eq!(pick(20.0, 30.0), Some(below));
    assert_eq!(pick(845.0, 20.0), Some(under_via));
    // hidden or filtered out copper covers nothing, and the list has both, the copper first
    let at = Point::mil(420.0, 20.0);
    let no_top = |l: Layer| l != Layer::Copper(0);
    assert_eq!(pick_board(&board, at, 0, &no_top), Some(copper));
    let list = pick_all_board_where(&board, at, 0, &|_| true, &|_| true);
    assert_eq!(list, [track, copper]);
}
