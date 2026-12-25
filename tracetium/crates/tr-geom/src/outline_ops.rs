//! Set operations on closed outlines (QUEUE Q-053 spec §3): what Combine / Subtract / Slice of polygon pours and
//! the outer-edge fallback of "Create … from Selected Primitives" compute, as plain functions on model contours.
//!
//! * Operands are simple closed [`Contour`]s of either orientation. Arc edges are flattened to chords within
//!   [`ARC_FLAT`] (or the caller's tolerance when finer) for the operation; afterwards every run of result edges that
//!   lies on the circle of an operand arc (or of a round track end / band join of [`slice`] / [`outer_edge`]) becomes
//!   ONE true arc edge again (Q-109) – centre and radius of the source, a new end vertex projected onto the circle.
//! * The booleans run on the 1 nm grid of [`crate::boolean`]. A result vertex that is an operand vertex is given
//!   back with the operand's own coordinates ([`Back`]), so outlines made of lines only keep their corners exactly;
//!   only NEW vertices (intersections) are rounded to the grid.
//! * Results are simple contours ([`Contour::is_simple`]), normalised, counter-clockwise – holes too; an area that
//!   touches itself in a point is split there ([`boolean::split_pinched`]).
//! * Pieces smaller than [`SLIVER_AREA`] are dropped and counted.

use crate::boolean::{self, Shapes, IP};
use crate::shape::{BBox, Coord, Pt, Shape, UM};
use std::collections::HashMap;
use tr_model::Contour;

/// Pieces below this area (model units², = 1 µm²) are dropped (spec §10).
pub const SLIVER_AREA: f64 = (UM as f64) * (UM as f64);

/// An area: outer outline and the holes inside it, all counter-clockwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub outer: Contour,
    pub holes: Vec<Contour>,
    /// Net area (outer − holes), model units².
    pub area: f64,
}

/// One connected group of [`union_groups`]: the operands that form it (indices, ascending) and its outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub members: Vec<usize>,
    pub outer: Contour,
    pub holes: Vec<Contour>,
}

/// Result of [`subtract`] / [`slice`]: the pieces, largest first, and how many slivers were dropped.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cut {
    pub pieces: Vec<Piece>,
    pub slivers: usize,
}

/// Chord error the operations flatten arcs with (1 µm): the arcs come back as true arcs, so a fine flattening costs
/// nothing in the results and keeps a projected end vertex within 1 µm of the straight edge it ends.
pub const ARC_FLAT: Coord = UM;

/// A circle the result edges may lie on (an operand's arc edge, a round end): centre, radius, flattening error.
#[derive(Clone, Copy, Debug)]
struct Circle {
    c: Pt,
    r: f64,
    tol: f64,
}

/// Operand vertices by their grid cell: a result vertex in the cell of an operand vertex IS that vertex; and the
/// circles of the operands' arcs, so result chords can become arcs again.
#[derive(Default)]
pub struct Back {
    pts: HashMap<(i32, i32), Pt>,
    circles: Vec<Circle>,
}

