//! The cut of a sharp corner of the copper between a straight edge and a chain of short ones, as measured in RefEDA
//! (Q-449): the sides of a round gap or isolation are 4 to 8 mil long, so a neck limit of 8 mil reaches past the first.
//!
//! RefEDA compares pairs of edges. With `w` the neck limit:
//!
//! * two edges that meet in a sharp corner lose the triangle with equal legs and the base `w`; a leg is at most as long
//!   as the shorter edge, so the base can be less than `w`,
//! * two edges that do not meet are cut between the point of each whose distance to the line of the other is `w`. That
//!   cut can be much longer than `w`. They count only while one still stands in front of the other.
//!
//! [`crate::pour::remove_necks`] cuts the plain cases. Here are those where the short edge ends before its leg does,
//! taken away on top: a cut that would leave more copper than the opening gives nothing back, as the copper left would
//! be narrower than the limit.

use crate::boolean::{self, Shapes, GRID, IP};
use crate::edgegrid::EdgeGrid;
use crate::pour::{drop_collinear, segment_meets_convex};
use crate::shape::*;
use rstar::primitives::{GeomWithData, Line};
use rstar::AABB;

/// Vertices this many grid units off the line of their neighbours are steps of the overlay, not corners.
const STEP: f64 = 10.0;
/// Most edges of the chain one cut goes past.
const MOST: usize = 16;
/// sin of the smallest angle (20°, as [`crate::pour::FLAT_TIP_MIN_DEG`]) between two edges that are cut: a smaller one
/// moves the cut farther than the tiles look.
const LEAST_SIN: f64 = 0.342;
/// cos of the largest angle between two edges that face each other.
const LEAST_COS: f64 = 2e-4;
/// cos of the largest turn (50°) from one edge of the chain to the next. Measured is only the rounded side of a hole in
/// the copper, which bends away from the copper; anything else is a corner of its own.
const TURN_COS: f64 = 0.643;

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn on(a: P, dir: P, t: f64) -> P {
    [a[0] + dir[0] * t, a[1] + dir[1] * t]
}
fn unit(v: P) -> Option<(P, f64)> {
    let l = v[0].hypot(v[1]);
    (l > 0.0).then(|| ([v[0] / l, v[1] / l], l))
}
fn fp(p: IP) -> P {
    let p = boolean::pt(p);
    [p.x as f64, p.y as f64]
}

/// The cuts of `copper` for the neck limit `2 h`. Corners at the edge of `window` (the tile) are none.
pub(crate) fn chain_cuts(copper: &Shapes, h: Coord, window: Option<BBox>) -> Shapes {
    let w = 2.0 * h as f64;
    let inside = |p: P| {
        window.is_none_or(|b| {
            p[0] > b.min.x as f64
                && p[0] < b.max.x as f64
                && p[1] > b.min.y as f64
                && p[1] < b.max.y as f64
        })
    };
    let mut out = Shapes::new();
    let mut grid: Option<EdgeGrid<()>> = None;
    for ring in copper.iter().flatten() {
        if ring.len() < 3 {
            continue;
        }
        let ring: Vec<P> = drop_collinear(ring, STEP).into_iter().map(fp).collect();
        let n = ring.len();
        for i in 0..n {
            // copper lies on the left: the chain runs on from the corner, or back to it
            for step in [1, n - 1] {
                let side = if step == 1 { 1.0 } else { -1.0 };
                let v = ring[i];
                let straight = sub(ring[(i + n - step) % n], v);
                let Some(cut) = cut_of(
                    v,
                    straight,
                    (1..n).map(|k| ring[(i + k * step) % n]),
                    side,
                    w,
                ) else {
                    continue;
                };
                if !cut.iter().all(|p| inside(*p)) {
                    continue;
                }
                let grid = grid.get_or_insert_with(|| edge_grid(copper));
                if !is_empty_of_edges(grid, &cut, side) {
                    continue;
                }
                out.push(vec![ring_of_cut(&cut, side)]);
            }
        }
    }
    out
}

