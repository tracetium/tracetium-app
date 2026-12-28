//! Keeping lengths from rules, and outlines grown by them, inside the coordinate range of the overlay (Q-438).
//!
//! A board file can hold a gap of metres. Cutting the grown outline at the edge of the range changes nothing on the
//! board, because no copper lies outside it.
use crate::boolean::{ip, GRID, IP, LIM};
use crate::shape::{Coord, Pt};

/// Largest length of a rule a pour or plane uses: longer than the diagonal of the whole coordinate range, so a larger
/// one gives the same copper, while sums of a few of them do not overflow.
pub(crate) const MAX_GAP: Coord = 3 * LIM * GRID;

/// A clearance, distance or air gap of a rule as pours and planes use it: at most [`MAX_GAP`] either way.
pub(crate) fn bounded_gap(v: Coord) -> Coord {
    v.clamp(-MAX_GAP, MAX_GAP)
}

/// Largest width of a relief conductor. The copper reaches half the width from the conductor's axis, so it is the
/// half that has to be longer than the diagonal of the coordinate range. No length a board file can hold is wider.
pub(crate) const MAX_WIDTH: Coord = 2 * MAX_GAP;

/// The full width of a relief conductor as pours and planes use it: at most [`MAX_WIDTH`] either way.
pub(crate) fn bounded_width(v: Coord) -> Coord {
    v.clamp(-MAX_WIDTH, MAX_WIDTH)
}

/// A distance copper keeps from the board edge (rule or pull-back of a plane) as pours and planes use it: never
/// negative, so the copper stays on the board, and at most [`MAX_GAP`]. The reader of a board file reports a negative
/// one.
pub(crate) fn edge_distance(v: Coord) -> Coord {
    bounded_gap(v).max(0)
}

/// The part of `ring` inside the coordinate range; `ring` itself when all of it is. Empty when nothing is left.
pub(crate) fn clip_ring(ring: Vec<Pt>) -> Vec<Pt> {
    clip_ring_to(ring, LIM * GRID)
}

/// The part of `ring` whose coordinates are at most `max` (Sutherland-Hodgman), see [`clip_ring`].
pub(crate) fn clip_ring_to(mut ring: Vec<Pt>, max: Coord) -> Vec<Pt> {
    if ring.iter().all(|p| p.x.abs() <= max && p.y.abs() <= max) {
        return ring;
    }
    // `p` with its axes swapped and mirrored so that the kept side is always `x <= max` (its own inverse)
    let turn = |p: Pt, axis: usize, sign: Coord| match axis {
        0 => Pt::new(sign * p.x, p.y),
        _ => Pt::new(p.x, sign * p.y),
    };
    for (axis, sign) in [(0, 1), (0, -1), (1, 1), (1, -1)] {
        let pts: Vec<Pt> = ring.iter().map(|p| turn(*p, axis, sign)).collect();
        let along = |p: Pt| if axis == 0 { (p.x, p.y) } else { (p.y, p.x) };
        let mut kept = Vec::with_capacity(pts.len() + 2);
        for (i, &b) in pts.iter().enumerate() {
            let a = pts[(i + pts.len() - 1) % pts.len()];
            let ((au, av), (bu, bv)) = (along(a), along(b));
            if (au <= max) != (bu <= max) {
                let v = av as i128 + (bv - av) as i128 * (max - au) as i128 / (bu - au) as i128;
                let v = v as Coord;
                kept.push(if axis == 0 {
                    Pt::new(max, v)
                } else {
                    Pt::new(v, max)
                });
            }
            if bu <= max {
                kept.push(b);
            }
        }
        ring = kept.into_iter().map(|p| turn(p, axis, sign)).collect();
    }
    if ring.len() < 3 {
        ring.clear();
    }
    ring
}

/// [`clip_ring`] of a grown outline, on the overlay's grid.
pub(crate) fn grown_ring(ring: Vec<Pt>) -> Vec<IP> {
    clip_ring(ring).into_iter().map(ip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_is_cut_at_the_range_and_keeps_its_slanted_sides() {
        let m = LIM * GRID;
        let small = vec![Pt::new(0, 0), Pt::new(m, 0), Pt::new(0, m)];
        assert_eq!(clip_ring(small.clone()), small);
        // the slanted side from the origin to (2m, 2m) leaves the range at (m, m)
        let got = clip_ring(vec![
            Pt::new(0, 0),
            Pt::new(2 * m, 2 * m),
            Pt::new(0, 2 * m),
        ]);
        for p in [Pt::new(0, 0), Pt::new(m, m), Pt::new(0, m)] {
            assert!(got.contains(&p), "{p:?} missing in {got:?}");
        }
        assert!(got.iter().all(|p| p.x >= 0 && p.x <= p.y && p.y <= m));
        // the whole range, and nothing of it
        let square = |lo: Coord, hi: Coord| {
            vec![
                Pt::new(lo, lo),
                Pt::new(hi, lo),
                Pt::new(hi, hi),
                Pt::new(lo, hi),
            ]
        };
        let mut all = clip_ring(square(-3 * m, 3 * m));
        all.sort_unstable_by_key(|p| (p.x, p.y));
        all.dedup();
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|p| p.x.abs() == m && p.y.abs() == m));
        assert!(clip_ring(square(2 * m, 3 * m)).is_empty());
    }

    #[test]
    fn half_the_widest_conductor_spans_the_range_and_no_file_holds_a_wider_one() {
        let diagonal = (2 * LIM * GRID) as f64 * std::f64::consts::SQRT_2;
        assert!((MAX_WIDTH / 2) as f64 > diagonal);
        assert!(MAX_GAP as f64 > diagonal);
        let file = tr_model::units::MAX_REFEDA;
        assert_eq!(bounded_width(file), file);
        assert_eq!(bounded_width(-file), -file);
        assert_eq!(bounded_width(Coord::MAX), MAX_WIDTH);
        assert_eq!(edge_distance(-file), 0);
        assert_eq!(edge_distance(-1), 0);
        assert_eq!(edge_distance(7), 7);
        assert_eq!(edge_distance(Coord::MAX), MAX_GAP);
    }
}