impl Back {
    fn note(&mut self, p: Pt) -> IP {
        let q = boolean::ip(p);
        self.pts.entry((q.x, q.y)).or_insert(p);
        q
    }
    fn pt(&self, q: IP) -> Pt {
        self.pts
            .get(&(q.x, q.y))
            .copied()
            .unwrap_or_else(|| boolean::pt(q))
    }
    fn circle(&mut self, c: Pt, r: f64, tol: Coord) {
        if r <= 0.0 {
            return;
        }
        let t = tol as f64;
        if !self
            .circles
            .iter()
            .any(|k| k.c == c && (k.r - r).abs() < 1.0)
        {
            self.circles.push(Circle { c, r, tol: t });
        }
    }
    /// The area of a contour on the boolean grid (even-odd, so either orientation works).
    fn shapes(&mut self, c: &Contour, tol: Coord) -> Shapes {
        let tol = tol.clamp(1, ARC_FLAT);
        for v in &c.vertices {
            if let Some(a) = v.arc {
                self.circle(a.center, (v.p - a.center).len(), tol);
            }
        }
        let mut ring: Vec<IP> = Vec::new();
        for p in c.flatten(tol) {
            let q = self.note(p);
            if ring.last() != Some(&q) {
                ring.push(q);
            }
        }
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 {
            return Shapes::new();
        }
        boolean::normalize(vec![vec![ring]])
    }
    fn contour(&self, ring: &[IP]) -> Contour {
        let pts: Vec<Pt> = ring.iter().map(|q| self.pt(*q)).collect();
        self.arcs_back(&pts).normalised().ccw()
    }
    /// The circle (index) a point lies on: within the flattening error (+ 2 nm of grid rounding) of its radius.
    fn on(&self, k: usize, p: Pt) -> bool {
        let c = self.circles[k];
        ((p - c.c).len() - c.r).abs() <= c.tol + 2.0 * boolean::GRID as f64
    }
    /// Straight result edges → true arcs: an edge whose ends and middle lie on one source circle (chord middles sit
    /// inside by the sagitta, at most the flattening error) belongs to that circle; a maximal run of such edges is
    /// ONE arc edge (its inner vertices dropped, its end vertices projected onto the circle when they are new).
    fn arcs_back(&self, pts: &[Pt]) -> Contour {
        let n = pts.len();
        if self.circles.is_empty() || n < 3 {
            return Contour::from_points(pts.iter().copied());
        }
        // circle of every edge i (pts[i] → pts[i + 1])
        let edge_circle = |i: usize| -> Option<usize> {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let mid = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
            (0..self.circles.len()).find(|&k| {
                let c = self.circles[k];
                let r_out = c.r + c.tol + 2.0 * boolean::GRID as f64;
                // quick box test, then the three points
                (a.x - c.c.x).abs() as f64 <= r_out
                    && (a.y - c.c.y).abs() as f64 <= r_out
                    && self.on(k, a)
                    && self.on(k, b)
                    && ((mid - c.c).len() - c.r).abs() <= c.tol + 2.0 * boolean::GRID as f64
                    && a != b
            })
        };
        let ec: Vec<Option<usize>> = (0..n).map(edge_circle).collect();
        if ec.iter().all(|e| e.is_none()) {
            return Contour::from_points(pts.iter().copied());
        }
        // start at a vertex where the circle changes (so no run wraps around)
        let start = (0..n).find(|&i| ec[(i + n - 1) % n] != ec[i]);
        let snap = |k: usize, p: Pt| -> Pt {
            let c = self.circles[k];
            let d = p - c.c;
            let l = d.len();
            let q = boolean::ip(p);
            if l == 0.0 || self.pts.get(&(q.x, q.y)) == Some(&p) {
                return p; // an operand vertex keeps its own coordinates
            }
            let g = boolean::GRID as f64;
            let x = c.c.x as f64 + d.x as f64 * c.r / l;
            let y = c.c.y as f64 + d.y as f64 * c.r / l;
            Pt::new(
                ((x / g).round() * g) as Coord,
                ((y / g).round() * g) as Coord,
            )
        };
        let mut out: Vec<tr_model::Vertex> = Vec::new();
        match start {
            None => {
                // every edge on one circle: a full circle – two half arcs through the extreme vertices
                let k = ec[0].unwrap_or(0);
                let c = self.circles[k];
                let ccw = tr_model::units::cross(pts[0] - c.c, pts[1] - c.c) > 0;
                let a = snap(k, pts[0]);
                let far = (0..n)
                    .max_by(|&i, &j| (pts[i] - pts[0]).len().total_cmp(&(pts[j] - pts[0]).len()))
                    .unwrap_or(0);
                let b = snap(k, pts[far]);
                let arc = Some(tr_model::ArcEdge { center: c.c, ccw });
                out.push(tr_model::Vertex { p: a, arc });
                out.push(tr_model::Vertex { p: b, arc });
            }
            Some(s0) => {
                let mut i = 0;
                while i < n {
                    let at = (s0 + i) % n;
                    match ec[at] {
                        None => {
                            out.push(tr_model::Vertex::line(pts[at]));
                            i += 1;
                        }
                        Some(k) => {
                            let mut j = i;
                            while j < n && ec[(s0 + j) % n] == Some(k) {
                                j += 1;
                            }
                            let c = self.circles[k];
                            let ccw =
                                tr_model::units::cross(pts[at] - c.c, pts[(at + 1) % n] - c.c) > 0;
                            out.push(tr_model::Vertex {
                                p: snap(k, pts[at]),
                                arc: Some(tr_model::ArcEdge { center: c.c, ccw }),
                            });
                            // the run's end vertex is the next run's start (pushed there, projected if new)
                            if j < n {
                                let e = (s0 + j) % n;
                                if ec[e].is_none() {
                                    out.push(tr_model::Vertex::line(snap(k, pts[e])));
                                    j += 1;
                                }
                            } else if ec[s0].is_none() {
                                // the last run ends in the first vertex
                                out[0].p = snap(k, pts[s0]);
                            }
                            i = j;
                        }
                    }
                }
            }
        }
        Contour { vertices: out }
    }
    /// Model pieces of a boolean result: pinches split, slivers dropped, largest first (ties: lowest-left first).
    fn pieces(&self, s: Shapes) -> Cut {
        let mut cut = Cut::default();
        for shape in boolean::canonical(boolean::split_pinched(s)) {
            if shape.is_empty() || shape[0].len() < 3 {
                continue;
            }
            let area = boolean::area(&vec![shape.clone()]);
            if area < SLIVER_AREA {
                cut.slivers += 1;
                continue;
            }
            let outer = self.contour(&shape[0]);
            if !encloses(&outer) {
                cut.slivers += 1;
                continue;
            }
            let holes = shape[1..]
                .iter()
                .map(|h| self.contour(h))
                .filter(encloses)
                .collect();
            cut.pieces.push(Piece { outer, holes, area });
        }
        // stable: canonical order (lowest-left first) stays among equal areas
        cut.pieces.sort_by(|a, b| b.area.total_cmp(&a.area));
        cut
    }
}

/// A contour that encloses an area: three corners, or two joined by arc edges (a full circle).
fn encloses(c: &Contour) -> bool {
    c.len() >= 3 || (c.len() == 2 && c.has_arcs())
}

