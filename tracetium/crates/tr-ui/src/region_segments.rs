//! Q-520: the stored shape of a free region that has a hole. RefEDA keeps the holes of a region as plain point lists
//! and stores the outline of a region with a hole without arcs (Q-143, measured), so an edit that would give such a
//! region an arc edge turns the arcs into straight segments in the same undo step and says so – before this the board
//! showed the arc and File › Save refused the whole file.
use crate::outline_edit::on_file_grid;
use tr_model::units::UNITS_PER_UM;
use tr_model::{Board, Contour, Coord, Shape};

/// How far a segment may be from its arc. With the rounding of its ends to the file grid (at most 2 nm) the stored
/// ring stays under 1 µm from the drawn one.
pub const SEGMENT_TOL: Coord = UNITS_PER_UM * 9 / 10;

/// `c` with its arc edges as straight segments ([`SEGMENT_TOL`]); a ring without arcs is given back as it is.
fn segments(c: &Contour) -> Contour {
    if c.has_arcs() {
        Contour::from_points(on_file_grid(c).flatten(SEGMENT_TOL))
    } else {
        c.clone()
    }
}

/// A HOLE of a region as stored: no arc edges, on the file grid, counter-clockwise.
pub fn region_hole(c: &Contour) -> Contour {
    on_file_grid(&segments(c)).normalised().ccw()
}

/// Would [`region_shape`] turn an arc of these rings into segments?
pub fn loses_arcs(outer: &Contour, holes: &[Contour]) -> bool {
    !holes.is_empty() && (outer.has_arcs() || holes.iter().any(Contour::has_arcs))
}

/// The shape a free region stores for these rings: true arcs in the outline of a region without a hole, straight
/// segments only in a region with one. The second value is true when an arc was turned into segments.
pub fn region_shape(outer: &Contour, holes: &[Contour]) -> (Shape, bool) {
    let changed = loses_arcs(outer, holes);
    let ring = if changed {
        segments(outer)
    } else {
        outer.clone()
    };
    let shape = Shape {
        outer: crate::pour_edit::region_ring(&ring),
        holes: holes.iter().map(region_hole).collect(),
    };
    (shape, changed)
}

/// The Messages line of a step `label` that turned arcs into segments.
pub fn note(label: &str) -> String {
    format!(
        "{label}: the arc edges became straight segments, less than 1 µm from the arcs – the board file stores a region \
         with a hole without arcs. Undo takes the step back."
    )
}

/// What the pointer text of a handle drag adds while the outline has an arc that will not stay one.
pub fn drag_hint(board: &Board, target: crate::pour_edit::Target) -> &'static str {
    let crate::pour_edit::Target::Region(id) = target else {
        return "";
    };
    match board.region(id) {
        Some(r) if loses_arcs(&r.shape.outer, &r.shape.holes) => {
            " – stored as straight segments, the region has a hole"
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;
    use tr_model::{ArcEdge, Point, Vertex};

    fn p(x: f64, y: f64) -> Point {
        Point::new(mm(x), mm(y))
    }

    /// A 20 × 10 mm rectangle whose right edge is a half circle bulging out (centre (20, 5), radius 5 mm).
    fn half_round() -> Contour {
        Contour {
            vertices: vec![
                Vertex::line(p(0.0, 0.0)),
                Vertex {
                    p: p(20.0, 0.0),
                    arc: Some(ArcEdge {
                        center: p(20.0, 5.0),
                        ccw: true,
                    }),
                },
                Vertex::line(p(20.0, 10.0)),
                Vertex::line(p(0.0, 10.0)),
            ],
        }
    }

    /// The largest distance from the circle (centre `c`, radius `r` mm) of the corners and chord middles in `sel`,
    /// in µm – worked out from the circle alone.
    fn worst_um(ring: &Contour, c: (f64, f64), r: f64, sel: impl Fn(f64, f64) -> bool) -> f64 {
        let v: Vec<(f64, f64)> = ring
            .vertices
            .iter()
            .map(|v| (tr_model::units::to_mm(v.p.x), tr_model::units::to_mm(v.p.y)))
            .collect();
        let mut worst = 0.0f64;
        for i in 0..v.len() {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            if !(sel(a.0, a.1) && sel(b.0, b.1)) {
                continue;
            }
            for q in [a, ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)] {
                worst = worst.max((((q.0 - c.0).hypot(q.1 - c.1)) - r).abs() * 1000.0);
            }
        }
        worst
    }

    #[test]
    fn arcs_stay_without_a_hole_and_become_segments_with_one() {
        let (s, changed) = region_shape(&half_round(), &[]);
        assert!(!changed && s.outer.has_arcs());
        let hole = Contour::circle(p(8.0, 5.0), mm(3.0));
        assert!(hole.has_arcs());
        let (s, changed) = region_shape(&half_round(), &[hole]);
        assert!(changed && !s.outer.has_arcs() && !s.holes[0].has_arcs());
        assert!(s.outer.signed_area() < 0.0 && s.holes[0].signed_area() > 0.0);
        let outer = worst_um(&s.outer, (20.0, 5.0), 5.0, |x, _| x >= 20.0 - 1e-5);
        let inner = worst_um(&s.holes[0], (8.0, 5.0), 3.0, |_, _| true);
        assert!(outer > 0.1 && outer < 1.0, "{outer} µm");
        assert!(inner > 0.1 && inner < 1.0, "{inner} µm");
    }

    #[test]
    fn a_shape_without_arcs_is_not_reported() {
        let sq = Contour::from_points([p(0.0, 0.0), p(9.0, 0.0), p(9.0, 9.0), p(0.0, 9.0)]);
        let hole = Contour::from_points([p(2.0, 2.0), p(4.0, 2.0), p(4.0, 4.0), p(2.0, 4.0)]);
        let (s, changed) = region_shape(&sq, &[hole]);
        assert!(!changed);
        assert_eq!((s.outer.len(), s.holes[0].len()), (4, 4));
    }
}
