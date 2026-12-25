//! End shapes of a drawn line (QUEUE Q-404): arrows, tails, circle and square at the ends of a polyline.
//!
//! Measured in the vector output of the reference (all shapes × all sizes at the Small width; arrows and tails also at
//! the thick widths and other sizes; both ends, sloped and vertical lines, bent lines, dashed styles):
//!
//! * The keys are `StartLineShape` / `EndLineShape` (0–6) and `LineShapeSize` (0–3, one size for both ends), 0 = no key.
//!   Only a polyline (record 6) has them; on a plain line (record 13) the reference draws nothing and drops them.
//! * Unit `a = W × (size + 1)`, W = 10 / 10 / 30 / 50 mil for the line widths Smallest … Large.
//! * The shape turns with the last leg at its end, the start is the mirror image of the end. A line shorter than its
//!   shape keeps the shape in full size. The outline is a solid stroke of the line, also when the line is dashed.
//!
//! UNVERIFIED: circle and square at the thick widths in sizes other than 1, shapes in a library symbol, and an end whose
//! last vertices lie on one point (the leg before them counts here).
use crate::sheet_entry::Shape;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Coord, Point};

/// The look of one line end; the number is the stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnd {
    Arrow = 1,
    SolidArrow,
    Tail,
    SolidTail,
    Circle,
    Square,
}

impl LineEnd {
    pub const ALL: [LineEnd; 6] = [
        LineEnd::Arrow,
        LineEnd::SolidArrow,
        LineEnd::Tail,
        LineEnd::SolidTail,
        LineEnd::Circle,
        LineEnd::Square,
    ];

    /// The shape of a stored value; `None` = no shape (0, absent, or a value that is not known).
    pub fn from_stored(v: i64) -> Option<LineEnd> {
        Self::ALL.into_iter().find(|e| *e as i64 == v)
    }
}

/// The shapes `o` stores for its start and its end; always none for anything but a polyline.
pub fn stored(o: &SchObject) -> [Option<LineEnd>; 2] {
    ["StartLineShape", "EndLineShape"].map(|k| {
        (o.kind == SchKind::Polyline)
            .then(|| o.props.get_i64(k).and_then(LineEnd::from_stored))
            .flatten()
    })
}

/// The stored size, 0 (smallest) to 3 (largest).
pub fn size(o: &SchObject) -> u8 {
    o.props.get_i64("LineShapeSize").unwrap_or(0).clamp(0, 3) as u8
}

/// The unit the shapes of `o` are drawn in.
fn unit(o: &SchObject) -> Coord {
    let w = match o.line_width {
        0 | 1 => 10.0,
        2 => 30.0,
        _ => 50.0,
    };
    mil(w) * (Coord::from(size(o)) + 1)
}

/// How far the shapes of `o` reach from its vertices at most; 0 without a shape.
pub fn reach(o: &SchObject) -> Coord {
    if stored(o) == [None, None] {
        0
    } else {
        // the farthest corner is the base of the solid arrow: (4, 2) units away, 4.47
        5 * unit(o)
    }
}

/// What is drawn at one end of a line.
#[derive(Debug, Clone, PartialEq)]
pub enum Drawn {
    /// Open strokes.
    Strokes(Vec<Vec<Point>>),
    /// Filled and outlined.
    Solid(Shape),
    /// A filled disc: centre and radius.
    Disc(Point, Coord),
}

/// `shape` at the end point `at` of a line that arrives in the direction `(ux, uy)` (unit vector), `a` = its unit.
fn drawn(shape: LineEnd, at: Point, (ux, uy): (f64, f64), a: Coord) -> Drawn {
    let a = a as f64;
    // x outwards along the line, y across it, in units
    let p = |(x, y): (f64, f64)| {
        let (dx, dy) = (x * ux - y * uy, x * uy + y * ux);
        at + Point::new((dx * a).round() as Coord, (dy * a).round() as Coord)
    };
    let pts = |v: &[(f64, f64)]| v.iter().map(|q| p(*q)).collect::<Vec<_>>();
    let convex = |v: &[(f64, f64)]| {
        Drawn::Solid(Shape {
            outline: pts(v),
            pieces: vec![pts(v)],
        })
    };
    match shape {
        LineEnd::Arrow => {
            let b = 4.0 / 3.0;
            Drawn::Strokes(vec![pts(&[(-4.0, b), (0.0, 0.0), (-4.0, -b)])])
        }
        LineEnd::SolidArrow => convex(&[(1.5, 0.0), (-4.0, 2.0), (-4.0, -2.0)]),
        LineEnd::Tail => Drawn::Strokes(vec![
            pts(&[(2.0, 1.0), (0.0, 0.0), (2.0, -1.0)]),
            pts(&[(0.0, 1.0), (-2.0, 0.0), (0.0, -1.0)]),
        ]),
        LineEnd::SolidTail => Drawn::Solid(Shape {
            outline: pts(&[
                (1.0, 0.0),
                (3.0, 1.5),
                (0.0, 1.5),
                (-2.0, 0.0),
                (0.0, -1.5),
                (3.0, -1.5),
            ]),
            pieces: vec![
                pts(&[(1.0, 0.0), (3.0, 1.5), (0.0, 1.5), (-2.0, 0.0)]),
                pts(&[(1.0, 0.0), (-2.0, 0.0), (0.0, -1.5), (3.0, -1.5)]),
            ],
        }),
        LineEnd::Circle => Drawn::Disc(at, a as Coord),
        LineEnd::Square => convex(&[(-1.5, -1.5), (1.5, -1.5), (1.5, 1.5), (-1.5, 1.5)]),
    }
}

/// The unit vector of the leg that arrives at the last of `pts`.
fn arrival<'a>(mut pts: impl Iterator<Item = &'a Point>) -> Option<(Point, (f64, f64))> {
    let end = *pts.next()?;
    let from = pts.find(|p| **p != end)?;
    // (as f64 first: the vertices of a damaged file can lie further apart than a length can say)
    let (dx, dy) = (end.x as f64 - from.x as f64, end.y as f64 - from.y as f64);
    let l = dx.hypot(dy);
    Some((end, (dx / l, dy / l)))
}

/// The end shapes of `o`, the start first.
pub fn of(o: &SchObject) -> Vec<Drawn> {
    let a = unit(o);
    let [start, end] = stored(o);
    let one = |shape: Option<LineEnd>, leg: Option<(Point, (f64, f64))>| {
        let (at, u) = leg?;
        Some(drawn(shape?, at, u, a))
    };
    [
        one(start, arrival(o.points.iter())),
        one(end, arrival(o.points.iter().rev())),
    ]
    .into_iter()
    .flatten()
    .collect()
}