/// Area of a contour as the operations see it (arcs flattened within `tol`), model units². A contour larger than
/// the range of the overlay is summed from the corners: the same when it does not cross itself. 0 for one with a place no
/// board file can store ([`tr_model::bounds::fits`]).
pub fn area(c: &Contour, tol: Coord) -> f64 {
    if !tr_model::bounds::fits(c) {
        return 0.0;
    }
    let ring = c.flatten(tol.clamp(1, ARC_FLAT));
    let place = if ring.len() > 2 {
        boolean::place_of([BBox::of_points(&ring)])
    } else {
        boolean::Place::InRange
    };
    if let boolean::Place::Move(d) = place {
        // the first corner on the grid: the area does not depend on the place
        let on_grid = |v: Coord, d: Coord| d - (v + d).rem_euclid(boolean::GRID);
        let d = Pt::new(on_grid(ring[0].x, d.x), on_grid(ring[0].y, d.y));
        return boolean::area(&Back::default().shapes(&c.translated(d), tol));
    }
    if place == boolean::Place::TooLarge {
        let from = ring[0];
        let next = ring.iter().cycle().skip(1);
        let twice: i128 = ring
            .iter()
            .zip(next)
            .map(|(p, q)| tr_model::units::cross(*p - from, *q - from))
            .sum();
        return (twice as f64 / 2.0).abs();
    }
    boolean::area(&Back::default().shapes(c, tol))
}

/// Area two contours share, model units² (0 = apart or only touching).
pub fn common_area(a: &Contour, b: &Contour, tol: Coord) -> f64 {
    let mut back = Back::default();
    boolean::area(&boolean::intersection(
        &back.shapes(a, tol),
        &back.shapes(b, tol),
    ))
}

/// The union of `outlines`, one [`Group`] per connected area: outlines that overlap or share a piece of an edge are
/// one group; outlines that only touch in a point stay apart (the area is split there). Every outline is a member
/// of exactly one group; groups are ordered by their first member. A group of one member has that member's own
/// outline (flattened).
pub fn union_groups(outlines: &[Contour], tol: Coord) -> Vec<Group> {
    let mut back = Back::default();
    let each: Vec<Shapes> = outlines.iter().map(|c| back.shapes(c, tol)).collect();
    let all = boolean::canonical(boolean::split_pinched(boolean::union_all(each.iter())));
    let mut groups: Vec<Group> = Vec::new();
    let mut taken = vec![false; outlines.len()];
    for shape in all {
        if shape.is_empty() || shape[0].len() < 3 {
            continue;
        }
        let one: Shapes = vec![shape.clone()];
        let members: Vec<usize> = (0..outlines.len())
            .filter(|&i| {
                !taken[i]
                    && !each[i].is_empty()
                    && boolean::area(&boolean::intersection(&each[i], &one)) > 0.0
            })
            .collect();
        if members.is_empty() {
            continue;
        }
        for &i in &members {
            taken[i] = true;
        }
        groups.push(Group {
            members,
            outer: back.contour(&shape[0]),
            holes: shape[1..]
                .iter()
                .map(|h| back.contour(h))
                .filter(encloses)
                .collect(),
        });
    }
    groups.sort_by_key(|g| g.members[0]);
    groups
}

/// `base` minus every outline of `cuts`: the pieces that are left (none when the base is covered). A cut that lies
/// fully inside the base leaves one piece with the base's own outline and the cut as a hole.
pub fn subtract(base: &Contour, cuts: &[Contour], tol: Coord) -> Cut {
    let mut back = Back::default();
    let b = back.shapes(base, tol);
    let c: Vec<Shapes> = cuts.iter().map(|c| back.shapes(c, tol)).collect();
    let out = boolean::difference(&b, &boolean::union_all(c.iter()));
    back.pieces(out)
}

/// The band a line path of `width` covers: every leg as a track (round ends and joins, chords within `tol`).
pub fn path_band(path: &[Pt], width: Coord, tol: Coord) -> Shapes {
    let hw = (width / 2).max(1);
    let legs: Vec<Shapes> = path
        .windows(2)
        .filter(|ab| ab[0] != ab[1])
        .map(|ab| {
            boolean::to_polys(
                &Shape::Capsule {
                    a: ab[0],
                    b: ab[1],
                    hw,
                },
                tol.max(1),
                false,
            )
        })
        .collect();
    boolean::union_all(legs.iter())
}

/// `outline` minus the band of a line path `width` wide (Place › Slice Polygon Pour). Two or more pieces = the path
/// cut the outline apart; one piece = it did not get through (the caller changes nothing then).
pub fn slice(outline: &Contour, path: &[Pt], width: Coord, tol: Coord) -> Cut {
    let mut back = Back::default();
    let o = back.shapes(outline, tol);
    let ft = tol.clamp(1, ARC_FLAT);
    // the band's round ends and joins: true arcs where they bite into the outline
    for &q in path {
        back.circle(q, (width / 2).max(1) as f64, ft);
    }
    let out = boolean::difference(&o, &path_band(path, width, ft));
    back.pieces(out)
}

