//! The look of a No ERC marker (record 22; QUEUE Q-228, owner click-through 2026-11-21: sheet objects must look like
//! the reference).
//!
//! Measured in the reference (scratch sheet of the five `Symbol` values, Orientation 1, read from its vector export;
//! the screen captures agree within one pixel). Hot spot = (0, 0), y up, mil:
//! - `Symbol` is stored as text: `Thin Cross`, `Thick Cross`, `Small Cross`, `Checkbox`, `Triangle` (the order of the
//!   Properties combo). A marker made without a choice is a Thin Cross.
//! - Thin Cross: the two diagonals of the square +-40, hairline pen.
//! - Thick Cross: the same diagonals, the thick pen (6.66 mil, twice the export's hairline).
//! - Small Cross: the diagonals of the square +-20, thick pen.
//! - Checkbox: a hairline diagonal from the hot spot to (-20, 20); the square x -60 .. -20, y 20 .. 60 with the thick
//!   pen; a check mark (-55, 43.33) -> (-45, 33.33) -> (-25, 53.33) with the thick pen.
//! - Triangle: filled, apex on the hot spot, top edge y 46.19 from x -26.67 to 26.67 (equilateral), hairline outline.
//!
//! UNVERIFIED (not measured; listed for the RefEDA lane): the glyphs for Orientation 0, 2 and 3 – the measured
//! Orientation-1 glyph is turned by (Orientation - 1) quarter turns counter-clockwise (only the Checkbox and the
//! Triangle change); the Symbol a marker placed in the reference's own UI gets.
use tr_model::sch::SchObject;
use tr_model::units::{mil, Point, Rect};

/// Width of the thick pen (mil): twice the hairline of the reference's vector export.
pub const THICK_PEN_MIL: f64 = 6.66;

/// The stored `Symbol` of a No ERC marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoErcSymbol {
    ThinCross,
    ThickCross,
    SmallCross,
    Checkbox,
    Triangle,
}

impl NoErcSymbol {
    /// The five values in the order of the reference's Properties combo (= the stored ordinal).
    pub const ALL: [NoErcSymbol; 5] = [
        NoErcSymbol::ThinCross,
        NoErcSymbol::ThickCross,
        NoErcSymbol::SmallCross,
        NoErcSymbol::Checkbox,
        NoErcSymbol::Triangle,
    ];

