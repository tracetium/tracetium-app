//! Designator and comment strings with an automatic place (Q-137), held against the values measured in the reference
//! tool 26.10.1 (2026-12-25): the outlines are written out by hand here, the lengths of the strings are measured ones.
use tr_model::auto_text::AutoPlace;
use tr_model::units::to_mil;
use tr_model::{
    mil, Board, BoardBuilder, ComponentId, Expansion, Layer, PadShape, Point, Side, TextId,
    TextRole,
};

/// Length of "Fiducial" between the axes of its outer strokes at height 1000 mil, and the height of its capitals.
const FIDUCIAL: f64 = 6.997738;
const CAPITALS: f64 = 0.999677;

/// A part at (1000, 1000) mil on `side`: a 100 × 50 mil pad 100 mil left of the origin and a silkscreen line 10 mil
/// wide from (50, −80) to (50, 120). Mask 4 mil. Outline from the origin: x −154 … 55, y −85 … 125 (top side).
fn part(place: i64, side: Side) -> (BoardBuilder, ComponentId, TextId) {
    let mut b = BoardBuilder::new(2, 0);
    let at = |x: f64, y: f64| Point::mil(1000.0 + x, 1000.0 + y);
    let c = b.add_component("Fiducial", "P", at(0.0, 0.0), 0.0, Side::Top);
    let shape = PadShape::rect(mil(100.0), mil(50.0));
    let pad = b.add_smd_pad(Some(c), "1", at(-100.0, 0.0), Layer::Copper(0), shape, None);
    b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(mil(4.0));
    let (from, to) = (at(50.0, -80.0), at(50.0, 120.0));
    let silk = b.add_track(Layer::Overlay(Side::Top), from, to, mil(10.0), None);
    b.track_mut(silk).unwrap().component = Some(c);
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        at(11.0, 13.0),
        mil(50.0),
        "Fiducial",
    );
    let x = b.text_mut(t).unwrap();
    (x.component, x.role) = (Some(c), TextRole::Designator);
    (x.stroke_width, x.auto_place) = (mil(5.0), AutoPlace::from_code(place));
    if side == Side::Bottom {
        assert!(b.flip_component(c, mil(1000.0)));
    }
    (b, c, t)
}

/// Upright box of the string with its stroke width in mil from the origin of the part; only for 0, 90, … degrees.
fn string_box(b: &Board, t: TextId) -> [f64; 4] {
    let t = b.texts().get(t).unwrap();
    let (h, s) = (to_mil(t.height), to_mil(t.stroke_width));
    let (at_x, at_y) = (to_mil(t.position.x) - 1000.0, to_mil(t.position.y) - 1000.0);
    let mirror = if t.mirrored { -1.0 } else { 1.0 };
    let corners = [(-s, -s), (FIDUCIAL * h + s, CAPITALS * h + s)].map(|(u, v)| {
        let u = u * mirror;
        match t.rotation as i32 {
            0 => (at_x + u, at_y + v),
            90 => (at_x - v, at_y + u),
            180 => (at_x - u, at_y - v),
            270 => (at_x + v, at_y - u),
            a => panic!("{a} degrees"),
        }
    });
    let [(a, b), (c, d)] = corners;
    [a.min(c), b.min(d), a.max(c), b.max(d)]
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() <= 1.0, "{what}: {a} instead of {b}");
}

/// The rule in words, for a part with `outline` seen from the top: which edges meet.
fn stands(place: i64, outline: [f64; 4], b: [f64; 4], bottom: bool, upright: bool, what: &str) {
    let [l, d, r, u] = outline;
    let left = if bottom { [7, 8, 9] } else { [1, 2, 3] };
    // in the corners an upright string stands beside the part
    if upright && ![2, 4, 5, 6, 8].contains(&place) {
        match place {
            1 | 7 => near(b[3], u, what),
            _ => near(b[1], d, what),
        }
        if left.contains(&place) {
            near(b[2], l - 20.0, what);
        } else {
            near(b[0], r + 20.0, what);
        }
        return;
    }
    match place {
        1 | 4 | 7 => near(b[1], u + 20.0, what),
        3 | 6 | 9 => near(b[3], d - 20.0, what),
        _ => near((b[1] + b[3]) / 2.0, (d + u) / 2.0, what),
    }
    match place {
        4..=6 => near((b[0] + b[2]) / 2.0, (l + r) / 2.0, what),
        2 | 8 if left.contains(&place) => near(b[2], l - 20.0, what),
        2 | 8 => near(b[0], r + 20.0, what),
        _ if left.contains(&place) => near(b[0], l, what),
        _ => near(b[2], r, what),
    }
}

