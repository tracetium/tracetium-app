//! The IEEE symbols of a pin (record 2 `Symbol_Inner`, `Symbol_InnerEdge`, `Symbol_OuterEdge`, `Symbol_Outer`; QUEUE
//! Q-228): the negation dot, clock, open collector, Schmitt trigger and the other shapes 1 to 35.
//!
//! Measured in the reference (own sheets with a pin on the right side of a part, every value in every key, read from
//! the vector export, ±1 mil). Distances from the body end of the pin (its `Location`) outward along the pin, mil:
//! - A shape has its own place, whichever of the inner, inner edge and outer edge keys holds it ([`SHAPES`]). The outer
//!   key alone draws it 60 mil nearer to the body.
//! - Two symbols on the same side make room for each other: the inner one lies 60 mil further in when the inner edge is
//!   set too, the outer one 60 mil further out when the outer edge is set too (so at its own place).
//! - The shapes are listed for a pin to the right. One pointing up turns them by 90°, one pointing left or down mirrors
//!   that: a shape stays above a horizontal pin and left of a vertical one. Only the Schmitt trigger and the digital
//!   signal turn with the pin ([`turned`]). The pin length changes nothing.
//! - The outline is a hairline; `Symbol_LineWidth` 1 to 3 gives it the width of the other sheet lines of that class
//!   ([`line_class`]). The pin line and the direction arrow of the pin keep theirs. The dot and the flow arrows are filled #F8FCFF and cover the pin line.
//! - The direction arrow of an Input pin ([`crate::pinsym`]) takes the place of the outer symbol: 60 mil further out
//!   behind an outer edge symbol, not drawn when the outer key is set. The arrows of I/O and Output pins do the same.
//! - The name moves behind the inner symbols: it ends 48 to 52 mil further in than their inner end.
//!
//! UNVERIFIED: the shifts for pairs of shapes other than the measured ones, all shapes on a vertical pin in keys other
//! than the outer edge, a turned part, the arrow of a pin with a `Symbol_LineWidth`. A value outside 1 to 35 draws nothing.
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point, Rect};

/// How far the second symbol of a side moves, and how much nearer the outer key alone draws its shape (mil).
pub const STEP_MIL: f64 = 60.0;
/// From the inner end of the inner symbols to the name (mil).
pub const NAME_GAP_MIL: f64 = 50.0;
/// The two shapes that turn with the pin instead of being mirrored: Schmitt trigger and digital signal in.
const SCHMITT: usize = 13;
const DIGITAL: usize = 25;
/// Straight pieces a curve is drawn with.
const CURVE_STEPS: usize = 12;