/// The corners of the cut at `v`: one side is the edge `straight` (from `v` on), the other goes through the points of
/// `chain`. `side` is 1 when copper is on the left of the chain. `None` when it is a plain corner or no corner at all.
fn cut_of(v: P, straight: P, chain: impl Iterator<Item = P>, side: f64, w: f64) -> Option<Vec<P>> {
    let (b, b_len) = unit(straight)?;
    let mut cut = vec![v];
    // how far along the straight edge the copper is gone
    let mut gone = 0.0;
    let mut from = v;
    let chain: Vec<P> = chain.take(MOST).collect();
    // does the chain go on past point `k` around a hole?
    let bends = |k: usize, a: P| {
        let next = chain.get(k + 1)?;
        let (next, _) = unit(sub(*next, chain[k]))?;
        (dot(a, next) >= TURN_COS && cross(a, next) * side < 0.0).then_some(())
    };
    for (k, &to) in chain.iter().enumerate() {
        let (a, a_len) = unit(sub(to, from))?;
        let (sin, cos) = (cross(a, b) * side, dot(a, b));
        if k == 0 {
            if sin < LEAST_SIN || cos < LEAST_COS {
                return None;
            }
            // half the angle: the base of equal legs is 2 leg sin(half)
            let leg = w / (2.0 * (1.0 - cos)).sqrt();
            // the straight edge has to hold every cut
            if leg <= a_len || a_len >= b_len {
                return None;
            }
            bends(k, a)?;
            gone = a_len;
            cut.push(to);
        } else {
            let height = |p: P| cross(sub(p, v), b) * side;
            // an edge that still runs along the straight one (cos above LEAST_COS) stands in front of it; how far the
            // first leg cut it does not matter, the chain of a round gap goes on steeply past that (r1-1 of PR 158)
            let done = height(from) >= w || cos < LEAST_COS || sin < LEAST_SIN;
            if done {
                break;
            }
            let reach = (w - height(from)) / sin;
            // the point of the straight edge as far from the line of this one
            let far = (w - cross(a, sub(v, from)) * side) / sin;
            if far > b_len {
                return None;
            }
            gone = gone.max(far);
            if reach <= a_len {
                cut.push(on(from, a, reach));
                break;
            }
            cut.push(to);
            if bends(k, a).is_none() {
                break;
            }
        }
        from = to;
    }
    cut.push(on(v, b, gone));
    Some(cut)
}

/// Counter-clockwise, a hair larger at the sides (the copper trims it).
fn ring_of_cut(cut: &[P], side: f64) -> Vec<IP> {
    let mut r: Vec<IP> = cut
        .iter()
        .map(|p| boolean::ip(Pt::new(p[0].round() as Coord, p[1].round() as Coord)))
        .collect();
    if side < 0.0 {
        r.reverse();
    }
    r.dedup();
    r
}

fn edge_grid(copper: &Shapes) -> EdgeGrid<()> {
    let edges = copper.iter().flatten().flat_map(|r| {
        (0..r.len()).map(|i| GeomWithData::new(Line::new(fp(r[i]), fp(r[(i + 1) % r.len()])), ()))
    });
    EdgeGrid::new(edges.collect())
}