#[test]
fn a_rotation_puts_the_string_at_each_of_the_nine_places() {
    for side in [Side::Top, Side::Bottom] {
        for place in 1..=9 {
            for (deg, top) in [
                (90.0, [-125.0, -154.0, 85.0, 55.0]),
                (180.0, [-55.0, -125.0, 154.0, 85.0]),
                (270.0, [-85.0, -55.0, 125.0, 154.0]),
            ] {
                for angle in [0.0, 90.0] {
                    let (mut b, c, t) = part(place, side);
                    b.text_mut(t).unwrap().rotation = angle;
                    assert!(b.turn_component(c, mil_point(), deg));
                    let what = format!("{side:?} place {place}, {deg} degrees, string {angle}");
                    let b = b.build();
                    let outline = match (side, deg as i32) {
                        (Side::Top, _) => top,
                        // the outline mirrored first: x −55 … 154, y −85 … 125
                        (_, 90) => [-125.0, -55.0, 85.0, 154.0],
                        (_, 180) => [-154.0, -125.0, 55.0, 85.0],
                        _ => [-85.0, -154.0, 125.0, 55.0],
                    };
                    assert_eq!(b.texts().get(t).unwrap().rotation, angle, "{what}");
                    let bottom = side == Side::Bottom;
                    let now = string_box(&b, t);
                    stands(place, outline, now, bottom, angle == 90.0, &what);
                }
            }
        }
    }
}

fn mil_point() -> Point {
    Point::mil(1000.0, 1000.0)
}

/// Measured: after a flip the string stands by the rule of the side the part came from, a rotation puts it right.
#[test]
fn a_flip_places_by_the_side_the_part_leaves() {
    for place in 1..=9 {
        let (mut b, c, t) = part(place, Side::Top);
        assert!(b.turn_over_component(c, mil(1000.0)));
        let x = b.board().texts().get(t).unwrap();
        assert!(x.mirrored && x.layer == Layer::Overlay(Side::Bottom));
        let outline = [-55.0, -85.0, 154.0, 125.0];
        let now = string_box(b.board(), t);
        stands(place, outline, now, false, false, &format!("place {place}"));
        b.turn_component(c, mil_point(), 180.0);
        let outline = [-154.0, -125.0, 55.0, 85.0];
        let now = string_box(b.board(), t);
        stands(
            place,
            outline,
            now,
            true,
            false,
            &format!("place {place} turned"),
        );
    }
}

/// Measured: other words leave a string where it is, the next rotation places it by its new length.
#[test]
fn new_words_wait_for_the_next_rotation() {
    let (mut b, c, t) = part(9, Side::Top);
    b.turn_component(c, mil_point(), 0.0);
    let before = b.board().texts().get(t).unwrap().position;
    b.text_mut(t).unwrap().text = "Fid".into();
    assert_eq!(b.board().texts().get(t).unwrap().position, before);
    b.turn_component(c, mil_point(), 0.0);
    // "Fiducial" is 42 sixths of a digit wide and "Fid" 15
    let after = b.board().texts().get(t).unwrap().position;
    near(to_mil(after.x - before.x), 27.0 / 6.0 * 49.98, "Fid");
    assert_eq!(after.y, before.y);
}

#[test]
fn a_hidden_string_stays_when_the_part_turns_and_is_mirrored_when_it_flips() {
    let (mut b, c, t) = part(3, Side::Top);
    b.text_mut(t).unwrap().hidden = true;
    let before = b.board().texts().get(t).unwrap().clone();
    b.turn_component(c, mil_point(), 30.0);
    assert_eq!(b.board().texts().get(t), Some(&before));
    b.turn_over_component(c, mil(1000.0));
    let x = b.board().texts().get(t).unwrap();
    assert_eq!(x.position, before.position.mirrored_x(mil(1000.0)));
    assert!(x.mirrored);
}

/// Moving a part takes its string along; a string placed by hand turns with its part, whatever its number once was.
#[test]
fn a_move_and_a_string_placed_by_hand_are_as_before() {
    let (mut b, c, t) = part(3, Side::Top);
    let before = b.board().texts().get(t).unwrap().position;
    let d = Point::mil(12.5, 7.5);
    b.translate(c, d);
    assert_eq!(b.board().texts().get(t).unwrap().position, before + d);
    for code in [0, -1, 10, i64::MAX] {
        assert_eq!(AutoPlace::from_code(code), None);
        let (mut a, c, t) = part(code, Side::Top);
        let (mut b, ..) = part(code, Side::Top);
        a.turn_component(c, mil_point(), 90.0);
        b.rotate_component(c, mil_point(), 90.0);
        assert_eq!(a.board().texts().get(t), b.board().texts().get(t));
    }
}

/// The size of a string in another font is not known: it goes with its part instead of to a wrong place. The same for
/// a damaged height.
#[test]
fn a_string_of_unknown_size_goes_with_its_part() {
    for damaged in [false, true] {
        let (mut b, c, t) = part(1, Side::Top);
        let x = b.text_mut(t).unwrap();
        if damaged {
            x.height = i64::MAX;
        } else {
            x.text = "10 kΩ".into();
        }
        let mut rigid = tr_model::BoardBuilder::from_board(b.board().clone());
        b.turn_component(c, mil_point(), 90.0);
        rigid.rotate_component(c, mil_point(), 90.0);
        assert_eq!(b.board().texts().get(t), rigid.board().texts().get(t));
    }
}

