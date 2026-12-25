//! Contours and areas of the document model as rings of the geometry core.
use crate::shape::{Coord, Poly, Pt};
use tr_model::Contour;

/// Closed ring of a contour; arcs flattened with chord error ≤ `tol`.
pub fn ring_of(c: &Contour, tol: Coord) -> Vec<Pt> {
    c.flatten(tol)
}

/// tr-model area → geometry polygon (even-odd rings). A hole without a corner (a damaged file) is none.
pub fn poly_of(s: &tr_model::Shape, tol: Coord) -> Poly {
    Poly {
        outer: ring_of(&s.outer, tol),
        holes: rings_of(&s.holes, tol).collect(),
    }
}

/// The rings of `holes` that have a corner.
pub(crate) fn rings_of(holes: &[Contour], tol: Coord) -> impl Iterator<Item = Vec<Pt>> + '_ {
    let real = holes.iter().filter(|h| !h.vertices.is_empty());
    real.map(move |h| ring_of(h, tol))
}
