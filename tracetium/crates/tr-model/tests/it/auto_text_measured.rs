//! Strings with an automatic place at the positions read from boards the reference tool 26.10.1 saved (2026-12-25), to
//! the unit of 0.0001 mil (Q-137). Stroke font, 60 mil high.
use tr_model::auto_text::AutoPlace;
use tr_model::{
    mil, Board, BoardBuilder, ComponentId, Expansion, Layer, PadShape, Point, Side, TextId,
    TextRole,
};

/// (place of the designator, bottom side, origin of the part, designator, its position, position of the comment
/// "Cmgy"): the designator with 6 mil strokes, the comment with 12 mil at the opposite place. Both level.
type Level = (i64, bool, (f64, f64), &'static str, (f64, f64), (f64, f64));
#[rustfmt::skip]
const LEVEL: [Level; 18] = [
    (1, false, (700.0, 2500.0), "D007", (601.0, 2621.0), (813.0, 2253.0)),
    (2, false, (1500.0, 2500.0), "D021", (1169.0, 2440.0), (1877.0, 2450.0)),
    (3, false, (2300.0, 2500.0), "D035", (2201.0, 2259.0), (2413.0, 2647.0)),
    (4, false, (3100.0, 2500.0), "D049", (3110.0, 2621.0), (3110.0, 2253.0)),
    (5, false, (3900.0, 2500.0), "D063", (3910.0, 2486.0), (3910.0, 2388.0)),
    (6, false, (4700.0, 2500.0), "D077", (4710.0, 2259.0), (4710.0, 2647.0)),
    (7, false, (5500.0, 2500.0), "D091", (5639.0, 2621.0), (5407.0, 2253.0)),
    (8, false, (6300.0, 2500.0), "D105", (6671.0, 2440.0), (5943.0, 2450.0)),
    (9, false, (7100.0, 2500.0), "D119", (7239.0, 2259.0), (7007.0, 2647.0)),
    (1, true, (940.0, 5500.0), "D149", (1279.0, 5681.0), (1067.0, 5313.0)),
    (2, true, (1740.0, 5500.0), "D163", (2321.0, 5500.0), (1603.0, 5510.0)),
    (3, true, (2540.0, 5500.0), "D177", (2879.0, 5319.0), (2667.0, 5707.0)),
    (4, true, (3340.0, 5500.0), "D191", (3555.0, 5681.0), (3570.0, 5313.0)),
    (5, true, (4140.0, 5500.0), "D205", (4370.0, 5546.0), (4370.0, 5448.0)),
    (6, true, (4940.0, 5500.0), "D219", (5165.0, 5319.0), (5170.0, 5707.0)),
    (7, true, (5740.0, 5500.0), "D233", (5861.0, 5681.0), (6073.0, 5313.0)),
    (8, true, (6540.0, 5500.0), "D247", (6409.0, 5500.0), (7137.0, 5510.0)),
    (9, true, (7340.0, 5500.0), "D261", (7441.0, 5319.0), (7673.0, 5707.0)),
];

/// (place of both, bottom side, angle, origin of the part, position of the designator, position of the comment): both
/// with 6 mil strokes, the designator level and the comment upright, before the part was turned from 0 degrees and
/// after.
type Turned = (i64, bool, f64, (f64, f64), (f64, f64), (f64, f64));
#[rustfmt::skip]
const TURNED: [Turned; 40] = [
    (1, false, 30.0, (1500.0, 1500.0), (1368.0, 1781.0), (1316.0, 1529.0)),
    (1, false, 45.0, (1500.0, 1500.0), (1365.0, 1837.0), (1313.0, 1585.0)),
    (1, false, 90.0, (1500.0, 1500.0), (1411.0, 1871.0), (1359.0, 1619.0)),
    (1, false, 180.0, (1500.0, 1500.0), (1161.0, 1681.0), (1109.0, 1429.0)),
    (1, false, 270.0, (1500.0, 1500.0), (1351.0, 1631.0), (1299.0, 1379.0)),
    (2, false, 30.0, (1500.0, 2400.0), (1004.0, 2404.0), (1316.0, 2324.0)),
    (2, false, 45.0, (1500.0, 2400.0), (1001.0, 2434.0), (1313.0, 2354.0)),
    (2, false, 90.0, (1500.0, 2400.0), (1047.0, 2490.0), (1359.0, 2410.0)),
    (2, false, 180.0, (1500.0, 2400.0), (797.0, 2400.0), (1109.0, 2320.0)),
    (2, false, 270.0, (1500.0, 2400.0), (987.0, 2250.0), (1299.0, 2170.0)),
    (5, false, 30.0, (1500.0, 3300.0), (1509.0, 3258.0), (1639.0, 3350.0)),
    (5, false, 45.0, (1500.0, 3300.0), (1496.0, 3288.0), (1626.0, 3380.0)),
    (5, false, 90.0, (1500.0, 3300.0), (1420.0, 3344.0), (1550.0, 3436.0)),
    (5, false, 180.0, (1500.0, 3300.0), (1270.0, 3254.0), (1400.0, 3346.0)),
    (5, false, 270.0, (1500.0, 3300.0), (1360.0, 3104.0), (1490.0, 3196.0)),
    (8, false, 30.0, (1500.0, 4200.0), (2014.0, 4204.0), (1962.0, 4124.0)),
    (8, false, 45.0, (1500.0, 4200.0), (1992.0, 4234.0), (1940.0, 4154.0)),
    (8, false, 90.0, (1500.0, 4200.0), (1793.0, 4290.0), (1741.0, 4210.0)),
    (8, false, 180.0, (1500.0, 4200.0), (1743.0, 4200.0), (1691.0, 4120.0)),
    (8, false, 270.0, (1500.0, 4200.0), (1733.0, 4050.0), (1681.0, 3970.0)),
    (1, true, 30.0, (1740.0, 5500.0), (2080.0, 5833.0), (2172.0, 5801.0)),
    (1, true, 45.0, (1740.0, 5500.0), (2045.0, 5880.0), (2137.0, 5848.0)),
    (1, true, 90.0, (1740.0, 5500.0), (1829.0, 5871.0), (1921.0, 5839.0)),
    (1, true, 180.0, (1740.0, 5500.0), (1839.0, 5621.0), (1931.0, 5589.0)),
    (1, true, 270.0, (1740.0, 5500.0), (1889.0, 5631.0), (1981.0, 5599.0)),
    (2, true, 30.0, (1740.0, 6400.0), (2434.0, 6456.0), (2172.0, 6596.0)),
    (2, true, 45.0, (1740.0, 6400.0), (2399.0, 6476.0), (2137.0, 6616.0)),
    (2, true, 90.0, (1740.0, 6400.0), (2183.0, 6490.0), (1921.0, 6630.0)),
    (2, true, 180.0, (1740.0, 6400.0), (2193.0, 6340.0), (1931.0, 6480.0)),
    (2, true, 270.0, (1740.0, 6400.0), (2243.0, 6250.0), (1981.0, 6390.0)),
    (5, true, 30.0, (1740.0, 7300.0), (1934.0, 7310.0), (1849.0, 7622.0)),
    (5, true, 45.0, (1740.0, 7300.0), (1909.0, 7330.0), (1824.0, 7642.0)),
    (5, true, 90.0, (1740.0, 7300.0), (1815.0, 7344.0), (1730.0, 7656.0)),
    (5, true, 180.0, (1740.0, 7300.0), (1725.0, 7194.0), (1640.0, 7506.0)),
    (5, true, 270.0, (1740.0, 7300.0), (1875.0, 7104.0), (1790.0, 7416.0)),
    (8, true, 30.0, (1740.0, 8200.0), (1434.0, 8256.0), (1526.0, 8396.0)),
    (8, true, 45.0, (1740.0, 8200.0), (1418.0, 8276.0), (1510.0, 8416.0)),
    (8, true, 90.0, (1740.0, 8200.0), (1447.0, 8290.0), (1539.0, 8430.0)),
    (8, true, 180.0, (1740.0, 8200.0), (1257.0, 8140.0), (1349.0, 8280.0)),
    (8, true, 270.0, (1740.0, 8200.0), (1507.0, 8050.0), (1599.0, 8190.0)),
];

/// (place, origin of the part, designator, its position) of a part with the outline ±83, ±43 off the whole mils.
type OffGrid = (i64, (f64, f64), &'static str, (f64, f64));
#[rustfmt::skip]
const OFF_GRID: [OffGrid; 4] = [
    (1, (700.3, 1500.7), "D000", (623.0, 1570.0)),
    (2, (1500.3, 1500.7), "D014", (1181.0, 1471.0)),
    (4, (3100.3, 1500.7), "D042", (2990.0, 1570.0)),
    (9, (7100.3, 1500.7), "D112", (6977.0, 1372.0)),
];

/// (angle of both strings before the part went to the bottom side, place, left end of the outline, x of the designator
/// and of the comment): the designator is the left one on the board there too.
type Below = (f64, i64, f64, f64, f64);
#[rustfmt::skip]
const UPRIGHT_BELOW: [Below; 6] = [
    (90.0, 1, 795.0, 1271.0, 1383.0),
    (90.0, 5, 5595.0, 5744.0, 5856.0),
    (90.0, 8, 9195.0, 8997.0, 9109.0),
    (270.0, 1, 1995.0, 2531.0, 2623.0),
    (270.0, 5, 6795.0, 7004.0, 7096.0),
    (270.0, 8, 795.0, 657.0, 749.0),
];

/// A silkscreen rectangle drawn with lines of `width`.
fn frame(b: &mut BoardBuilder, c: ComponentId, at: Point, r: [f64; 4], width: f64) {
    let [l, d, r, u] = r;
    let corners = [(l, d), (r, d), (r, u), (l, u)].map(|(x, y)| at + Point::mil(x, y));
    for k in 0..4 {
        let silk = Layer::Overlay(Side::Top);
        let t = b.add_track(silk, corners[k], corners[(k + 1) % 4], mil(width), None);
        b.track_mut(t).unwrap().component = Some(c);
    }
}

pub(super) fn string(
    b: &mut BoardBuilder,
    c: ComponentId,
    role: TextRole,
    words: &str,
    place: i64,
) -> TextId {
    let at = b.board().component(c).unwrap().position;
    let t = b.add_text(Layer::Overlay(Side::Top), at, mil(60.0), words);
    let x = b.text_mut(t).unwrap();
    (x.component, x.role, x.stroke_width) = (Some(c), role, mil(6.0));
    x.auto_place = AutoPlace::from_code(place);
    t
}

/// The lopsided part of the measurement at 0 degrees: pads of 60 × 60 mil at (0, 0) and (200, 0), the second one with a
/// mask 24 mil larger, a silkscreen frame from (−100, −150) to (340, 90) with lines of 10 mil.
pub(super) fn lopsided(at: (f64, f64)) -> (BoardBuilder, ComponentId) {
    let at = Point::mil(at.0, at.1);
    let mut b = BoardBuilder::new(2, 0);
    let c = b.add_component("X", "B", at, 0.0, Side::Top);
    for (name, x, mask) in [("1", 0.0, 4.0), ("2", 200.0, 24.0)] {
        let shape = PadShape::rect(mil(60.0), mil(60.0));
        let (to, top) = (at + Point::mil(x, 0.0), Layer::Copper(0));
        let p = b.add_smd_pad(Some(c), name, to, top, shape, None);
        b.pad_mut(p).unwrap().solder_mask = Expansion::Manual(mil(mask));
    }
    frame(&mut b, c, at, [-100.0, -150.0, 340.0, 90.0], 10.0);
    (b, c)
}

/// To the bottom side, at 0 degrees there.
fn to_bottom(b: &mut BoardBuilder, c: ComponentId) {
    let at = b.board().component(c).unwrap().position;
    b.flip_component(c, at.x);
    b.rotate_component(c, at, 180.0);
    assert_eq!(b.board().component(c).unwrap().rotation, 0.0);
}

/// The strings go to their places: a rotation by nothing works them out like any other.
pub(super) fn place(b: &mut BoardBuilder, c: ComponentId) {
    let at = b.board().component(c).unwrap().position;
    assert!(b.turn_component(c, at, 0.0));
}

fn stands(b: &Board, t: TextId, at: (f64, f64), what: &str) {
    let t = b.texts().get(t).unwrap();
    assert_eq!(t.position, Point::mil(at.0, at.1), "{} {what}", t.text);
}

#[test]
fn level_strings_at_all_places_on_both_sides() {
    for row in LEVEL {
        let (number, bottom, origin, name, designator, comment) = row;
        let (mut b, c) = lopsided(origin);
        let d = string(&mut b, c, TextRole::Designator, name, number);
        let m = string(&mut b, c, TextRole::Comment, "Cmgy", 10 - number);
        b.text_mut(m).unwrap().stroke_width = mil(12.0);
        if bottom {
            to_bottom(&mut b, c);
        }
        for t in [d, m] {
            b.text_mut(t).unwrap().rotation = 0.0;
        }
        place(&mut b, c);
        stands(b.board(), d, designator, &format!("{row:?}"));
        stands(b.board(), m, comment, &format!("{row:?}"));
    }
}

#[test]
fn a_level_and_an_upright_string_at_one_place_after_a_rotation() {
    for row in TURNED {
        let (place, bottom, deg, origin, designator, comment) = row;
        let (mut b, c) = lopsided(origin);
        // the lengths of the designators in the measurement
        let name = if bottom { "D100" } else { "D000" };
        let d = string(&mut b, c, TextRole::Designator, name, place);
        let m = string(&mut b, c, TextRole::Comment, "Cmgy", place);
        if bottom {
            to_bottom(&mut b, c);
        }
        b.text_mut(d).unwrap().rotation = 0.0;
        b.text_mut(m).unwrap().rotation = 90.0;
        assert!(b.turn_component(c, Point::mil(origin.0, origin.1), deg));
        stands(b.board(), d, designator, &format!("{row:?}"));
        stands(b.board(), m, comment, &format!("{row:?}"));
        let angle = |t| b.board().texts().get(t).unwrap().rotation;
        assert_eq!((angle(d), angle(m)), (0.0, 90.0));
    }
}

#[test]
fn positions_are_whole_mils_of_the_board() {
    for row in OFF_GRID {
        let (number, origin, name, designator) = row;
        let mut b = BoardBuilder::new(2, 0);
        let at = Point::mil(origin.0, origin.1);
        let c = b.add_component("X", "A", at, 0.0, Side::Top);
        frame(&mut b, c, at, [-80.0, -40.0, 80.0, 40.0], 6.0);
        let d = string(&mut b, c, TextRole::Designator, name, number);
        place(&mut b, c);
        stands(b.board(), d, designator, &format!("{row:?}"));
    }
}

/// Exact halves of a mil go to the even one: 2983.5 to 2984, 1076.5 to 1076.
#[test]
fn a_half_mil_goes_to_the_even_one() {
    let mut b = BoardBuilder::new(2, 0);
    let at = Point::mil(3000.0, 1000.0);
    let c = b.add_component("X", "A", at, 0.0, Side::Top);
    // outline ±21.5, ±51.5
    frame(&mut b, c, at, [-19.0, -49.0, 19.0, 49.0], 5.0);
    let d = string(&mut b, c, TextRole::Designator, "R20", 1);
    b.text_mut(d).unwrap().stroke_width = mil(5.0);
    place(&mut b, c);
    stands(b.board(), d, (2984.0, 1076.0), "halves");
}

/// The angle goes to the nearest quarter turn, a half of one to the even neighbour, whatever the part does.
#[test]
fn the_angle_of_a_string_goes_to_a_quarter_turn() {
    for (before, after) in [
        (30.0, 0.0),
        (45.0, 0.0),
        (60.0, 90.0),
        (135.0, 180.0),
        (315.0, 0.0),
    ] {
        for deg in [30.0, 45.0, 90.0, 180.0, 270.0] {
            let (mut b, c) = lopsided((1000.0, 1000.0));
            let d = string(&mut b, c, TextRole::Designator, "D000", 4);
            b.text_mut(d).unwrap().rotation = before;
            b.turn_component(c, Point::mil(1000.0, 1000.0), deg);
            assert_eq!(b.board().texts().get(d).unwrap().rotation, after);
            b.text_mut(d).unwrap().rotation = before;
            b.turn_over_component(c, mil(1000.0));
            let mirrored = (360.0 - after) % 360.0;
            assert_eq!(b.board().texts().get(d).unwrap().rotation, mirrored);
        }
    }
}

/// What the measurement says in words, for two strings of one direction at one place: the gap between them, which one
/// is next to the part, and the middle of the gap. A hidden one takes no room.
#[test]
fn two_strings_of_one_direction_make_room_for_each_other() {
    let near = |a: f64, b: f64, what: &str| assert!((a - b).abs() <= 1.0, "{a}, {b}: {what}");
    // outline of the part from its origin on the top side: x −105 … 345, y −155 … 95
    for angle in [0.0, 90.0] {
        for number in 1..=9 {
            let what = format!("place {number}, {angle} degrees");
            let (mut b, c) = lopsided((0.0, 0.0));
            let d = string(&mut b, c, TextRole::Designator, "D000", number);
            let m = string(&mut b, c, TextRole::Comment, "D000", number);
            for t in [d, m] {
                b.text_mut(t).unwrap().rotation = angle;
            }
            place(&mut b, c);
            let at = |t| b.board().texts().get(t).unwrap().position;
            let to_mil = tr_model::units::to_mil;
            // both strings are 71.98 high: level strings differ by it and the gap in y, upright ones in x
            let step = 71.9806 + 20.0;
            let (dx, dy) = (to_mil(at(m).x - at(d).x), to_mil(at(m).y - at(d).y));
            // the place across the strings, from its lower to its upper edge, and the part there
            let (next, lo, hi, x) = if angle == 0.0 {
                near(dx, 0.0, &what);
                near(dy, -step, &what);
                (
                    ["up", "middle", "down"][(number - 1) as usize % 3],
                    -155.0,
                    95.0,
                    to_mil(at(m).y) - 6.0,
                )
            } else {
                near(dx, step, &what);
                near(dy, 0.0, &what);
                // an upright string reaches from x − 65.98 to x + 6
                (
                    ["down", "middle", "up"][(number - 1) as usize / 3],
                    -105.0,
                    345.0,
                    to_mil(at(d).x) - 65.9806,
                )
            };
            let from = match next {
                "up" => hi + 20.0,
                "down" => lo - 20.0 - 71.9806 - step,
                _ => (lo + hi) / 2.0 - 10.0 - 71.9806,
            };
            near(x, from, &what);
            b.text_mut(d).unwrap().hidden = true;
            place(&mut b, c);
            let alone = b.board().texts().get(m).unwrap().position;
            b.remove(d);
            place(&mut b, c);
            assert_eq!(alone, b.board().texts().get(m).unwrap().position);
        }
    }
}

#[test]
fn two_upright_strings_on_the_bottom_side_keep_their_order_on_the_board() {
    for row in UPRIGHT_BELOW {
        let (angle, number, left, designator, comment) = row;
        let (mut b, c) = lopsided((left + 105.0, 5000.0));
        let d = string(&mut b, c, TextRole::Designator, "D000", number);
        let m = string(&mut b, c, TextRole::Comment, "Cmgy", number);
        to_bottom(&mut b, c);
        for t in [d, m] {
            b.text_mut(t).unwrap().rotation = 360.0 - angle;
        }
        place(&mut b, c);
        for (t, x) in [(d, designator), (m, comment)] {
            let at = b.board().texts().get(t).unwrap().position;
            assert_eq!(at.x, mil(x), "{row:?}");
        }
    }
}

/// An inverted string has its border around it (measured with 20 mil).
#[test]
fn the_border_of_an_inverted_string_counts() {
    let at = |border| {
        let (mut b, c) = lopsided((1000.0, 1000.0));
        let d = string(&mut b, c, TextRole::Designator, "D000", 1);
        b.text_mut(d).unwrap().inverted = border;
        place(&mut b, c);
        b.board().texts().get(d).unwrap().position
    };
    let border = Some((mil(20.0), mil(20.0)));
    assert_eq!(at(border) - at(None), Point::mil(20.0, 20.0));
}