/// Outline of the part from its origin: x -154 … 55, y -85 … 125. A string gets its place when the number is set, also
/// a hidden one; by hand it stays there and turns with the part.
#[test]
fn a_place_that_is_set_moves_the_string_there() {
    for hidden in [false, true] {
        let (mut b, c, t) = part(0, Side::Top);
        b.text_mut(t).unwrap().hidden = hidden;
        let mut set = |n| b.set_text_place(c, TextRole::Designator, AutoPlace::from_code(n));
        assert!(set(8));
        assert!(!set(8), "the same place");
        let near = |a: f64, b: f64| (a - b).abs() <= 0.51;
        let [left, low, _, high] = string_box(b.board(), t);
        assert!(near(left, 55.0 + 20.0), "{left}");
        assert!(near((low + high) / 2.0, (125.0 - 85.0) / 2.0));
        b.set_text_place(c, TextRole::Designator, AutoPlace::from_code(6));
        let [_, _, _, high] = string_box(b.board(), t);
        assert!(near(high, -85.0 - 20.0), "{high}");
        let there = b.board().texts().get(t).unwrap().position;
        assert!(b.set_text_place(c, TextRole::Designator, None));
        assert_eq!(b.board().texts().get(t).unwrap().position, there);
        b.turn_component(c, mil_point(), 90.0);
        assert_eq!(b.board().texts().get(t).unwrap().rotation, 90.0);
    }
}

#[test]
fn a_place_that_cannot_be_worked_out_is_refused() {
    let (mut b, c, t) = part(0, Side::Top);
    let role = TextRole::Designator;
    assert_eq!(b.board().auto_place_refused(c, role), None);
    assert!(b.board().auto_place_refused(c, TextRole::Comment).is_some());
    b.text_mut(t).unwrap().text = "two\nlines".into();
    let before = b.board().texts().get(t).cloned();
    assert!(b.board().auto_place_refused(c, role).is_some());
    assert!(!b.set_text_place(c, role, AutoPlace::from_code(1)));
    assert_eq!(b.board().texts().get(t).cloned(), before);
}

/// Two strings set to the same place make room for each other.
#[test]
fn the_second_string_set_to_a_place_moves_the_first() {
    let (mut b, c, t) = part(4, Side::Top);
    let mut other = b.board().texts().get(t).unwrap().clone();
    let at = other.position;
    let n = b.add_text(other.layer, at, other.height, "10k");
    (other.id, other.role, other.auto_place) = (n, TextRole::Comment, None);
    *b.text_mut(n).unwrap() = other;
    assert!(b.set_text_place(c, TextRole::Comment, AutoPlace::from_code(4)));
    let (d, k) = (string_box(b.board(), t), string_box(b.board(), n));
    assert!((k[1] - (125.0 + 20.0)).abs() <= 0.51, "{k:?}");
    assert!((d[1] - (k[3] + 20.0)).abs() <= 1.01, "{d:?} {k:?}");
}

/// Many parts set at once stand as when they are set one by one; the one that cannot be placed stays by hand and keeps
/// no other from its place.
#[test]
fn many_parts_at_once_stand_as_one_by_one() {
    let (mut b, c, _) = part(0, Side::Top);
    let role = TextRole::Designator;
    let mut all = vec![c];
    for i in 1..6 {
        let one = b.board().component(c).cloned().unwrap();
        let parts = b.board().component_parts(c);
        let n = b.add_component_copy(&one, &parts);
        b.translate(n, Point::mil(700.0 * f64::from(i), 13.0));
        let t = b.board().component_strings(n, role).next().unwrap().id;
        b.text_mut(t).unwrap().hidden = i == 2;
        if i == 3 {
            b.text_mut(t).unwrap().text = "two\nlines".into();
        }
        if i == 4 {
            assert!(b.flip_component(n, mil(3000.0)));
        }
        all.push(n);
    }
    let refused = b.board().auto_places_refused(&all, role);
    assert_eq!(refused.keys().copied().collect::<Vec<_>>(), [all[3]]);
    let mut single = BoardBuilder::from_board(b.board().clone());
    let place = AutoPlace::from_code(8);
    assert!(b.set_text_places(&all, role, place));
    for c in &all {
        assert_eq!(single.set_text_place(*c, role, place), *c != all[3]);
    }
    for t in b.board().texts().iter() {
        assert_eq!(Some(t), single.board().texts().get(t.id));
    }
    let now = |c| b.board().component_strings(c, role).next().unwrap();
    assert_eq!(now(all[3]).auto_place, None);
    assert_eq!(now(all[1]).auto_place, place);
}
