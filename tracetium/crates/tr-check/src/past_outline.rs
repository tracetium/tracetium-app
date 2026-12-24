//! Poured copper past the board outline (QUEUE Q-456). Without a `BoardOutlineClearance` rule a pour of a RefEDA board
//! runs on past the edge; the board is cut there, through the copper. Said before the board is made.
//!
//! Licence: MIT OR Apache-2.0.

use tr_geom::boolean;
use tr_geom::shape::{Poly, Shape, UM};
use tr_model::{Board, Contour, Coord, Point, Rect};

/// How far poured copper may reach past the outline unsaid: the arcs of both are chords.
const SLACK: Coord = 10 * UM;

/// Half the size of the largest board the polygon engine gets unscaled (its own range is about 1.07 m to each side).
const HALF_RANGE: Coord = 500_000 * UM;

/// Start of [`warning`].
pub const WARNING: &str = "Copper past the board outline: ";

/// Does `r` reach out of `of` by more than [`SLACK`]?
fn reaches_out(r: &Rect, of: &Rect) -> bool {
    let out = |a: Coord, b: Coord| a.saturating_sub(b) > SLACK;
    out(of.min.x, r.min.x)
        || out(of.min.y, r.min.y)
        || out(r.max.x, of.max.x)
        || out(r.max.y, of.max.y)
}

/// The board moved to 0/0 and scaled down by a whole number until the polygon engine can take it. On a board of 1 km
/// copper is still said from 50 µm past the outline (tested).
struct Scale {
    at: Rect,
    by: i128,
}

impl Scale {
    fn new(at: Rect) -> Scale {
        let half = |a: Coord, b: Coord| (i128::from(b) - i128::from(a)) / 2;
        let half = half(at.min.x, at.max.x).max(half(at.min.y, at.max.y));
        Scale {
            at,
            by: half / i128::from(HALF_RANGE) + 1,
        }
    }

    /// `v` between `a` and `b`; a number far outside, from a damaged file, ends just past them.
    fn along(&self, v: Coord, a: Coord, b: Coord) -> Coord {
        let (v, a, b) = (i128::from(v), i128::from(a), i128::from(b));
        let far = 100 * i128::from(SLACK);
        let moved = v.clamp(a - far, b + far) - (a + b) / 2;
        // at most HALF_RANGE and a little
        Coord::try_from(moved / self.by).unwrap_or(0)
    }

    /// `None` for a contour that has no area.
    fn ring(&self, c: &Contour) -> Option<Vec<Point>> {
        let (min, max) = (self.at.min, self.at.max);
        let points = c.flatten(UM).into_iter();
        let moved = points
            .map(|p| Point::new(self.along(p.x, min.x, max.x), self.along(p.y, min.y, max.y)));
        let ring: Vec<Point> = moved.collect();
        (ring.len() >= 3).then_some(ring)
    }

    fn length(&self, v: Coord) -> Coord {
        Coord::try_from(i128::from(v) / self.by).unwrap_or(0)
    }
}

fn polys(outer: Vec<Point>, holes: Vec<Vec<Point>>) -> boolean::Shapes {
    boolean::to_polys(&Shape::Polygon(Poly { outer, holes }), UM, false)
}

/// The names of the polygon pours whose stored copper reaches past the board outline, in board order.
pub fn pours_past_outline(board: &Board) -> Vec<String> {
    let outline = board.outline();
    if outline.vertices.len() < 2 {
        return Vec::new();
    }
    let at = outline.bbox();
    let scale = Scale::new(at);
    let Some(ring) = scale.ring(outline) else {
        return Vec::new();
    };
    let inside =
        boolean::inflated_area(&polys(ring, vec![]), scale.length(SLACK), scale.length(UM));
    let speck = scale.length(UM) as f64;
    let past = |s: &tr_model::Shape| {
        if s.outer.vertices.len() < 2 {
            return false;
        }
        if reaches_out(&s.outer.bbox(), &at) {
            return true;
        }
        let Some(outer) = scale.ring(&s.outer) else {
            return false;
        };
        let holes = s.holes.iter().filter_map(|h| scale.ring(h)).collect();
        let out = boolean::difference(&polys(outer, holes), &inside);
        // a rounding speck of the overlay is no copper
        boolean::area(&out) > speck * speck
    };
    let pours = board.polygons().iter();
    pours
        .filter(|p| p.fill.iter().flatten().any(past))
        .map(|p| p.name.clone())
        .collect()
}

/// The line that says so, `None` when no pour reaches past the outline.
pub fn warning(board: &Board) -> Option<String> {
    let names = pours_past_outline(board);
    let pours = match names.len() {
        0 => return None,
        1 => "polygon pour",
        _ => "polygon pours",
    };
    Some(format!(
        "{WARNING}{pours} {}. Enable a Board Outline Clearance rule above 0 for it and pour again",
        names.join(", ")
    ))
}