/// The outer boundary of the copper of tracks and arcs (the "Use Outer Edges" fallback of Create … from Selected
/// Primitives): one contour per connected piece of copper, holes ignored (a closed frame gives its outside edge,
/// an open U its own outline). Round ends and arc tracks give true arc edges (Q-109).
pub fn outer_edge(
    tracks: &[&tr_model::Track],
    arcs: &[&tr_model::Arc],
    tol: Coord,
) -> Vec<Contour> {
    let tol = tol.clamp(1, ARC_FLAT);
    let mut back = Back::default();
    for t in tracks {
        let hw = (t.width / 2).max(1) as f64;
        back.circle(t.start, hw, tol);
        back.circle(t.end, hw, tol);
    }
    for a in arcs {
        let hw = (a.width / 2).max(1) as f64;
        let r = a.radius as f64;
        back.circle(a.center, r + hw, tol);
        back.circle(a.center, r - hw, tol);
        for deg in [a.start_angle, a.end_angle] {
            let t = deg.to_radians();
            let e = Pt::new(
                a.center.x + (r * t.cos()).round() as Coord,
                a.center.y + (r * t.sin()).round() as Coord,
            );
            back.circle(e, hw, tol);
        }
    }
    let mut parts: Vec<Shapes> = Vec::new();
    for t in tracks {
        let hw = (t.width / 2).max(1);
        let s = if t.start == t.end {
            Shape::Circle { c: t.start, r: hw }
        } else {
            Shape::Capsule {
                a: t.start,
                b: t.end,
                hw,
            }
        };
        parts.push(boolean::to_polys(&s, tol, false));
    }
    for a in arcs {
        let mut sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
        if sweep == 0.0 {
            sweep = 360.0;
        }
        let s = Shape::Arc {
            c: a.center,
            radius: a.radius,
            start_deg: a.start_angle,
            sweep_deg: sweep,
            hw: (a.width / 2).max(1),
        };
        parts.push(boolean::to_polys(&s, tol, false));
    }
    let all = boolean::canonical(boolean::split_pinched(boolean::union_all(parts.iter())));
    all.iter()
        .filter(|sh| !sh.is_empty() && sh[0].len() >= 3)
        .map(|sh| back.contour(&sh[0]))
        .filter(encloses)
        .collect()
}

