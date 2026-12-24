//! Poured copper past the board outline (QUEUE Q-456). Without a `BoardOutlineClearance` rule a pour of a RefEDA board
//! runs on past the edge; the board is cut there, through the copper. Said before the board is made.
//!
//! Licence: MIT OR Apache-2.0.

use tr_geom::boolean::{self, Shapes};
use tr_geom::model::{poly_of, ring_of};
use tr_geom::shape::{Poly, Shape, UM};
use tr_model::Board;

/// How far poured copper may reach past the outline unsaid: the arcs of both are chords.
const SLACK: i64 = 10 * UM;

/// Start of [`warning`].
pub const WARNING: &str = "Copper past the board outline: ";

fn polys(p: Poly) -> Shapes {
    boolean::to_polys(&Shape::Polygon(p), UM, false)
}

/// The names of the polygon pours whose stored copper reaches past the board outline, in board order.
pub fn pours_past_outline(board: &Board) -> Vec<String> {
    if board.outline().is_empty() {
        return Vec::new();
    }
    let outer = ring_of(board.outline(), UM);
    let inside = polys(Poly {
        outer,
        holes: vec![],
    });
    let inside = boolean::inflated_area(&inside, SLACK, UM);
    let past = |s: &tr_model::Shape| {
        let out = boolean::difference(&polys(poly_of(s, UM)), &inside);
        // a rounding speck of the overlay is no copper
        boolean::area(&out) > (UM as f64).powi(2)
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