    /// From the record's text (absent = Thin Cross, the value of a marker made without a choice; an unknown text is
    /// drawn as the Thin Cross too).
    pub fn of(o: &SchObject) -> NoErcSymbol {
        let t = o.props.get("Symbol").map(|s| s.trim().to_ascii_lowercase());
        match t.as_deref() {
            Some("thick cross") => NoErcSymbol::ThickCross,
            Some("small cross") => NoErcSymbol::SmallCross,
            Some("checkbox") => NoErcSymbol::Checkbox,
            Some("triangle") => NoErcSymbol::Triangle,
            _ => NoErcSymbol::ThinCross,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// One stroke of a glyph: points (sheet coordinates), closed, thick pen (else hairline).
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub pts: Vec<Point>,
    pub closed: bool,
    pub thick: bool,
}

/// The drawing of one marker: strokes, an optional filled polygon (drawn first) and the box a click selects.
#[derive(Debug, Clone, PartialEq)]
pub struct NoErcLook {
    pub symbol: NoErcSymbol,
    pub strokes: Vec<Stroke>,
    pub fill: Option<Vec<Point>>,
    pub bbox: Rect,
}

type Local = Vec<(f64, f64)>;

/// The measured Orientation-1 glyph: (points, closed, thick) strokes and the filled polygon.
fn local(sym: NoErcSymbol) -> (Vec<(Local, bool, bool)>, Option<Local>) {
    let cross = |h: f64, thick: bool| {
        vec![
            (vec![(-h, -h), (h, h)], false, thick),
            (vec![(-h, h), (h, -h)], false, thick),
        ]
    };
    match sym {
        NoErcSymbol::ThinCross => (cross(40.0, false), None),
        NoErcSymbol::ThickCross => (cross(40.0, true), None),
        NoErcSymbol::SmallCross => (cross(20.0, true), None),
        NoErcSymbol::Checkbox => (
            vec![
                (vec![(0.0, 0.0), (-20.0, 20.0)], false, false),
                (
                    vec![(-60.0, 60.0), (-20.0, 60.0), (-20.0, 20.0), (-60.0, 20.0)],
                    true,
                    true,
                ),
                (
                    vec![(-55.0, 43.33), (-45.0, 33.33), (-25.0, 53.33)],
                    false,
                    true,
                ),
            ],
            None,
        ),
        NoErcSymbol::Triangle => {
            let t = vec![(0.0, 0.0), (26.67, 46.19), (-26.67, 46.19)];
            (vec![(t.clone(), true, false)], Some(t))
        }
    }
}

/// The marker's drawing at its location, turned by its Orientation (see the module notes).
pub fn look(o: &SchObject) -> NoErcLook {
    let symbol = NoErcSymbol::of(o);
    let turns = (o.orientation as i32 + 3) % 4;
    let at = o.location;
    let place = |(x, y): (f64, f64)| {
        let (mut x, mut y) = (x, y);
        for _ in 0..turns {
            (x, y) = (-y, x);
        }
        at + Point::new(mil(x), mil(y))
    };
    let (strokes, fill) = local(symbol);
    let strokes: Vec<Stroke> = strokes
        .into_iter()
        .map(|(pts, closed, thick)| Stroke {
            pts: pts.into_iter().map(place).collect(),
            closed,
            thick,
        })
        .collect();
    let fill: Option<Vec<Point>> = fill.map(|f| f.into_iter().map(place).collect());
    let mut bbox = Rect::new(at, at);
    for p in strokes.iter().flat_map(|s| s.pts.iter()) {
        bbox = bbox.union(Rect::new(*p, *p));
    }
    NoErcLook {
        symbol,
        strokes,
        fill,
        bbox: bbox.inflate(mil(THICK_PEN_MIL / 2.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, SchKind};

    fn marker(symbol: Option<&str>, orientation: u8) -> SchObject {
        let mut o = SchObject::new(SchId(1), SchKind::NoErc);
        o.location = Point::new(mil(1000.0), mil(1000.0));
        o.orientation = orientation;
        if let Some(s) = symbol {
            o.props.set("Symbol", s);
        }
        o
    }

    fn rel(p: Point) -> (i64, i64) {
        (
            ((p.x - mil(1000.0)) as f64 / mil(1.0) as f64).round() as i64,
            ((p.y - mil(1000.0)) as f64 / mil(1.0) as f64).round() as i64,
        )
    }

    #[test]
    fn the_stored_text_picks_the_symbol() {
        assert_eq!(NoErcSymbol::of(&marker(None, 1)), NoErcSymbol::ThinCross);
        for (t, s) in [
            ("Thin Cross", NoErcSymbol::ThinCross),
            ("Thick Cross", NoErcSymbol::ThickCross),
            ("Small Cross", NoErcSymbol::SmallCross),
            ("Checkbox", NoErcSymbol::Checkbox),
            ("Triangle", NoErcSymbol::Triangle),
        ] {
            assert_eq!(NoErcSymbol::of(&marker(Some(t), 1)), s, "{t}");
            assert_eq!(NoErcSymbol::ALL[s.index()], s);
        }
    }

    #[test]
    fn crosses_have_the_measured_size_and_pen() {
        let thin = look(&marker(Some("Thin Cross"), 1));
        assert_eq!(thin.strokes.len(), 2);
        assert!(thin.strokes.iter().all(|s| !s.thick && !s.closed));
        assert_eq!(rel(thin.strokes[0].pts[0]), (-40, -40));
        assert_eq!(rel(thin.strokes[0].pts[1]), (40, 40));
        let thick = look(&marker(Some("Thick Cross"), 1));
        assert!(thick.strokes.iter().all(|s| s.thick));
        assert_eq!(rel(thick.strokes[1].pts[0]), (-40, 40));
        let small = look(&marker(Some("Small Cross"), 1));
        assert!(small.strokes.iter().all(|s| s.thick));
        assert_eq!(rel(small.strokes[1].pts[1]), (20, -20));
        // a cross looks the same in every orientation
        let small0 = look(&marker(Some("Small Cross"), 0));
        let mut a: Vec<_> = small
            .strokes
            .iter()
            .flat_map(|s| s.pts.iter().map(|p| rel(*p)))
            .collect();
        let mut b: Vec<_> = small0
            .strokes
            .iter()
            .flat_map(|s| s.pts.iter().map(|p| rel(*p)))
            .collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn checkbox_and_triangle_at_orientation_one() {
        let c = look(&marker(Some("Checkbox"), 1));
        assert_eq!(c.strokes.len(), 3);
        assert!(!c.strokes[0].thick);
        assert_eq!(rel(c.strokes[0].pts[1]), (-20, 20));
        assert!(c.strokes[1].closed && c.strokes[1].thick);
        let sq: Vec<_> = c.strokes[1].pts.iter().map(|p| rel(*p)).collect();
        assert_eq!(sq, vec![(-60, 60), (-20, 60), (-20, 20), (-60, 20)]);
        let tick: Vec<_> = c.strokes[2].pts.iter().map(|p| rel(*p)).collect();
        assert_eq!(tick, vec![(-55, 43), (-45, 33), (-25, 53)]);
        assert!(c.fill.is_none());
        let t = look(&marker(Some("Triangle"), 1));
        let f: Vec<_> = t.fill.as_ref().unwrap().iter().map(|p| rel(*p)).collect();
        assert_eq!(f, vec![(0, 0), (27, 46), (-27, 46)]);
        assert!(t.strokes[0].closed && !t.strokes[0].thick);
        // the click box holds the whole glyph
        assert!(c.bbox.contains(Point::new(mil(940.0), mil(1060.0))));
        assert!(!c.bbox.contains(Point::new(mil(1030.0), mil(1030.0))));
    }

    #[test]
    fn other_orientations_turn_the_measured_glyph() {
        // Orientation 0 = a quarter turn clockwise from the measured Orientation 1, Orientation 3 a half turn
        // (UNVERIFIED, module notes)
        let t0 = look(&marker(Some("Triangle"), 0));
        let f: Vec<_> = t0.fill.unwrap().iter().map(|p| rel(*p)).collect();
        assert_eq!(f, vec![(0, 0), (46, -27), (46, 27)]);
        let t3 = look(&marker(Some("Triangle"), 3));
        let f: Vec<_> = t3.fill.unwrap().iter().map(|p| rel(*p)).collect();
        assert_eq!(f, vec![(0, 0), (-27, -46), (27, -46)]);
    }
}