/// `c` grown outward by `d` (shrunk for d < 0) with round corners – the path of a round tool of radius |d| along the
/// outline (Create Primitives from Board Shape › Route Tool Outline, Q-109): one contour per piece left, arc edges
/// and the round corners as true arcs, counter-clockwise.
pub fn grown(c: &Contour, d: Coord, tol: Coord) -> Vec<Contour> {
    let tol = tol.clamp(1, ARC_FLAT);
    let mut back = Back::default();
    let s = back.shapes(c, tol);
    let n = c.vertices.len();
    // the tangent direction (unit) leaving / entering vertex i along the outline
    let dir = |a: Pt, b: Pt| {
        let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let l = x.hypot(y).max(1e-9);
        (x / l, y / l)
    };
    let tangent = |at: Pt, arc: Option<tr_model::ArcEdge>, towards: Pt| match arc {
        None => dir(at, towards),
        Some(a) => {
            let (rx, ry) = dir(a.center, at);
            if a.ccw {
                (-ry, rx)
            } else {
                (ry, -rx)
            }
        }
    };
    for (i, v) in c.vertices.iter().enumerate() {
        // a round corner only where the outline has a corner (tangents differ) – not where an arc runs on smoothly
        let prev = c.vertices[(i + n - 1) % n];
        let next = c.vertices[(i + 1) % n].p;
        let out = tangent(v.p, v.arc, next);
        let inc = match prev.arc {
            None => dir(prev.p, v.p),
            Some(_) => tangent(v.p, prev.arc, v.p),
        };
        if (out.0 * inc.0 + out.1 * inc.1) < 0.9998 {
            back.circle(v.p, d.unsigned_abs() as f64, tol);
        }
        if let Some(a) = v.arc {
            let r = (v.p - a.center).len();
            back.circle(a.center, r + d as f64, tol);
            back.circle(a.center, r - d as f64, tol);
        }
    }
    let out = boolean::offset(&s, d, boolean::Join::Round(tol));
    // the operand's own corners are not vertices of the result: forget them, so a result vertex near one is not
    // mistaken for it
    back.pts.clear();
    back.pieces(out)
        .pieces
        .into_iter()
        .map(|p| p.outer)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::Rng;
    use tr_model::units::{mm, Rect};

    const TOL: Coord = 5 * UM;

    fn p(x: f64, y: f64) -> Pt {
        Pt::mm(x, y)
    }
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
        Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
    }
    fn poly(pts: &[(f64, f64)]) -> Contour {
        Contour::from_points(pts.iter().map(|&(x, y)| p(x, y)))
    }
    /// Vertices in mm from the lowest-left one (cyclic comparison).
    fn vs(c: &Contour) -> Vec<(f64, f64)> {
        let k = (0..c.len())
            .min_by_key(|&i| (c.vertices[i].p.x, c.vertices[i].p.y))
            .unwrap();
        let mut v: Vec<_> = c
            .vertices
            .iter()
            .map(|v| (tr_model::units::to_mm(v.p.x), tr_model::units::to_mm(v.p.y)))
            .collect();
        v.rotate_left(k);
        v
    }
    fn mm2(a: f64) -> f64 {
        a / (mm(1.0) as f64).powi(2)
    }

    #[test]
    fn union_of_two_overlapping_rectangles_has_the_exact_corners() {
        let g = union_groups(
            &[rect(0.0, 0.0, 10.0, 10.0), rect(5.0, 5.0, 15.0, 15.0)],
            TOL,
        );
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].members, vec![0, 1]);
        assert!(g[0].holes.is_empty());
        assert_eq!(
            vs(&g[0].outer),
            vec![
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 5.0),
                (15.0, 5.0),
                (15.0, 15.0),
                (5.0, 15.0),
                (5.0, 10.0),
                (0.0, 10.0)
            ]
        );
        assert!(g[0].outer.is_simple(TOL) && g[0].outer.signed_area2() > 0);
    }

    #[test]
    fn touching_along_an_edge_joins_touching_in_a_point_and_apart_do_not() {
        // shared edge x = 10
        let g = union_groups(
            &[rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 2.0, 20.0, 8.0)],
            TOL,
        );
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].outer.len(), 8);
        // one common corner only
        let g = union_groups(
            &[rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 10.0, 20.0, 20.0)],
            TOL,
        );
        assert_eq!(
            g.iter().map(|g| g.members.clone()).collect::<Vec<_>>(),
            vec![vec![0], vec![1]]
        );
        // apart; a third one bridges the first two; group order = first member
        let g = union_groups(
            &[
                rect(30.0, 0.0, 40.0, 10.0),
                rect(0.0, 0.0, 10.0, 10.0),
                rect(12.0, 0.0, 20.0, 10.0),
                rect(9.0, 4.0, 13.0, 6.0),
            ],
            TOL,
        );
        assert_eq!(
            g.iter().map(|g| g.members.clone()).collect::<Vec<_>>(),
            vec![vec![0], vec![1, 2, 3]]
        );
        assert_eq!(vs(&g[0].outer), vs(&rect(30.0, 0.0, 40.0, 10.0)));
    }

    #[test]
    fn a_c_and_its_mirror_make_a_ring_with_one_hole() {
        let c = poly(&[
            (0.0, 0.0),
            (6.0, 0.0),
            (6.0, 2.0),
            (2.0, 2.0),
            (2.0, 8.0),
            (6.0, 8.0),
            (6.0, 10.0),
            (0.0, 10.0),
        ]);
        let m = poly(&[
            (12.0, 0.0),
            (12.0, 10.0),
            (6.0, 10.0),
            (6.0, 8.0),
            (10.0, 8.0),
            (10.0, 2.0),
            (6.0, 2.0),
            (6.0, 0.0),
        ]);
        let g = union_groups(&[c, m], TOL);
        assert_eq!(g.len(), 1);
        assert_eq!(vs(&g[0].outer), vs(&rect(0.0, 0.0, 12.0, 10.0)));
        assert_eq!(g[0].holes.len(), 1);
        assert_eq!(vs(&g[0].holes[0]), vs(&rect(2.0, 2.0, 10.0, 8.0)));
        assert!(
            g[0].holes[0].signed_area2() > 0,
            "holes are counter-clockwise too"
        );
    }

    #[test]
    fn subtract_across_an_edge_inside_in_two_and_all() {
        let base = rect(0.0, 0.0, 10.0, 10.0);
        // across the right edge
        let c = subtract(&base, &[rect(8.0, 3.0, 12.0, 7.0)], TOL);
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(
            vs(&c.pieces[0].outer),
            vec![
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 3.0),
                (8.0, 3.0),
                (8.0, 7.0),
                (10.0, 7.0),
                (10.0, 10.0),
                (0.0, 10.0)
            ]
        );
        assert!((mm2(c.pieces[0].area) - 92.0).abs() < 1e-9);
        // fully inside: the base outline stays, the cut is a hole
        let c = subtract(&base, &[rect(3.0, 3.0, 5.0, 5.0)], TOL);
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(c.pieces[0].outer, base);
        assert_eq!(vs(&c.pieces[0].holes[0]), vs(&rect(3.0, 3.0, 5.0, 5.0)));
        // cut in two: the larger piece first
        let c = subtract(&base, &[rect(-1.0, 6.0, 11.0, 7.0)], TOL);
        assert_eq!(c.pieces.len(), 2);
        assert_eq!(vs(&c.pieces[0].outer), vs(&rect(0.0, 0.0, 10.0, 6.0)));
        assert_eq!(vs(&c.pieces[1].outer), vs(&rect(0.0, 7.0, 10.0, 10.0)));
        // covered: nothing left; apart: unchanged
        assert!(subtract(&base, &[rect(-1.0, -1.0, 11.0, 11.0)], TOL)
            .pieces
            .is_empty());
        let c = subtract(&base, &[rect(20.0, 0.0, 30.0, 10.0)], TOL);
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(c.pieces[0].outer, base);
        // touching from outside along an edge: unchanged too
        assert_eq!(
            subtract(&base, &[rect(10.0, 0.0, 20.0, 10.0)], TOL).pieces[0].outer,
            base
        );
    }

    #[test]
    fn slice_through_the_middle_gives_two_exact_halves() {
        // spec acceptance 4: 10 × 10 mm, 0.254 mm line through the middle → two pours 10 × 4.873 mm, 0.254 mm apart
        let c = slice(
            &rect(0.0, 0.0, 10.0, 10.0),
            &[p(-1.0, 5.0), p(11.0, 5.0)],
            mm(0.254),
            TOL,
        );
        assert_eq!(c.pieces.len(), 2);
        assert_eq!(c.slivers, 0);
        assert_eq!(vs(&c.pieces[0].outer), vs(&rect(0.0, 0.0, 10.0, 4.873)));
        assert_eq!(vs(&c.pieces[1].outer), vs(&rect(0.0, 5.127, 10.0, 10.0)));
        // vertical too
        let c = slice(
            &rect(0.0, 0.0, 10.0, 10.0),
            &[p(5.0, 12.0), p(5.0, -2.0)],
            mm(0.254),
            TOL,
        );
        assert_eq!(vs(&c.pieces[0].outer), vs(&rect(0.0, 0.0, 4.873, 10.0)));
        assert_eq!(vs(&c.pieces[1].outer), vs(&rect(5.127, 0.0, 10.0, 10.0)));
    }

    #[test]
    fn slice_that_ends_inside_or_misses_leaves_one_piece() {
        let o = rect(0.0, 0.0, 10.0, 10.0);
        let c = slice(&o, &[p(-1.0, 5.0), p(6.0, 5.0)], mm(0.254), TOL);
        assert_eq!(c.pieces.len(), 1, "a notch, not a cut");
        let c = slice(&o, &[p(-5.0, 20.0), p(15.0, 20.0)], mm(0.254), TOL);
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(c.pieces[0].outer, o);
        // a path of one point / no path: nothing
        assert_eq!(slice(&o, &[p(5.0, 5.0)], mm(0.254), TOL).pieces[0].outer, o);
    }

    #[test]
    fn slice_with_a_bent_path_and_a_band_wider_than_the_pour() {
        let o = rect(0.0, 0.0, 10.0, 10.0);
        // in from the left at y = 3, up at x = 5, out through the top: an L-shaped cut → 2 pieces
        let c = slice(&o, &[p(-1.0, 3.0), p(5.0, 3.0), p(5.0, 11.0)], mm(0.5), TOL);
        assert_eq!(c.pieces.len(), 2);
        let total: f64 = c.pieces.iter().map(|x| mm2(x.area)).sum();
        // band area inside the pour ≈ 0.5 × (5 + 7) + corner effects: the pieces lose between 5.9 and 6.2 mm²
        assert!((93.8..94.1).contains(&total), "{total}");
        assert!(c.pieces.iter().all(|x| x.outer.is_simple(TOL)));
        // a band wider than the pour: nothing is left
        let c = slice(&o, &[p(-20.0, 5.0), p(30.0, 5.0)], mm(30.0), TOL);
        assert!(c.pieces.is_empty());
    }

    #[test]
    fn slivers_are_dropped_and_counted() {
        // the cut leaves a strip 0.5 µm × 1 µm = 0.5 µm² at the right edge
        let base = rect(0.0, 0.0, 10.0, 0.001);
        let c = subtract(&base, &[rect(5.0, -1.0, 9.9995, 1.0)], TOL);
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(c.slivers, 1);
    }

    #[test]
    fn arcs_are_flattened_for_the_operation_and_come_back_as_arcs() {
        let disc = Contour::circle(p(5.0, 5.0), mm(2.0));
        let a = mm2(area(&disc, TOL));
        let exact = std::f64::consts::PI * 4.0;
        assert!(
            a < exact && exact - a < 0.01,
            "flattened within 1 µm: {a} vs {exact}"
        );
        let c = subtract(
            &rect(0.0, 0.0, 10.0, 10.0),
            std::slice::from_ref(&disc),
            TOL,
        );
        assert_eq!(c.pieces.len(), 1);
        assert_eq!(c.pieces[0].holes.len(), 1);
        // Q-109: the hole is the circle again – arc edges only, every vertex on it, centre kept
        let h = &c.pieces[0].holes[0];
        assert!(
            h.vertices
                .iter()
                .all(|v| v.arc.is_some_and(|a| a.center == p(5.0, 5.0))),
            "{h:?}"
        );
        assert!(h
            .vertices
            .iter()
            .all(|v| ((v.p - p(5.0, 5.0)).len() - mm(2.0) as f64).abs()
                <= 2.0 * crate::boolean::GRID as f64));
        assert!((h.signed_area().abs() / (mm(1.0) as f64).powi(2) - exact).abs() < 1e-6);
        assert!((mm2(c.pieces[0].area) - (100.0 - a)).abs() < 1e-9);
        // a file-grid vertex (2.54 nm steps – not on the 1 nm boolean grid) comes back exactly
        let odd = Contour::from_points([
            Pt::new(254 * 3, 254 * 7),
            Pt::new(254 * 4_000_001, 254 * 7),
            Pt::new(254 * 4_000_001, 254 * 3_000_003),
            Pt::new(254 * 3, 254 * 3_000_003),
        ]);
        let g = union_groups(&[odd.clone(), rect(50.0, 50.0, 60.0, 60.0)], TOL);
        assert_eq!(g[0].outer, odd);
        assert_eq!(common_area(&odd, &rect(50.0, 50.0, 60.0, 60.0), TOL), 0.0);
    }

    #[test]
    fn arcs_survive_union_subtract_and_slice() {
        let g = 2.0 * crate::boolean::GRID as f64;
        let on = |c: &Contour, ctr: Pt, r: f64| {
            c.vertices
                .iter()
                .filter(|v| v.arc.is_some_and(|a| a.center == ctr))
                .all(|v| ((v.p - ctr).len() - r).abs() <= g)
        };
        // a disc across the edge of a square: the square loses a true concave arc
        let disc = Contour::circle(p(10.0, 5.0), mm(2.0));
        let c = subtract(
            &rect(0.0, 0.0, 10.0, 10.0),
            std::slice::from_ref(&disc),
            TOL,
        );
        assert_eq!(c.pieces.len(), 1);
        let o = &c.pieces[0].outer;
        let arcs: Vec<_> = o.vertices.iter().filter(|v| v.arc.is_some()).collect();
        assert_eq!(arcs.len(), 1, "{o:?}");
        assert!(on(o, p(10.0, 5.0), mm(2.0) as f64));
        // the arc's ends are the projected crossings (10, 3) / (10, 7) – on the 1 nm grid, within 2 nm
        assert!(
            o.vertices.iter().any(|v| (v.p - p(10.0, 3.0)).len() <= g)
                && o.vertices.iter().any(|v| (v.p - p(10.0, 7.0)).len() <= g)
        );
        let exact = 100.0 - std::f64::consts::PI * 2.0;
        assert!(
            (mm2(o.signed_area()) - exact).abs() < 1e-5,
            "{}",
            mm2(o.signed_area())
        );
        // union of the disc and the square: one outline with a convex arc of 3/4 … less than a full turn
        let gs = union_groups(&[rect(0.0, 0.0, 10.0, 10.0), disc.clone()], TOL);
        assert_eq!(gs.len(), 1);
        assert!(gs[0].outer.has_arcs() && on(&gs[0].outer, p(10.0, 5.0), mm(2.0) as f64));
        let exact = 100.0 + std::f64::consts::PI * 2.0;
        assert!((mm2(gs[0].outer.signed_area()) - exact).abs() < 1e-5);
        // a disc sliced through its centre: two half discs, each one arc + the cut edge
        let cut = slice(
            &Contour::circle(p(0.0, 0.0), mm(5.0)),
            &[p(-6.0, 0.0), p(6.0, 0.0)],
            mm(0.2),
            TOL,
        );
        assert_eq!(cut.pieces.len(), 2);
        for pc in &cut.pieces {
            assert!(
                pc.outer.has_arcs() && on(&pc.outer, p(0.0, 0.0), mm(5.0) as f64),
                "{:?}",
                pc.outer
            );
            assert!(pc.outer.is_simple(UM));
        }
        // outlines of lines only stay without arcs
        let c = subtract(
            &rect(0.0, 0.0, 10.0, 10.0),
            &[rect(5.0, 5.0, 15.0, 15.0)],
            TOL,
        );
        assert!(!c.pieces[0].outer.has_arcs());
    }

    #[test]
    fn grown_rounds_the_corners_and_keeps_arcs() {
        let g = 2.0 * crate::boolean::GRID as f64;
        // a 10 x 10 square grown by 0.5 mm: four straight sides + four quarter arcs about the corners
        let c = grown(&rect(0.0, 0.0, 10.0, 10.0), mm(0.5), TOL);
        assert_eq!(c.len(), 1);
        let arcs: Vec<_> = c[0].vertices.iter().filter_map(|v| v.arc).collect();
        assert_eq!(arcs.len(), 4, "{:?}", c[0]);
        assert!(
            arcs.iter().any(|a| a.center == p(10.0, 10.0))
                && arcs.iter().any(|a| a.center == p(0.0, 0.0))
        );
        let exact = 11.0 * 11.0 - 1.0 + std::f64::consts::PI * 0.25;
        assert!(
            (mm2(c[0].signed_area().abs()) - exact).abs() < 1e-4,
            "{}",
            mm2(c[0].signed_area().abs())
        );
        // shrunk: a plain smaller square
        let s = grown(&rect(0.0, 0.0, 10.0, 10.0), -mm(0.5), TOL);
        assert_eq!(s.len(), 1);
        assert!(!s[0].has_arcs());
        let bb = s[0].bbox();
        assert!((bb.min - p(0.5, 0.5)).len() <= g && (bb.max - p(9.5, 9.5)).len() <= g);
        // a disc grows into a bigger disc of the same centre
        let d = grown(&Contour::circle(p(5.0, 5.0), mm(2.0)), mm(1.0), TOL);
        assert!(
            d[0].vertices
                .iter()
                .all(|v| v.arc.is_some_and(|a| a.center == p(5.0, 5.0))),
            "{:?}",
            d[0]
        );
    }

    #[test]
    fn outer_edge_of_a_frame_with_a_gap_and_of_an_open_u() {
        use tr_model::{Layer, PrimFlags, Track, TrackId};
        let t = |a: Pt, b: Pt| Track {
            id: TrackId(0),
            layer: Layer::Copper(0),
            start: a,
            end: b,
            width: mm(0.2),
            net: None,
            component: None,
            flags: PrimFlags::default(),
            union_index: 0,
            pour: None,
        };
        // 10 × 10 frame whose last track stops 0.1 mm short: the round ends still overlap → one outside edge
        let frame = [
            t(p(0.0, 0.0), p(10.0, 0.0)),
            t(p(10.0, 0.0), p(10.0, 10.0)),
            t(p(10.0, 10.0), p(0.0, 10.0)),
            t(p(0.0, 10.0), p(0.0, 0.1)),
        ];
        let refs: Vec<&Track> = frame.iter().collect();
        let c = outer_edge(&refs, &[], TOL);
        assert_eq!(c.len(), 1);
        let bb = c[0].bbox();
        let near = |a: Pt, b: Pt| (a - b).len() <= 2.0 * crate::boolean::GRID as f64;
        assert!(
            near(bb.min, p(-0.1, -0.1)) && near(bb.max, p(10.1, 10.1)),
            "{bb:?}"
        );
        // the outside edge only: area ≈ 10.2² minus the four rounded corners, the inside of the frame is part of it
        let a = mm2(area(&c[0], TOL));
        assert!((103.9..104.04).contains(&a), "{a}");
        // Q-109: the rounded corners (track ends) are true arcs of radius 0.1 mm around the frame's corners
        let arcs: Vec<_> = c[0].vertices.iter().filter_map(|v| v.arc).collect();
        assert!(arcs.len() >= 4, "{:?}", c[0]);
        assert!(
            arcs.iter().any(|a| a.center == p(10.0, 10.0))
                && arcs.iter().any(|a| a.center == p(10.0, 0.0))
        );
        assert!(c[0].is_simple(UM));
        // an open U (KB-0318): its own outline, the opening stays open
        let u = [
            t(p(0.0, 10.0), p(0.0, 0.0)),
            t(p(0.0, 0.0), p(10.0, 0.0)),
            t(p(10.0, 0.0), p(10.0, 10.0)),
        ];
        let refs: Vec<&Track> = u.iter().collect();
        let c = outer_edge(&refs, &[], TOL);
        assert_eq!(c.len(), 1);
        let a = mm2(area(&c[0], TOL));
        assert!(
            (5.9..6.1).contains(&a),
            "copper of three 0.2 mm tracks ≈ 6 mm²: {a}"
        );
        // two loose tracks: two contours
        let two = [t(p(0.0, 0.0), p(5.0, 0.0)), t(p(0.0, 5.0), p(5.0, 5.0))];
        let refs: Vec<&Track> = two.iter().collect();
        assert_eq!(outer_edge(&refs, &[], TOL).len(), 2);
        // an arc track: a half ring
        use tr_model::{Arc, ArcId};
        let arc = Arc {
            id: ArcId(0),
            layer: Layer::Copper(0),
            center: p(0.0, 0.0),
            radius: mm(5.0),
            start_angle: 0.0,
            end_angle: 180.0,
            width: mm(0.2),
            net: None,
            component: None,
            flags: PrimFlags::default(),
            union_index: 0,
        };
        let c = outer_edge(&[], &[&arc], TOL);
        assert_eq!(c.len(), 1);
        let a = mm2(area(&c[0], TOL));
        assert!((3.1..3.2).contains(&a), "π · 5 · 0.2 + caps ≈ 3.17: {a}");
    }

    fn star(rng: &mut Rng, cx: i64, cy: i64) -> Contour {
        let n = rng.range(4, 12) as usize;
        let pts: Vec<Pt> = (0..n)
            .map(|k| {
                let a = (k as f64 + 0.1 + 0.8 * rng.range(0, 1000) as f64 / 1000.0) / n as f64
                    * std::f64::consts::TAU;
                let r = rng.range(2_000, 9_000) as f64 * 1e5; // 2 … 9 mm
                Pt::new(
                    cx + (r * a.cos()).round() as Coord,
                    cy + (r * a.sin()).round() as Coord,
                )
            })
            .collect();
        let c = Contour::from_points(pts);
        if rng.chance(0.5) {
            c.reversed()
        } else {
            c
        }
    }

    /// Area identities on random star polygons (spec §8): |A ∪ B| + |A ∩ B| = |A| + |B|, |A| = |A ∖ B| + |A ∩ B|;
    /// every result contour is simple and counter-clockwise.
    #[test]
    fn area_identities_and_simple_results_on_random_outlines() {
        let mut rng = Rng::new(53);
        let unit = (mm(1.0) as f64).powi(2);
        // overlay vertices are rounded to 1 nm: per vertex at most ~1 nm × edge length of error
        let eps = 1e-4 * unit;
        for round in 0..400 {
            let a = star(&mut rng, 0, 0);
            let (dx, dy) = (rng.range(-8, 8) * mm(1.0), rng.range(-8, 8) * mm(1.0));
            let b = star(&mut rng, dx, dy);
            if !a.is_simple(TOL) || !b.is_simple(TOL) {
                continue;
            }
            let (aa, ab, ai) = (area(&a, TOL), area(&b, TOL), common_area(&a, &b, TOL));
            let g = union_groups(&[a.clone(), b.clone()], TOL);
            let au: f64 = g
                .iter()
                .map(|g| area(&g.outer, TOL) - g.holes.iter().map(|h| area(h, TOL)).sum::<f64>())
                .sum();
            assert!(
                (au + ai - aa - ab).abs() < eps,
                "round {round}: union {au} + common {ai} != {aa} + {ab}"
            );
            if ai > SLIVER_AREA {
                assert_eq!(
                    g.len(),
                    1,
                    "round {round}: overlapping outlines are one group"
                );
                assert_eq!(g[0].members, vec![0, 1]);
            }
            let d = subtract(&a, std::slice::from_ref(&b), TOL);
            let ad: f64 = d.pieces.iter().map(|x| x.area).sum();
            assert!(
                d.slivers > 0 || (aa - ad - ai).abs() < eps,
                "round {round}: {aa} != {ad} + {ai}"
            );
            for c in g
                .iter()
                .flat_map(|g| std::iter::once(&g.outer).chain(&g.holes))
                .chain(
                    d.pieces
                        .iter()
                        .flat_map(|x| std::iter::once(&x.outer).chain(&x.holes)),
                )
            {
                assert!(c.is_simple(TOL), "round {round}: {c:?}");
                assert!(c.signed_area2() > 0, "round {round}");
            }
            // a slice through the centre of A cuts it apart (a star polygon holds its centre)
            let s = slice(
                &a,
                &[Pt::new(-mm(30.0), 0), Pt::new(mm(30.0), 0)],
                mm(0.2),
                TOL,
            );
            assert!(s.pieces.len() >= 2 || s.slivers > 0, "round {round}");
            let left: f64 = s.pieces.iter().map(|x| x.area).sum();
            assert!(left < aa, "round {round}");
        }
    }
}