/// Is there nothing but copper between the sides of the cut?
fn is_empty_of_edges(grid: &EdgeGrid<()>, cut: &[P], side: f64) -> bool {
    let last = cut.len() - 1;
    // the parts of the cut are the triangles from the far end of the straight edge
    cut.windows(2).take(last - 1).all(|s| {
        let mut part = [cut[last], s[0], s[1]];
        if side < 0.0 {
            part.reverse();
        }
        let lo = |k: usize| part.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
        let hi = |k: usize| part.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
        let area = AABB::from_corners([lo(0), lo(1)], [hi(0), hi(1)]);
        grid.intersecting(area).all(|e| {
            let l = e.geom();
            !segment_meets_convex(l.from, l.to, &part, STEP * GRID as f64)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIL: f64 = 2_540_000.0;

    /// Copper right of a round gap of 24 sides (corners 30.2588 mil from the origin) and below the line `y`, in mil,
    /// turned by `quarter` right angles and mirrored on demand.
    fn corner(y: f64, quarter: usize, mirror: bool) -> Shapes {
        let mut p = vec![(200.0, y), (200.0, -100.0), (0.0, -100.0)];
        let arc = (-6..6).map(|k| (f64::from(k) * 15.0).to_radians());
        p.extend(
            arc.map(|a| (30.2588 * a.cos(), 30.2588 * a.sin()))
                .filter(|q| q.1 < y),
        );
        let last = *p.last().unwrap();
        let next = (last.1 / 30.2588).asin() + 15f64.to_radians();
        let next = (30.2588 * next.cos(), 30.2588 * next.sin());
        let t = (y - last.1) / (next.1 - last.1);
        p.push((last.0 + t * (next.0 - last.0), y));
        // clockwise as listed
        p.reverse();
        if mirror {
            p.iter_mut().for_each(|q| q.1 = -q.1);
            p.reverse();
        }
        for _ in 0..quarter {
            p.iter_mut().for_each(|q| *q = (-q.1, q.0));
        }
        let at = |q: &(f64, f64)| {
            boolean::ip(Pt::new(
                (q.0 * MIL).round() as Coord,
                (q.1 * MIL).round() as Coord,
            ))
        };
        vec![vec![p.iter().map(at).collect()]]
    }

    fn area(neck: f64, y: f64) -> Vec<f64> {
        let h = (neck / 2.0 * MIL) as Coord;
        let mut out = Vec::new();
        for quarter in 0..4 {
            for mirror in [false, true] {
                let cuts = chain_cuts(&corner(y, quarter, mirror), h, None);
                assert!(cuts.len() <= 1, "{cuts:?}");
                let doubled: f64 = cuts
                    .iter()
                    .flatten()
                    .map(|r| {
                        let next = r.iter().cycle().skip(1);
                        r.iter()
                            .zip(next)
                            .map(|(a, b)| cross(fp(*a), fp(*b)))
                            .sum::<f64>()
                    })
                    .sum();
                out.push(doubled / 2.0 / MIL / MIL);
            }
        }
        out
    }

    /// The three shapes of the cut, with corners worked out by hand from the measured rule.
    #[test]
    fn the_cut_between_a_line_and_a_round_gap() {
        // (neck, height of the line, corners of the cut)
        let short_leg = vec![(29.60056, 5.0), (30.2588, 0.0), (34.64370, 5.0)];
        let past_one = vec![
            (29.21882, 7.9),
            (29.22792, 7.83156),
            (30.2588, 0.0),
            (37.28985, 7.9),
        ];
        // the first side is longer than the next one runs on along the line: the cut still goes past it
        let steep_next = vec![
            (28.53666, 9.5),
            (29.22776, 7.83155),
            (30.2588, 0.0),
            (39.09439, 9.5),
        ];
        for (neck, y, cut) in [
            (8.0, 5.0, short_leg),
            (8.0, 7.9, past_one),
            (10.0, 9.5, steep_next),
            // the leg fits, or the line is far: the plain cut
            (8.0, 6.5, vec![]),
            (5.0, 6.5, vec![]),
            (8.0, 60.0, vec![]),
        ] {
            let next = cut.iter().cycle().skip(1);
            let doubled: f64 = cut
                .iter()
                .zip(next)
                .map(|(a, b): (&(f64, f64), &(f64, f64))| a.0 * b.1 - b.0 * a.1)
                .sum();
            for got in area(neck, y) {
                assert!(
                    (got - doubled / 2.0).abs() < 0.01,
                    "neck {neck}, line {y}: {got}, not {}",
                    doubled / 2.0
                );
            }
        }
    }

    #[test]
    fn a_hole_in_the_cut_or_the_edge_of_a_tile_leaves_the_corner_alone() {
        let h = (4.0 * MIL) as Coord;
        let mut copper = corner(7.9, 0, false);
        let at = |x: f64, y: f64| boolean::ip(Pt::new((x * MIL) as Coord, (y * MIL) as Coord));
        copper[0].push(vec![
            at(32.0, 5.0),
            at(32.0, 6.0),
            at(33.0, 6.0),
            at(33.0, 5.0),
        ]);
        assert!(chain_cuts(&copper, h, None).is_empty());
        let copper = corner(7.9, 0, false);
        let tile = BBox::of_points(&[
            Pt::new(0, (-50.0 * MIL) as Coord),
            Pt::new((35.0 * MIL) as Coord, (50.0 * MIL) as Coord),
        ]);
        assert!(chain_cuts(&copper, h, Some(tile)).is_empty());
    }
}