/// One stroke of a shape in mil: along the pin (outward), across it (up).
enum Stroke {
    /// Open polyline.
    Line(&'static [(i16, i16)]),
    /// Closed outline.
    Loop(&'static [(i16, i16)]),
    /// Closed outline with the fill (convex).
    Filled(&'static [(i16, i16)]),
    /// Chain of cubic curves: the start, then two control points and the end of each.
    Curve(&'static [(i16, i16)]),
    /// Closed chain of curves with the fill (convex).
    FilledCurve(&'static [(i16, i16)]),
}
use Stroke::{Curve, Filled, FilledCurve, Line, Loop};

/// The measured shapes; the value of the key minus one is the index.
#[rustfmt::skip]
const SHAPES: [&[Stroke]; 35] = [
    // 1: dot
    &[
        FilledCurve(&[(0, 0), (0, 16), (13, 30), (30, 30), (47, 30), (60, 16), (60, 0), (60, -16), (47, -30),
            (30, -30), (13, -30), (0, -16), (0, 0)]),
    ],
    // 2: right to left signal flow
    &[Filled(&[(120, 20), (60, 0), (120, -20)])],
    // 3: clock
    &[Line(&[(0, 20), (-40, 0), (0, -20)])],
    // 4: active low input
    &[Loop(&[(0, 0), (60, 30), (60, 0)])],
    // 5: analog signal in
    &[
        Line(&[(110, 40), (110, 60)]),
        Line(&[(70, 40), (70, 60)]),
        Curve(&[(110, 60), (110, 71), (101, 80), (90, 80), (79, 80), (70, 71), (70, 60)]),
    ],
    // 6: not logic connection
    &[Line(&[(70, -20), (110, 20)]), Line(&[(70, 20), (110, -20)])],
    // 7: shift right
    &[Line(&[(0, 0), (60, 30), (60, 0), (120, 0), (60, 0), (60, -30), (0, 0)])],
    // 8: postponed output
    &[Line(&[(-60, 20), (-20, 20), (-20, -20)])],
    // 9: open collector
    &[Loop(&[(-20, 0), (-40, -20), (-60, 0), (-40, 20)]), Line(&[(-60, -20), (-20, -20)])],
    // 10: high impedance
    &[Loop(&[(-20, 20), (-60, 20), (-40, -20)])],
    // 11: high current
    &[Loop(&[(-20, 0), (-60, 20), (-60, -20)])],
    // 12: pulse
    &[Line(&[(-20, 0), (-60, 0), (-60, 40), (-100, 40), (-100, 0), (-140, 0)])],
    // 13: Schmitt trigger
    &[Loop(&[(-180, -40), (-140, -30), (-140, 30), (-20, 40), (-60, 30), (-60, -30)])],
    // 14: delay
    &[Line(&[(0, 20), (0, -20)]), Line(&[(0, 0), (100, 0)]), Line(&[(100, 20), (100, -20)])],
    // 15: group line
    &[Line(&[(0, 110), (30, 110), (30, -110), (0, -110)])],
    // 16: group binary
    &[Line(&[(10, 0), (20, 10), (20, 20), (30, 30), (20, 40), (20, 50), (10, 60)])],
    // 17: active low output
    &[Line(&[(60, 0), (0, 30)])],
    // 18: pi
    &[
        Line(&[(-40, 40), (50, 40)]),
        Line(&[(-20, 40), (-30, -50)]),
        Curve(&[(31, 31), (26, -7), (46, -44), (80, -61)]),
    ],
    // 19: greater or equal
    &[Line(&[(0, 60), (120, 0), (0, -60)]), Line(&[(0, -80), (120, -20)])],
    // 20: less or equal
    &[Line(&[(120, 60), (0, 0), (120, -60)]), Line(&[(0, -20), (120, -80)])],
    // 21: sigma
    &[Line(&[(20, 20), (10, 30), (-30, 30), (-20, 0), (-40, -40), (10, -40), (20, -30)])],
    // 22: open collector with pull-up
    &[
        Loop(&[(-20, 0), (-40, -20), (-60, 0), (-40, 20)]),
        Line(&[(-60, -20), (-20, -20)]),
        Line(&[(-60, 0), (-20, 0)]),
    ],
    // 23: open emitter
    &[Loop(&[(-40, 20), (-20, 0), (-40, -20), (-60, 0)]), Line(&[(-60, 20), (-20, 20)])],
    // 24: open emitter with pull-up
    &[Loop(&[(-40, 20), (-20, 0), (-40, -20), (-60, 0)]), Line(&[(-60, 20), (-20, 20)]), Line(&[(-60, 0), (-20, 0)])],
    // 25: digital signal in
    &[
        Line(&[(70, 40), (120, 40)]),
        Line(&[(90, 60), (140, 60)]),
        Line(&[(80, 30), (110, 70)]),
        Line(&[(100, 30), (130, 70)]),
    ],
    // 26: AND
    &[
        Curve(&[(400, -200), (510, -200), (600, -110), (600, 0), (600, 110), (510, 200), (400, 200)]),
        Line(&[(400, 200), (0, 200), (0, -200), (400, -200)]),
    ],
    // 27: inverter
    &[Loop(&[(0, 200), (0, -200), (400, 0)])],
    // 28: OR
    &[
        Curve(&[(-2, -198), (107, -89), (107, 89), (-2, 198)]),
        Line(&[(0, 200), (300, 200)]),
        Line(&[(0, -200), (300, -200)]),
        Line(&[(0, 100), (60, 100)]),
        Line(&[(0, -100), (60, -100)]),
        Curve(&[(646, 0), (575, 124), (443, 200), (300, 200)]),
        Curve(&[(300, -200), (443, -200), (575, -124), (646, 0)]),
    ],
    // 29: XOR
    &[
        Curve(&[(48, -198), (157, -89), (157, 89), (48, 198)]),
        Curve(&[(-2, -198), (107, -89), (107, 89), (-2, 198)]),
        Line(&[(50, 200), (350, 200)]),
        Line(&[(50, -200), (350, -200)]),
        Line(&[(0, 100), (60, 100)]),
        Line(&[(0, -100), (60, -100)]),
        Curve(&[(696, 0), (625, 124), (493, 200), (350, 200)]),
        Curve(&[(350, -200), (493, -200), (625, -124), (696, 0)]),
    ],
    // 30: shift left
    &[Line(&[(-80, 0), (-50, 0), (-50, 20), (-20, 0), (-50, -20), (-50, 0)])],
    // 31: input and output
    &[Filled(&[(60, 0), (0, 20), (60, 40)]), Filled(&[(70, 0), (130, 20), (70, 40)])],
    // 32: open circuit output
    &[Loop(&[(-20, 0), (-40, -20), (-60, 0), (-40, 20)])],
    // 33: left to right signal flow
    &[Filled(&[(120, 0), (60, 20), (60, -20)])],
    // 34: bidirectional signal flow
    &[Filled(&[(120, 20), (60, 0), (120, -20)]), Filled(&[(130, 20), (130, -20), (190, 0)])],
    // 35: a resistor under a bar (no name known)
    &[
        Line(&[(-80, 30), (-20, 30)]),
        Line(&[(-50, 30), (-50, 20), (-30, 15), (-70, 5), (-30, -5), (-70, -15), (-50, -20), (-50, -30)]),
    ],
];

/// One path to draw in sheet coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub points: Vec<Point>,
    pub closed: bool,
    pub filled: bool,
}

/// Valid value of a symbol key (1 to 35), `None` for no symbol and for a value that is no symbol.
fn value(o: &SchObject, key: &str) -> Option<usize> {
    let v = usize::try_from(o.props.get_i64(key)?).ok()?;
    (1..=SHAPES.len()).contains(&v).then_some(v)
}

/// The symbols of a pin as (value, shift outward in mil), in the order they are drawn.
fn placed(o: &SchObject) -> Vec<(usize, f64)> {
    if o.kind != SchKind::Pin {
        return Vec::new();
    }
    let inner_edge = value(o, "Symbol_InnerEdge");
    let outer_edge = value(o, "Symbol_OuterEdge");
    let inner_shift = if inner_edge.is_some() { -STEP_MIL } else { 0.0 };
    let outer_shift = if outer_edge.is_some() { 0.0 } else { -STEP_MIL };
    [
        (value(o, "Symbol_Inner"), inner_shift),
        (inner_edge, 0.0),
        (outer_edge, 0.0),
        (value(o, "Symbol_Outer"), outer_shift),
    ]
    .into_iter()
    .filter_map(|(v, shift)| Some((v?, shift)))
    .collect()
}

/// Number of symbols the pin carries.
pub fn count(o: &SchObject) -> usize {
    placed(o).len()
}

/// Line width class of the symbols' outlines, `None` for the hairline (0, no key, or a value that is no class).
pub fn line_class(o: &SchObject) -> Option<u8> {
    let class = u8::try_from(o.props.get_i64("Symbol_LineWidth")?).ok()?;
    (1..=3).contains(&class).then_some(class)
}

/// Where the direction arrow of the pin starts (mil from the body edge); `None` = an outer symbol replaces it.
pub fn arrow_shift(o: &SchObject) -> Option<f64> {
    if value(o, "Symbol_Outer").is_some() {
        return None;
    }
    let behind = value(o, "Symbol_OuterEdge").is_some();
    Some(if behind { STEP_MIL } else { 0.0 })
}

/// Distance of the name from the body edge into the body (mil): `usual`, or behind the inner symbols.
pub fn name_along(o: &SchObject, usual: f64) -> f64 {
    let inner_edge = value(o, "Symbol_InnerEdge");
    let shift = if inner_edge.is_some() { STEP_MIL } else { 0.0 };
    let depth = |v: Option<usize>, shift: f64| v.map(|v| shift - inner_end(v));
    [
        depth(value(o, "Symbol_Inner"), shift),
        depth(inner_edge, 0.0),
    ]
    .into_iter()
    .flatten()
    .filter(|d| *d > 0.0)
    .fold(usual, |far, d| far.max(d + NAME_GAP_MIL))
}

/// The innermost point of a shape along the pin (mil).
fn inner_end(v: usize) -> f64 {
    let xs = SHAPES[v - 1].iter().flat_map(|s| flat(s).0);
    xs.map(|(x, _)| x).fold(f64::INFINITY, f64::min)
}

/// Points of a stroke in mil (curves as straight pieces), closed, filled.
fn flat(s: &Stroke) -> (Vec<(f64, f64)>, bool, bool) {
    let f = |p: &(i16, i16)| (f64::from(p.0), f64::from(p.1));
    let straight = |p: &[(i16, i16)]| p.iter().map(f).collect::<Vec<_>>();
    match s {
        Line(p) => (straight(p), false, false),
        Loop(p) => (straight(p), true, false),
        Filled(p) => (straight(p), true, true),
        Curve(p) => (curve(&straight(p)), false, false),
        FilledCurve(p) => {
            let mut pts = curve(&straight(p));
            pts.pop(); // the end is the start
            (pts, true, true)
        }
    }
}

fn curve(p: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = vec![p[0]];
    for start in (0..p.len() - 1).step_by(3) {
        let q = &p[start..start + 4];
        for step in 1..=CURVE_STEPS {
            let t = step as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let sum = |c: fn(&(f64, f64)) -> f64| q.iter().zip(w).map(|(a, k)| c(a) * k).sum();
            out.push((sum(|a| a.0), sum(|a| a.1)));
        }
    }
    out
}

/// A point of shape `v` (mil outward along the pin, mil up) on a pin of the orientation, relative to the body end.
fn turned(v: usize, orientation: u8, x: f64, y: f64) -> (f64, f64) {
    match (orientation & 3, v) {
        (0, _) => (x, y),
        (1, _) => (-y, x),
        (2, SCHMITT) => (-x, -y),
        (3, SCHMITT) => (y, -x),
        (2, DIGITAL) => (-x, 90.0 - y),
        (3, DIGITAL) => (y - 90.0, 30.0 - x),
        (2, _) => (-x, y),
        _ => (-y, -x),
    }
}

/// Everything the symbols of a pin draw, in drawing order.
pub fn marks(o: &SchObject) -> Vec<Mark> {
    let mut out = Vec::new();
    for (v, shift) in placed(o) {
        for s in SHAPES[v - 1] {
            let (pts, closed, filled) = flat(s);
            let at = |&(x, y): &(f64, f64)| {
                let (dx, dy) = turned(v, o.orientation, x + shift, y);
                Point::new(
                    o.location.x.saturating_add(mil(dx)),
                    o.location.y.saturating_add(mil(dy)),
                )
            };
            out.push(Mark {
                points: pts.iter().map(at).collect(),
                closed,
                filled,
            });
        }
    }
    out
}

/// Box around the symbols of a pin (`None` without a symbol): the large gates reach far beyond the pin.
pub fn extent(o: &SchObject) -> Option<Rect> {
    let mut points = marks(o).into_iter().flat_map(|m| m.points);
    let first = points.next()?;
    let mut r = Rect::new(first, first);
    points.for_each(|p| r.include(p));
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchId;

    fn pin(orientation: u8, keys: &[(&str, i64)]) -> SchObject {
        let mut o = SchObject::new(SchId(1), SchKind::Pin);
        o.location = Point::new(mil(2000.0), mil(1000.0));
        o.pin_length = mil(300.0);
        o.orientation = orientation;
        for (k, v) in keys {
            o.props.set(k, v.to_string());
        }
        o
    }

    /// (min x, max x, min y, max y) of the symbols in mil from the body end.
    fn span(o: &SchObject) -> (i64, i64, i64, i64) {
        let r = extent(o).expect("a symbol");
        let m = |v: i64, at: i64| ((v - mil(at as f64)) as f64 / mil(1.0) as f64).round() as i64;
        (
            m(r.min.x, 2000),
            m(r.max.x, 2000),
            m(r.min.y, 1000),
            m(r.max.y, 1000),
        )
    }

    #[test]
    fn each_shape_has_its_measured_box() {
        // (value, inner end, outer end, lowest, highest), read off the measured outlines
        #[rustfmt::skip]
        let want = [
            (1, 0, 60, -30, 30), (2, 60, 120, -20, 20), (3, -40, 0, -20, 20), (4, 0, 60, 0, 30),
            (5, 70, 110, 40, 80), (6, 70, 110, -20, 20), (7, 0, 120, -30, 30), (8, -60, -20, -20, 20),
            (9, -60, -20, -20, 20), (10, -60, -20, -20, 20), (11, -60, -20, -20, 20), (12, -140, -20, 0, 40),
            (13, -180, -20, -40, 40), (14, 0, 100, -20, 20), (15, 0, 30, -110, 110), (16, 10, 30, 0, 60),
            (17, 0, 60, 0, 30), (18, -40, 80, -61, 40), (19, 0, 120, -80, 60), (20, 0, 120, -80, 60),
            (21, -40, 20, -40, 30), (22, -60, -20, -20, 20), (23, -60, -20, -20, 20), (24, -60, -20, -20, 20),
            (25, 70, 140, 30, 70), (26, 0, 600, -200, 200), (27, 0, 400, -200, 200), (28, -2, 646, -200, 200),
            (29, -2, 696, -200, 200), (30, -80, -20, -20, 20), (31, 0, 130, 0, 40), (32, -60, -20, -20, 20),
            (33, 60, 120, -20, 20), (34, 60, 190, -20, 20), (35, -80, -20, -30, 30),
        ];
        assert_eq!(want.len(), SHAPES.len());
        for (v, a, b, c, d) in want {
            for key in ["Symbol_Inner", "Symbol_InnerEdge", "Symbol_OuterEdge"] {
                assert_eq!(span(&pin(0, &[(key, v)])), (a, b, c, d), "{key}={v}");
            }
            let outer = span(&pin(0, &[("Symbol_Outer", v)]));
            assert_eq!(outer, (a - 60, b - 60, c, d), "Symbol_Outer={v}");
            // the other sides: above a horizontal pin, left of a vertical one; two shapes turn with the pin
            let side = |orientation| span(&pin(orientation, &[("Symbol_OuterEdge", v)]));
            assert_eq!(side(1), (-d, -c, a, b), "up {v}");
            let (left, down) = match v {
                13 => ((20, 180, -40, 40), (-40, 40, 20, 180)),
                25 => ((-140, -70, 20, 60), (-60, -20, -110, -40)),
                _ => ((-b, -a, c, d), (-d, -c, -b, -a)),
            };
            assert_eq!(side(2), left, "left {v}");
            assert_eq!(side(3), down, "down {v}");
        }
    }

    #[test]
    fn two_symbols_of_a_side_make_room() {
        // open collector inside next to the clock on the inner edge: 120 to 80 in
        let o = pin(0, &[("Symbol_Inner", 9), ("Symbol_InnerEdge", 3)]);
        assert_eq!(span(&o), (-120, 0, -20, 20));
        assert_eq!(count(&o), 2);
        // the flow arrow outside: 0 to 60 alone, 60 to 120 behind the dot
        assert_eq!(span(&pin(0, &[("Symbol_Outer", 33)])).1, 60);
        let o = pin(0, &[("Symbol_Outer", 33), ("Symbol_OuterEdge", 1)]);
        assert_eq!(span(&o), (0, 120, -30, 30));
        // keys of the two sides do not touch each other
        let o = pin(0, &[("Symbol_InnerEdge", 3), ("Symbol_OuterEdge", 1)]);
        assert_eq!(span(&o), (-40, 60, -30, 30));
    }

    #[test]
    fn only_the_dot_and_the_flow_arrows_are_filled() {
        for v in 1..=35 {
            let m = marks(&pin(0, &[("Symbol_Outer", v)]));
            let filled = m.iter().filter(|m| m.filled).count();
            let want = match v {
                1 | 2 | 33 => 1,
                31 | 34 => 2,
                _ => 0,
            };
            assert_eq!(filled, want, "{v}");
            assert!(m.iter().all(|m| m.closed || !m.filled));
        }
        // the dot is round: every point 30 mil from its centre (the measured control points give ±1 mil)
        for p in &marks(&pin(0, &[("Symbol_OuterEdge", 1)]))[0].points {
            let (x, y) = (p.x - mil(2030.0), p.y - mil(1000.0));
            let r = (x as f64).hypot(y as f64) / mil(1.0) as f64;
            assert!((r - 30.0).abs() < 1.0, "{r}");
        }
    }

    #[test]
    fn a_value_that_is_no_symbol_draws_nothing_and_never_panics() {
        for v in [
            "0",
            "36",
            "-1",
            "256",
            "9223372036854775807",
            "99999999999999999999",
            "x",
            "",
        ] {
            let mut o = pin(0, &[]);
            o.props.set("Symbol_Outer", v);
            assert!(marks(&o).is_empty(), "{v}");
            assert_eq!(arrow_shift(&o), Some(0.0), "{v}");
            assert_eq!(name_along(&o, 69.5), 69.5, "{v}");
        }
        let mut far = pin(0, &[("Symbol_Outer", 29)]);
        far.location = Point::new(i64::MAX, i64::MIN);
        assert_eq!(count(&far), 1);
        assert!(extent(&far).is_some());
    }

    #[test]
    fn only_the_classes_1_to_3_widen_the_outline() {
        for (stored, class) in [(0, None), (1, Some(1)), (3, Some(3)), (4, None), (-1, None)] {
            let o = pin(0, &[("SymBol_LineWidth", stored)]);
            assert_eq!(line_class(&o), class, "{stored}");
        }
        assert_eq!(line_class(&pin(0, &[])), None);
    }

    #[test]
    fn arrow_and_name_follow_the_symbols() {
        assert_eq!(arrow_shift(&pin(0, &[])), Some(0.0));
        assert_eq!(arrow_shift(&pin(0, &[("Symbol_OuterEdge", 1)])), Some(60.0));
        assert_eq!(arrow_shift(&pin(0, &[("Symbol_Outer", 1)])), None);
        // measured: 228 behind the Schmitt trigger, 109 behind the open collector, 292 behind trigger and clock;
        // symbols outside the body leave the name alone
        assert_eq!(name_along(&pin(0, &[("Symbol_Inner", 13)]), 69.5), 230.0);
        assert_eq!(name_along(&pin(3, &[("Symbol_Inner", 9)]), 69.5), 110.0);
        let both = pin(3, &[("Symbol_Inner", 13), ("Symbol_InnerEdge", 3)]);
        assert_eq!(name_along(&both, 69.5), 290.0);
        assert_eq!(name_along(&pin(0, &[("Symbol_Inner", 1)]), 69.5), 69.5);
        assert_eq!(name_along(&pin(0, &[("Symbol_OuterEdge", 13)]), 69.5), 69.5);
    }
}
