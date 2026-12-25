//! Polygon booleans and offsets on top of `i_overlay` (MIT OR Apache-2.0),
//! integer i32 engine => deterministic output.
//!
//! Boolean grid: the i32 engine works on a grid of [`GRID`] model units
//! (1 nm). `ip` rounds model coordinates to the grid, `pt` scales back, so
//! boolean results are exact multiples of 1 nm. Rounding moves a vertex by at
//! most 0.71 nm; circumscribed (obstacle) polygonization adds
//! [`OBSTACLE_SLACK`] to the radius, so obstacles never get thinner than the
//! rule.
//! Range: |coord| <= (2^30-1) grid units (~1.07 m); conversion panics outside
//! (documented limit).

use crate::dist::core_of;
use crate::range::grown_ring;
use crate::shape::*;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::angle::Angle;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::mesh::int::arc::ArcOptions;
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::style::{IntLineJoin, IntOutlineStyle};

pub type IP = IntPoint<i32>;
/// shapes -> contours (first outer CCW, then holes CW) -> points
pub type Shapes = Vec<Vec<Vec<IP>>>;

pub(crate) const LIM: i64 = (1 << 30) - 1;

/// `bb` cut to the range the overlay can hold. Windows (tiles grown by a pour
/// reach) may stick out of it; no copper does, so clipping with the cut
/// window gives the same result (Q-432).
pub fn in_range(bb: BBox) -> BBox {
    let c = |p: Pt| {
        let max = LIM * GRID;
        Pt::new(p.x.clamp(-max, max), p.y.clamp(-max, max))
    };
    BBox {
        min: c(bb.min),
        max: c(bb.max),
    }
}

/// Where copper lies for the overlay ([`place_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    InRange,
    /// Beyond the range, but in it once moved by this much (whole grid steps).
    Move(Pt),
    /// Larger than the range, or beyond [`NO_PLACE`].
    TooLarge,
}

/// Room left at the edge of the range: circumscribed polygons, slack and chord errors lie outside the box of a shape.
const RANGE_MARGIN: Coord = 100 * crate::shape::UM;

/// Farther from the origin (22 km) lies nothing: the number of a damaged file. Sums and products of places up to here
/// stay in range.
const NO_PLACE: Coord = 1 << 51;

/// For questions whose answer does not depend on the place.
pub(crate) fn place_of(boxes: impl IntoIterator<Item = BBox>) -> Place {
    let Some(bb) = boxes.into_iter().reduce(|a, b| a.union(b)) else {
        return Place::InRange;
    };
    let is_place = |v: Coord| (-NO_PLACE..=NO_PLACE).contains(&v);
    if ![bb.min.x, bb.min.y, bb.max.x, bb.max.y]
        .into_iter()
        .all(is_place)
    {
        return Place::TooLarge;
    }
    let fits = |b: BBox| {
        let b = b.inflate(RANGE_MARGIN);
        in_range(b) == b
    };
    if fits(bb) {
        return Place::InRange;
    }
    let mid = |a: Coord, b: Coord| -snap_down(a + (b - a) / 2);
    let d = Pt::new(mid(bb.min.x, bb.max.x), mid(bb.min.y, bb.max.y));
    let at = |p: Pt| Pt::new(p.x + d.x, p.y + d.y);
    let moved = BBox {
        min: at(bb.min),
        max: at(bb.max),
    };
    if fits(moved) {
        Place::Move(d)
    } else {
        Place::TooLarge
    }
}

/// Boolean grid size in model units (1 nm).
pub const GRID: Coord = NM;

/// Extra radius of circumscribed (obstacle) polygons: covers vertex rounding
/// to the grid (≤ 0.71 nm) and the rounding of intersection vertices created
/// by the overlay (measured up to ~1.3 nm short without it on the budget
/// board), so poured copper is never closer than the rule.
pub const OBSTACLE_SLACK: Coord = 3 * GRID;

/// Extra growth of obstacles built with the overlay's offset (non-convex
/// polygons, already polygonized areas) on top of [`OBSTACLE_SLACK`]: the
/// round-join arc vertices and the rounded output vertices of `offset` land
/// up to ~3.1 nm inside the exact offset beyond the chord tolerance (measured
/// by `tests/boolean_props.rs` over 3 000 random inputs; with
/// `OBSTACLE_SLACK` alone the boundary came 0.05 nm short of `d` once).
pub const OFFSET_SLACK: Coord = 4 * GRID;

/// Relative shortfall of the overlay's round joins: the join arcs of
/// `offset(d)` lie up to ~1.3e-5 · d inside the exact offset on top of the
/// chord tolerance (7 nm at d = 0.53 mm, 22 nm at 2 mm – independent of the
/// tolerance; found by `tests/online_props.rs`, measured in
/// `tests/boolean_props.rs`). Obstacle offsets grow by `d / OFFSET_REL` more
/// (3.05e-5 · d).
pub const OFFSET_REL: Coord = 32_768;

/// Extra growth (model units) an obstacle offset by `d` with chord tolerance
/// `t` needs so it contains the true offset.
pub fn offset_extra(d: Coord, t: Coord) -> Coord {
    t + OFFSET_SLACK + d / OFFSET_REL + GRID
}

/// Model length -> grid length (rounded to nearest, ties away from zero).
#[inline]
pub fn to_grid(v: Coord) -> i64 {
    let h = GRID / 2;
    if v >= 0 {
        (v + h).div_euclid(GRID)
    } else {
        -((-v + h).div_euclid(GRID))
    }
}

/// Snap a model coordinate down to the grid.
#[inline]
pub fn snap_down(v: Coord) -> Coord {
    v.div_euclid(GRID) * GRID
}

#[inline]
pub fn ip(p: Pt) -> IP {
    let (x, y) = (to_grid(p.x), to_grid(p.y));
    assert!(
        x.abs() <= LIM && y.abs() <= LIM,
        "coordinate outside i32 overlay range: {p:?}"
    );
    IntPoint::new(x as i32, y as i32)
}

#[inline]
pub fn pt(p: IP) -> Pt {
    Pt::new(p.x as i64 * GRID, p.y as i64 * GRID)
}

fn dedupe(ring: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(ring.len());
    for &p in ring {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// Minkowski sum of a convex CCW ring (1, 2 or more vertices) with a disc.
/// Circumscribed, the disc is the N-gon of [`crate::shape::ngon_count`] turned
/// with every edge, one vertex square to it: the sides lie at `r / cos(π/N)`,
/// not at `r` (measured in RefEDA on tracks at seven angles and on pads,
/// Q-449).
pub fn convex_round(ring: &[Pt], r: f64, tol: Coord, circumscribe: bool) -> Vec<Pt> {
    let v = dedupe(ring);
    let n = v.len();
    let mut out = Vec::new();
    if r <= 0.0 {
        return v;
    }
    let emit_arc = |out: &mut Vec<Pt>, c: Pt, a0: f64, sweep: f64| {
        let k = if circumscribe {
            let n = crate::shape::ngon_count(r, tol as f64) as f64;
            ((n * sweep / std::f64::consts::TAU - 1e-6).ceil() as usize).max(1)
        } else {
            segments_for(r, tol as f64, sweep).max(1)
        };
        let step = sweep / k as f64;
        let rr = if circumscribe {
            r / (step / 2.0).cos()
        } else {
            r
        };
        for j in 0..=k {
            let a = a0 + step * j as f64;
            out.push(Pt::new(
                c.x + (rr * a.cos()).round() as Coord,
                c.y + (rr * a.sin()).round() as Coord,
            ));
        }
    };
    if n == 1 {
        let k = if circumscribe {
            crate::shape::ngon_count(r, tol as f64)
        } else {
            segments_for(r, tol as f64, std::f64::consts::TAU).max(8)
        };
        let step = std::f64::consts::TAU / k as f64;
        let rr = if circumscribe {
            r / (step / 2.0).cos()
        } else {
            r
        };
        for j in 0..k {
            let a = step * j as f64;
            out.push(Pt::new(
                v[0].x + (rr * a.cos()).round() as Coord,
                v[0].y + (rr * a.sin()).round() as Coord,
            ));
        }
        return out;
    }
    let normal_angle = |a: Pt, b: Pt| -> f64 {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        dy.atan2(dx) - std::f64::consts::FRAC_PI_2 // outward normal of a CCW edge
    };
    for i in 0..n {
        let prev = v[(i + n - 1) % n];
        let cur = v[i];
        let next = v[(i + 1) % n];
        let a_in = normal_angle(prev, cur);
        let a_out = normal_angle(cur, next);
        let mut sweep = a_out - a_in;
        while sweep < 0.0 {
            sweep += std::f64::consts::TAU;
        }
        while sweep >= std::f64::consts::TAU {
            sweep -= std::f64::consts::TAU;
        }
        if n == 2 {
            sweep = std::f64::consts::PI;
        }
        emit_arc(&mut out, cur, a_in, sweep);
    }
    dedupe(&out)
}

/// The hole a clearance cuts around an arc: `radius` ± `hw` from `a0` over
/// `sweep` (radians) with round ends. Measured in RefEDA (Q-449): all its
/// polygons stand at fixed board angles, a vertex at 0°. The outer side and
/// the ends are circumscribed N-gons ([`crate::shape::ngon_count`]); the
/// inner side, `q` = `radius − hw`, has its sides at `q − tol` and the
/// smallest N (a multiple of 8) whose vertices stay within `q`. `None` = the
/// inner side is smaller than the tolerance (not measured).
fn arc_hole(c: Pt, radius: Coord, a0: f64, sweep: f64, hw: Coord, tol: Coord) -> Option<Shapes> {
    use std::f64::consts::{PI, TAU};
    let (outer, q) = (radius as f64 + hw as f64, radius as f64 - hw as f64);
    let inner = q - tol as f64;
    if hw <= 0 || tol <= 0 || inner <= 0.0 {
        return None;
    }
    let sweep = sweep.min(TAU);
    let n_out = crate::shape::ngon_count(outer, tol as f64);
    // q − tol = q·cos(π/N) at the limit
    let least = PI / (inner / q).acos();
    let n_in = ((least / 8.0 - 1e-9).ceil() as usize * 8).clamp(8, 1 << 16);
    // the part of the N-gon with its sides at `apothem` between the end rays
    let side = |n: usize, apothem: f64| -> Vec<Pt> {
        let step = TAU / n as f64;
        let first = (a0 / step).floor() as i64 + 1;
        let corners = (first..).map(|k| k as f64 * step);
        let mut angles = vec![a0];
        angles.extend(corners.take_while(|a| *a < a0 + sweep));
        angles.push(a0 + sweep);
        let at = |a: f64| {
            let r = apothem / (a.rem_euclid(step) - step / 2.0).cos();
            Pt::new(
                (c.x as f64 + r * a.cos()).round() as Coord,
                (c.y as f64 + r * a.sin()).round() as Coord,
            )
        };
        angles.into_iter().map(at).collect()
    };
    let mut ring = side(n_out, outer);
    ring.extend(side(n_in, inner).into_iter().rev());
    let mut parts = vec![normalize(vec![vec![dedupe(&ring)
        .into_iter()
        .map(ip)
        .collect()]])];
    for a in [a0, a0 + sweep] {
        let end = Pt::new(
            c.x + (radius as f64 * a.cos()).round() as Coord,
            c.y + (radius as f64 * a.sin()).round() as Coord,
        );
        let cap = convex_round(&[end], hw as f64, tol, true);
        parts.push(vec![vec![cap.into_iter().map(ip).collect()]]);
    }
    Some(union_all(parts.iter()))
}

/// Ring of a thick arc (round caps). Falls back to capsule union when hw >= radius.
fn arc_ring(
    c: Pt,
    radius: Coord,
    start_deg: f64,
    sweep_deg: f64,
    hw: Coord,
    tol: Coord,
    circ: bool,
) -> Shapes {
    let (mut a0, mut sw) = (start_deg.to_radians(), sweep_deg.to_radians());
    if sw < 0.0 {
        a0 += sw;
        sw = -sw;
    }
    if hw >= radius {
        // capsules along the arc's chords: the chords lie inside the arc by up
        // to the chord tolerance, so obstacles (circ) grow by it too – else the
        // outer side came up to `tol` short (found by tests/pour_props.rs)
        let (pts, _) = crate::dist::arc_polyline(c, radius, start_deg, sweep_deg, tol);
        let hw = if circ { hw + tol } else { hw };
        let caps: Vec<Shapes> = pts
            .windows(2)
            .map(|w| {
                vec![vec![grown_ring(convex_round(
                    &[w[0], w[1]],
                    hw as f64,
                    tol,
                    circ,
                ))]]
            })
            .collect();
        return union_all(caps.iter());
    }
    if circ {
        if let Some(s) = arc_hole(c, radius, a0, sw, hw, tol) {
            return s;
        }
    }
    let ro = (radius + hw) as f64;
    let ri = (radius - hw) as f64;
    let k = segments_for(ro, tol as f64, sw).max(1);
    let step = sw / k as f64;
    let ro_eff = if circ { ro / (step / 2.0).cos() } else { ro };
    let h = hw as f64;
    let kc = segments_for(h, tol as f64, std::f64::consts::PI).max(2);
    let hc = if circ {
        h / ((std::f64::consts::PI / kc as f64) / 2.0).cos()
    } else {
        h
    };
    let at = |cx: f64, cy: f64, r: f64, a: f64| {
        Pt::new(
            (cx + r * a.cos()).round() as Coord,
            (cy + r * a.sin()).round() as Coord,
        )
    };
    let (cx, cy) = (c.x as f64, c.y as f64);
    let r = radius as f64;
    let mut ring = Vec::new();
    for j in 0..=k {
        ring.push(at(cx, cy, ro_eff, a0 + step * j as f64));
    }
    // circumscribed caps need their end vertices on the end rays at radius hc
    // as well (the tangent of the first / last cap edge passes through them);
    // the arc's own end vertices lie closer, which cut a sliver of up to the
    // chord tolerance off the cap (found by tests/props.rs)
    let caps = if circ { 0..kc + 1 } else { 1..kc };
    let a1 = a0 + sw;
    let (ex, ey) = (cx + r * a1.cos(), cy + r * a1.sin());
    for j in caps.clone() {
        ring.push(at(
            ex,
            ey,
            hc,
            a1 + std::f64::consts::PI * j as f64 / kc as f64,
        ));
    }
    for j in (0..=k).rev() {
        ring.push(at(cx, cy, ri, a0 + step * j as f64));
    }
    let (sx, sy) = (cx + r * a0.cos(), cy + r * a0.sin());
    for j in caps {
        ring.push(at(
            sx,
            sy,
            hc,
            a0 + std::f64::consts::PI + std::f64::consts::PI * j as f64 / kc as f64,
        ));
    }
    vec![vec![grown_ring(dedupe(&ring))]]
}

/// Polygonize a shape. `circumscribe = true` guarantees the polygon contains
/// the true shape (use for obstacles); otherwise vertices lie on the curve.
pub fn to_polys(s: &Shape, tol: Coord, circumscribe: bool) -> Shapes {
    if let Shape::Arc {
        c,
        radius,
        start_deg,
        sweep_deg,
        hw,
    } = s
    {
        let slack = if circumscribe { OBSTACLE_SLACK } else { 0 };
        return arc_ring(
            *c,
            *radius,
            *start_deg,
            *sweep_deg,
            *hw + slack,
            tol,
            circumscribe,
        );
    }
    inflated(s, 0, tol, circumscribe)
}

/// Polygon of `s` grown by `d` >= 0 (model units) (exact Minkowski sum with a disc,
/// polygonized with chord tolerance `tol`). Used for clearance obstacles.
/// What of it leaves the coordinate range is cut off; `s` itself must lie inside.
pub fn inflated(s: &Shape, d: Coord, tol: Coord, circumscribe: bool) -> Shapes {
    assert_in_range(s);
    grown(s, d, tol, circumscribe)
}

/// Panics when `s` leaves the coordinate range (the points of a polygon are checked by [`ip`]).
fn assert_in_range(s: &Shape) {
    // the exact box of an arc or turned rectangle costs more: only when a larger one does not settle it
    let rough = match s {
        Shape::Circle { c, r } => BBox::around(*c, *r, *r),
        Shape::Capsule { a, b, hw } => BBox::of_points(&[*a, *b]).inflate(*hw),
        Shape::Arc { c, radius, hw, .. } => BBox::around(*c, radius + hw, radius + hw),
        Shape::Rect { c, hx, hy, .. } | Shape::Octagon { c, hx, hy, .. } => {
            BBox::around(*c, hx + hy, hx + hy)
        }
        Shape::Polygon(_) => return,
    };
    if in_range(rough) != rough {
        let bb = s.bbox();
        let _ = (ip(bb.min), ip(bb.max));
    }
}

/// Polygon of a shape that already has the size of a rule in it (a relief ring or conductor), cut to the range.
pub(crate) fn grown_polys(s: &Shape, tol: Coord, circumscribe: bool) -> Shapes {
    grown(s, 0, tol, circumscribe)
}

fn grown(s: &Shape, d: Coord, tol: Coord, circumscribe: bool) -> Shapes {
    use crate::dist::CoreKind;
    let slack = if circumscribe { OBSTACLE_SLACK } else { 0 };
    if let Shape::Arc {
        c,
        radius,
        start_deg,
        sweep_deg,
        hw,
    } = s
    {
        return arc_ring(
            *c,
            *radius,
            *start_deg,
            *sweep_deg,
            *hw + d + slack,
            tol,
            circumscribe,
        );
    }
    let core = core_of(s, tol);
    let r = if core.r + d as f64 > 0.0 {
        core.r + (d + slack) as f64
    } else {
        0.0
    };
    match &core.kind {
        CoreKind::Point(p) => vec![vec![grown_ring(convex_round(&[*p], r, tol, circumscribe))]],
        CoreKind::Seg(a, b) => vec![vec![grown_ring(convex_round(
            &[*a, *b],
            r,
            tol,
            circumscribe,
        ))]],
        CoreKind::Polyline(_) | CoreKind::Arc(_) => unreachable!(),
        CoreKind::Area(rings) => {
            let convex = rings.len() == 1 && !matches!(s, Shape::Polygon(_));
            if r <= 0.0 && convex {
                normalize(vec![vec![grown_ring(dedupe(&rings[0]))]])
            } else if r <= 0.0 {
                let sh: Vec<Vec<IP>> = rings
                    .iter()
                    .map(|r| dedupe(r).into_iter().map(ip).collect())
                    .collect();
                normalize(vec![sh])
            } else if convex {
                vec![vec![grown_ring(convex_round(
                    &rings[0],
                    r,
                    tol,
                    circumscribe,
                ))]]
            } else {
                let sh: Vec<Vec<IP>> = rings
                    .iter()
                    .map(|r| dedupe(r).into_iter().map(ip).collect())
                    .collect();
                // round joins put vertices on the arc (chords inside it): for
                // obstacles grow by the chord tolerance too so the polygon
                // contains the true offset
                let t = if circumscribe {
                    tol.clamp(GRID, UM)
                } else {
                    tol
                };
                let rr = r.ceil() as Coord;
                if circumscribe {
                    let norm = normalize(vec![sh]);
                    let src = drop_micro(&norm, MICRO);
                    let grown = offset(
                        &src,
                        rr + offset_extra(rr, t) + MICRO as Coord * GRID,
                        Join::Round(t),
                    );
                    // collapsed parts (zero-area rings, spikes, bridges) are
                    // dropped by the overlay but are part of the polygon for
                    // the clearance distance: grow them as segments
                    let stray = stray_edges(rings, &norm);
                    if stray.is_empty() {
                        grown
                    } else {
                        let mut all = vec![grown];
                        for (a, b) in stray {
                            all.push(vec![vec![grown_ring(convex_round(&[a, b], r, tol, true))]]);
                        }
                        union_all(all.iter())
                    }
                } else {
                    offset(&normalize(vec![sh]), rr, Join::Round(t))
                }
            }
        }
    }
}

/// Edges of the polygon `rings` (model units) that the overlay's area `norm`
/// of them does not cover: an edge counts as covered when both end points
/// and its midpoint lie inside `norm` (even-odd) or within 2 grid units of
/// its boundary. Run 23 (`tests/degenerate.rs`): a flat region (collinear
/// vertices) had no obstacle in the pour while the clearance check measured
/// distance 0 to the copper over it. Cost O(edges × norm edges) and only
/// paid in full when the polygon's bbox is not covered trivially.
pub fn stray_edges(rings: &[Vec<Pt>], norm: &Shapes) -> Vec<(Pt, Pt)> {
    edges_off(rings, norm, true)
}

/// Edges of the contour `rings` (model units) that do not lie on the
/// boundary of the overlay's area `norm` of them (within 2 grid units at both
/// end points and the midpoint): the zero-width slits and spikes of a board
/// outline, which the overlay drops while the board-edge check measures to
/// them (run 24, `tests/plane_props.rs` degenerate boards). Unlike
/// [`stray_edges`] an edge inside the area is not covered.
pub fn slit_edges(rings: &[Vec<Pt>], norm: &Shapes) -> Vec<(Pt, Pt)> {
    edges_off(rings, norm, false)
}

/// `ring` with its zero-width spikes and slits removed (a run traced out and
/// back along the same line, e.g. an outline slit drawn as a double line):
/// the area's boundary as one ring, vertices kept exactly. RefEDA probe P3
/// (outline half, run 59) ignores such slits; the board-edge check measures
/// to this ring when [`crate::model::OUTLINE_SLITS`] is `false`.
pub fn drop_ring_spikes(ring: &[Pt]) -> Vec<Pt> {
    let mut r = dedupe(ring);
    if r.first() == r.last() && r.len() > 1 {
        r.pop();
    }
    // exact: a vertex b whose edges a→b, b→c are collinear and opposed is
    // the tip of a zero-width spike (or slit) – drop it; repeat until stable
    let mut changed = true;
    while changed && r.len() >= 3 {
        changed = false;
        let mut i = 0;
        while i < r.len() && r.len() >= 3 {
            let n = r.len();
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let (ux, uy, vx, vy) = (
                (b.x - a.x) as i128,
                (b.y - a.y) as i128,
                (c.x - b.x) as i128,
                (c.y - b.y) as i128,
            );
            let back = ux * vy - uy * vx == 0 && ux * vx + uy * vy < 0;
            if back || a == b {
                r.remove(i);
                changed = true;
                // a == c now meet: the dedupe step below removes one
                if r.len() >= 2 {
                    let n = r.len();
                    let j = if i == 0 { n - 1 } else { i - 1 };
                    if r[j] == r[i % n] {
                        r.remove(i % n);
                    }
                }
                i = i.saturating_sub(1);
            } else {
                i += 1;
            }
        }
    }
    r
}

/// True when the closed ring `ring` (model units) encloses no area: fewer
/// than 3 distinct vertices, all collinear, or parts that cancel out in the
/// overlay (e.g. a ring traced forth and back). RefEDA probes P3 / P4
/// (run 45): such a region or board cut-out contributes nothing to a pour.
/// Cost: one exact shoelace sum; the overlay only runs when that is 0.
pub fn ring_is_flat(ring: &[Pt]) -> bool {
    let held = |v: Coord| v.clamp(-NO_PLACE, NO_PLACE);
    let ring: Vec<Pt> = ring.iter().map(|p| Pt::new(held(p.x), held(p.y))).collect();
    let r = dedupe(&ring);
    if r.len() < 3 {
        return true;
    }
    let n = r.len();
    let mut acc: i128 = 0;
    for i in 0..n {
        let (p, q) = (r[i], r[(i + 1) % n]);
        acc += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
    }
    if acc != 0 {
        return false;
    }
    let d = match place_of([BBox::of_points(&r)]) {
        Place::InRange => Pt::ORIGIN,
        Place::Move(d) => d,
        // too large for the overlay: flat when every point lies on one line
        Place::TooLarge => {
            let far = r
                .iter()
                .max_by_key(|p| (p.x - r[0].x).abs() + (p.y - r[0].y).abs());
            let along = far.map_or(Pt::ORIGIN, |p| *p - r[0]);
            return r
                .iter()
                .all(|p| tr_model::units::cross(along, *p - r[0]) == 0);
        }
    };
    let near = |p: &Pt| ip(Pt::new(p.x + d.x, p.y + d.y));
    let norm = normalize(vec![vec![r.iter().map(near).collect()]]);
    norm.iter().flatten().all(|c| c.len() < 3) || area(&norm) == 0.0
}

/// Board contour (outline or cut-out) parts the overlay loses, as capsules of
/// half width `hw` (circumscribed, chord tolerance `tol`): slits / spikes of
/// the outline (`outline`) or the zero-area parts of a cut-out (flat or
/// collinear rings, repeated vertices). Empty for ordinary contours (the
/// usual case costs one point test per vertex and edge midpoint) and for a
/// cut-out that encloses no area at all ([`ring_is_flat`]; RefEDA probe P3,
/// run 45: a zero-area cut-out leaves the pour whole, no slit). The
/// outline's slits stay (that half of P3 is not probed).
pub fn lost_contour_edges(ring: &[Pt], outline: bool, hw: Coord, tol: Coord) -> Vec<Shapes> {
    if !outline && ring_is_flat(ring) {
        return Vec::new();
    }
    let norm = normalize(vec![vec![ring.iter().map(|p| ip(*p)).collect()]]);
    let rings = [ring.to_vec()];
    let e = if outline {
        slit_edges(&rings, &norm)
    } else {
        stray_edges(&rings, &norm)
    };
    e.into_iter()
        .map(|(a, b)| {
            to_polys(
                &Shape::Capsule {
                    a,
                    b,
                    hw: hw.max(1),
                },
                tol,
                true,
            )
        })
        .collect()
}

fn edges_off(rings: &[Vec<Pt>], norm: &Shapes, interior_covers: bool) -> Vec<(Pt, Pt)> {
    let nrings: Vec<&Vec<IP>> = norm.iter().flatten().collect();
    let covered = |p: Pt| -> bool {
        let q = (p.x as f64 / GRID as f64, p.y as f64 / GRID as f64);
        let mut inside = false;
        for c in &nrings {
            let n = c.len();
            for i in 0..n {
                let (a, b) = (c[i], c[(i + 1) % n]);
                let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
                let (dx, dy) = (bx - ax, by - ay);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 {
                    (((q.0 - ax) * dx + (q.1 - ay) * dy) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (ex, ey) = (ax + t * dx - q.0, ay + t * dy - q.1);
                if ex * ex + ey * ey <= 4.0 {
                    return true;
                }
                if interior_covers && (ay > q.1) != (by > q.1) && q.0 < ax + (q.1 - ay) * dx / dy {
                    inside = !inside;
                }
            }
        }
        inside
    };
    let mut out = Vec::new();
    for ring in rings {
        let ring = dedupe(ring);
        let n = ring.len();
        if n == 0 {
            continue;
        }
        if n == 1 {
            if !covered(ring[0]) {
                out.push((ring[0], ring[0]));
            }
            continue;
        }
        let ok: Vec<bool> = ring.iter().map(|&p| covered(p)).collect();
        for i in 0..n {
            let j = (i + 1) % n;
            if n == 2 && i == 1 {
                break;
            }
            let (a, b) = (ring[i], ring[j]);
            let m = Pt::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2);
            if !(ok[i] && ok[j] && covered(m)) {
                out.push((a, b));
            }
        }
    }
    out
}

/// Drop near-degenerate vertices from rings: runs of vertices that all lie
/// within `eps` grid units of the segment joining the kept vertices around
/// them are removed (the 1 nm jogs where tile pieces meet on a seam, and the
/// near-collinear split points tile clipping leaves on the seam lines).
/// Greedy chain simplification checked against the ORIGINAL vertices, so the
/// boundary moves by at most `eps` (every old vertex is within `eps` of the
/// new ring; new vertices are old ones). Rings keep at least 4 vertices.
///
/// The overlay's offset connects the two offset edges of a (barely) concave
/// vertex through the vertex itself, and for an almost straight vertex that
/// loop survives as a zero-width needle reaching back to the source boundary
/// (an obstacle grown by 16 mil touched its copper at a seam vertex; found by
/// `tests/online_props.rs`), so obstacle offsets run on cleaned rings. Run
/// 14: the first version (one pass, never two adjacent vertices) kept the
/// second vertex of a jog pair – a straight edge crossing a seam with a 1 nm
/// jog left a 1 nm-off vertex, whose offset slit let a later pour put a
/// needle into the obstacle (found by `tests/online_props.rs`, seed 200).
pub fn drop_micro(s: &Shapes, eps: i64) -> Shapes {
    let e2 = (eps * eps) as f64;
    let p = |q: IP| Pt::new(q.x as Coord, q.y as Coord);
    let clean = |r: &Vec<IP>| -> Vec<IP> {
        let n = r.len();
        // run 62: triangles count too (was ≤ 4 / < 4) – a triangular hole
        // whose acute tip carried a back-turning 3–4 nm stair (5 vertices)
        // cleaned to 3 and was returned unchanged; the stair's bevel then
        // broke a strip core 0.3 mm away in the neck removal's miter
        // erosion (sweep seed 244 case 121)
        if n <= 3 {
            return r.clone();
        }
        // start at the vertex farthest from its neighbours' chord (a real
        // corner, never removed)
        let dev =
            |i: usize| crate::dist::pt_seg_dist2(p(r[i]), p(r[(i + n - 1) % n]), p(r[(i + 1) % n]));
        let start = (0..n)
            .max_by(|&a, &b| dev(a).total_cmp(&dev(b)).then(b.cmp(&a)))
            .unwrap_or(0);
        let at = |k: usize| r[(start + k) % n];
        let mut out: Vec<IP> = vec![at(0)];
        let mut a = 0usize;
        while a < n {
            // extend the run a → c as long as every vertex strictly between
            // lies within eps of segment a–c
            let mut c = a + 1;
            while c < n {
                let nc = c + 1;
                let (pa, pc) = (p(at(a)), p(at(nc % n)));
                if (a + 1..nc).all(|k| crate::dist::pt_seg_dist2(p(at(k)), pa, pc) <= e2) {
                    c = nc;
                } else {
                    break;
                }
            }
            if c >= n {
                break;
            }
            out.push(at(c));
            a = c;
        }
        if out.len() < 3 {
            return r.clone();
        }
        out
    };
    s.iter().map(|sh| sh.iter().map(clean).collect()).collect()
}

/// Obstacle offset of an already polygonized area (see the non-convex branch
/// of [`inflated`] with `circumscribe = true`): grown by `d` + slack +
/// [`offset_extra`] with round joins, so it contains the true
/// offset: every boundary point is at least `d` from `s`.
pub fn inflated_area(s: &Shapes, d: Coord, tol: Coord) -> Shapes {
    if d <= 0 {
        return s.clone();
    }
    let t = tol.clamp(GRID, UM);
    offset(
        &drop_micro(s, MICRO),
        d + OBSTACLE_SLACK + MICRO as Coord * GRID + offset_extra(d, t),
        Join::Round(t),
    )
}

/// Micro-step tolerance of obstacle offsets ([`drop_micro`]), grid units.
pub const MICRO: i64 = 3;

/// Re-run the overlay on a single subject to fix orientation / self-overlap (even-odd).
pub fn normalize(s: Shapes) -> Shapes {
    Overlay::<i32>::from_subj(&s).overlay(OverlayRule::Subject, FillRule::EvenOdd)
}

pub fn union_all<'a>(items: impl Iterator<Item = &'a Shapes>) -> Shapes {
    let mut ov = Overlay::new(1024);
    for s in items {
        for shape in s {
            ov.add_source(shape, i_overlay::core::overlay::ShapeType::Subject);
        }
    }
    ov.overlay(OverlayRule::Subject, FillRule::NonZero)
}

/// Cut `s` along a square grid of pitch `pitch` (model units, lines at
/// multiples of the pitch): one shape per (piece of a) grid cell, in one
/// overlay pass. The pieces abut exactly along the grid lines; their union
/// is `s`.
pub fn grid_slice(s: &Shapes, pitch: Coord) -> Shapes {
    use i_overlay::string::slice::IntSlice;
    if s.is_empty() {
        return Vec::new();
    }
    let bb = shape_bboxes(s)
        .into_iter()
        .reduce(|a, b| a.union(b))
        .unwrap();
    let p = to_grid(pitch).max(1);
    let (x0, x1) = (
        to_grid(bb.min.x).div_euclid(p) + 1,
        to_grid(bb.max.x).div_euclid(p),
    );
    let (y0, y1) = (
        to_grid(bb.min.y).div_euclid(p) + 1,
        to_grid(bb.max.y).div_euclid(p),
    );
    let (lo_x, hi_x) = (to_grid(bb.min.x) - 1, to_grid(bb.max.x) + 1);
    let (lo_y, hi_y) = (to_grid(bb.min.y) - 1, to_grid(bb.max.y) + 1);
    let mut lines: Vec<[IP; 2]> = Vec::new();
    for k in x0..=x1 {
        let x = (k * p) as i32;
        lines.push([IntPoint::new(x, lo_y as i32), IntPoint::new(x, hi_y as i32)]);
    }
    for k in y0..=y1 {
        let y = (k * p) as i32;
        lines.push([IntPoint::new(lo_x as i32, y), IntPoint::new(hi_x as i32, y)]);
    }
    if lines.is_empty() {
        return s.clone();
    }
    s.slice_by_lines(&lines, FillRule::NonZero)
}

pub fn union(a: &Shapes, b: &Shapes) -> Shapes {
    Overlay::from_subj_and_clip(a, b).overlay(OverlayRule::Union, FillRule::NonZero)
}

pub fn difference(a: &Shapes, b: &Shapes) -> Shapes {
    Overlay::from_subj_and_clip(a, b).overlay(OverlayRule::Difference, FillRule::NonZero)
}

/// [`intersection`] with a constant snap radius (i_overlay's `ABSOLUTE`
/// precision): the default solver grows its snap radius with every split
/// pass, and the pass count depends on the whole input, so a vertex can move
/// by tens of nm because of geometry far away. With a constant radius the
/// result near a point only depends on the input near it – a window clipped
/// from a large fill equals the same window clipped from any other
/// decomposition of the same copper (DESIGN.md §6f).
pub fn intersection_local(a: &Shapes, b: &Shapes) -> Shapes {
    use i_overlay::core::overlay::IntOverlayOptions;
    use i_overlay::core::solver::{Precision, Solver};
    let solver = Solver {
        precision: Precision::ABSOLUTE,
        ..Solver::AUTO
    };
    Overlay::from_subj_and_clip_custom(a, b, IntOverlayOptions::default(), solver)
        .overlay(OverlayRule::Intersect, FillRule::NonZero)
}

/// A shape (outer ring + holes) with only the holes whose bbox meets `bb`
/// – inside `bb` the same point set (a hole away from `bb` has no point in
/// it); `None` when the outer ring's bbox misses `bb` (no point inside).
pub fn rings_near(shape: &[Vec<IP>], bb: &BBox) -> Option<Vec<Vec<IP>>> {
    let bb = in_range(*bb);
    let (lo, hi) = (ip(bb.min), ip(bb.max));
    // one grid unit of slack for the rounding in `ip`
    let meets = |r: &[IP]| {
        let Some(&r0) = r.first() else { return false };
        let (mut a, mut b) = (r0, r0);
        for p in r {
            a.x = a.x.min(p.x);
            a.y = a.y.min(p.y);
            b.x = b.x.max(p.x);
            b.y = b.y.max(p.y);
        }
        !(b.x < lo.x - 1 || a.x > hi.x + 1 || b.y < lo.y - 1 || a.y > hi.y + 1)
    };
    let outer = shape.first().filter(|r| meets(r))?;
    let mut out = vec![outer.clone()];
    out.extend(shape[1..].iter().filter(|r| meets(r)).cloned());
    Some(out)
}

/// Clip every ring of a shape to the box `bb` (model units; Sutherland–
/// Hodgman per ring, orientation kept). Rings left with fewer than 3
/// vertices are dropped; `None` when the outer ring is. Inside `bb` the
/// non-zero point set is unchanged: the clipped rings may run back and forth
/// along the box edges, but such zero-area runs cancel in the winding count.
/// New vertices lie on the box edges (the coordinate across the edge exact,
/// the one along it rounded), so overlays with operands strictly inside the
/// box see the same edges except the clipped edges' far ends.
pub fn clip_shape_to_box(shape: &[Vec<IP>], bb: &BBox) -> Option<Vec<Vec<IP>>> {
    let bb = in_range(*bb);
    let (lo, hi) = (ip(bb.min), ip(bb.max));
    let clip = |ring: &[IP]| -> Vec<IP> {
        let mut pts: Vec<IP> = ring.to_vec();
        // (axis 0 = x / 1 = y, keep >= v (true) or <= v (false))
        for (axis, v, ge) in [
            (0, lo.x, true),
            (0, hi.x, false),
            (1, lo.y, true),
            (1, hi.y, false),
        ] {
            if pts.is_empty() {
                break;
            }
            let co = |p: &IP| if axis == 0 { p.x } else { p.y };
            let inside = |p: &IP| if ge { co(p) >= v } else { co(p) <= v };
            let cut = |a: &IP, b: &IP| -> IP {
                let (ca, cb) = (co(a) as f64, co(b) as f64);
                let t = (v as f64 - ca) / (cb - ca);
                if axis == 0 {
                    IntPoint::new(v, (a.y as f64 + t * (b.y - a.y) as f64).round() as i32)
                } else {
                    IntPoint::new((a.x as f64 + t * (b.x - a.x) as f64).round() as i32, v)
                }
            };
            let mut out = Vec::with_capacity(pts.len() + 4);
            for i in 0..pts.len() {
                let (a, b) = (&pts[i], &pts[(i + 1) % pts.len()]);
                match (inside(a), inside(b)) {
                    (true, true) => out.push(*b),
                    (true, false) => out.push(cut(a, b)),
                    (false, true) => {
                        out.push(cut(a, b));
                        out.push(*b);
                    }
                    (false, false) => {}
                }
            }
            out.dedup();
            while out.len() > 1 && out.first() == out.last() {
                out.pop();
            }
            pts = out;
        }
        pts
    };
    let outer = clip(shape.first()?);
    if outer.len() < 3 {
        return None;
    }
    let mut out = vec![outer];
    out.extend(shape[1..].iter().map(|r| clip(r)).filter(|r| r.len() >= 3));
    Some(out)
}

pub fn intersection(a: &Shapes, b: &Shapes) -> Shapes {
    Overlay::from_subj_and_clip(a, b).overlay(OverlayRule::Intersect, FillRule::NonZero)
}

/// `((a ∪ add) \ sub) ∩ clip` in ONE overlay (DESIGN §6z, run 46) – the
/// tail of `pour::remove_necks`, which took three overlays before.
///
/// Subject = `a` and `add` side by side, clip = `clip` and `sub` with every
/// ring reversed; fill rule `Positive` (winding > 0 per operand). In the
/// subject, overlapping CCW rings sum to ≥ 1 (the union) and holes of `a`
/// cancel their outer ring. In the clip, a reversed `sub` ring lowers the
/// winding by one: 0 inside `clip ∩ sub`, −1 outside `clip` – neither filled,
/// so `sub` may stick out of `clip` and overlap itself. Requires the i_overlay
/// orientation convention (outer CCW, holes CW) on every input, which overlay
/// output and `corner_patches`' CCW rings have; `tests/neck_fuse.rs` compares
/// it with the three-step form.
pub fn union_minus_within(a: &Shapes, add: &Shapes, sub: &Shapes, clip: &Shapes) -> Shapes {
    if a.is_empty() && add.is_empty() {
        return Vec::new();
    }
    // `add` / `sub` are small: make their winding 0 / 1 first (a twisted
    // quad would have a −1 lobe that `Positive` drops and NonZero keeps)
    let nz = |s: &Shapes| {
        if s.is_empty() {
            Vec::new()
        } else {
            Overlay::<i32>::from_subj(s).overlay(OverlayRule::Subject, FillRule::NonZero)
        }
    };
    let (add, sub) = (nz(add), nz(sub));
    let subj: Shapes = a.iter().chain(add.iter()).cloned().collect();
    let mut cl: Shapes = clip.clone();
    cl.extend(sub.iter().map(|sh| {
        sh.iter()
            .map(|r| {
                let mut r = r.clone();
                r.reverse();
                r
            })
            .collect::<Vec<_>>()
    }));
    Overlay::from_subj_and_clip(&subj, &cl).overlay(OverlayRule::Intersect, FillRule::Positive)
}

/// Symmetric difference (where exactly one of `a`, `b` has area).
pub fn xor(a: &Shapes, b: &Shapes) -> Shapes {
    Overlay::from_subj_and_clip(a, b).overlay(OverlayRule::Xor, FillRule::NonZero)
}

/// Bbox (model units) of every shape's outer ring.
pub fn shape_bboxes(s: &Shapes) -> Vec<BBox> {
    s.iter()
        .filter(|sh| !sh.is_empty() && !sh[0].is_empty())
        .map(|sh| BBox::of_points(&sh[0].iter().map(|p| pt(*p)).collect::<Vec<_>>()))
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub enum Join {
    /// Round join; chord tolerance in model units.
    Round(Coord),
    /// Miter join with the given minimum angle (radians) below which it bevels.
    Miter(f64),
    Bevel,
}

/// Box around all of `s` (model units); a point at zero when it has none.
fn shapes_bbox(s: &Shapes) -> BBox {
    let mut points = s.iter().flatten().flatten();
    let Some(&first) = points.next() else {
        return BBox::of_points(&[Pt::new(0, 0)]);
    };
    let (lo, hi) = points.fold((first, first), |(lo, hi), p| {
        (
            IP::new(lo.x.min(p.x), lo.y.min(p.y)),
            IP::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    });
    BBox {
        min: pt(lo),
        max: pt(hi),
    }
}

/// Inflate (d > 0) or deflate (d < 0) shapes. What would leave the coordinate range is cut off.
pub fn offset(s: &Shapes, d: Coord, join: Join) -> Shapes {
    if s.is_empty() {
        return Vec::new();
    }
    let bb = shapes_bbox(s);
    let (w, h) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
    if d < 0 && -2 * d > w.min(h) + 4 * GRID {
        return Vec::new(); // no disc of that radius fits
    }
    let far = [bb.min.x, bb.min.y, bb.max.x, bb.max.y];
    if far.into_iter().any(|v| v.abs() + d.abs() > LIM * GRID) {
        // the overlay's own offset would leave the coordinate range
        let t = match join {
            Join::Round(tol) => tol,
            Join::Miter(_) | Join::Bevel => UM,
        };
        return if d < 0 {
            ngon_erode(s, -d, t)
        } else {
            ngon_dilate(s, d, t)
        };
    }
    let d32 = to_grid(d) as i32;
    let join = match join {
        Join::Bevel => IntLineJoin::Bevel,
        Join::Miter(a) => {
            IntLineJoin::Miter(Angle::from_radians(a).unwrap_or(Angle::from_bits(1 << 26)))
        }
        Join::Round(tol) => {
            let r = d.unsigned_abs() as f64;
            let ang = if r <= tol as f64 {
                0.5
            } else {
                2.0 * (1.0 - tol as f64 / r).acos()
            };
            IntLineJoin::Round(ArcOptions {
                max_step: Angle::from_radians(ang.clamp(0.01, 0.78)).unwrap(),
                rotation_precision: 32,
            })
        }
    };
    let style = IntOutlineStyle::new(d32).line_join(join);
    s.outline(&style).unwrap_or_default()
}

/// Hasher for the vertex-keyed lookup sets / maps of the pour (run 76: the
/// std SipHash of `(i32, i32)` keys was ~1 % of a corpus-settings pour). A
/// multiply-rotate mix (the "Fx" scheme), deterministic; only for maps that
/// are looked up, never iterated in an order that matters.
#[derive(Default, Clone, Copy)]
pub struct VertexHasher(u64);

impl std::hash::Hasher for VertexHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.write_u64(v as u32 as u64);
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// `BuildHasher` of [`VertexHasher`].
pub type VertexHash = std::hash::BuildHasherDefault<VertexHasher>;
/// Vertex set with [`VertexHasher`].
pub type VertexSet = std::collections::HashSet<(i32, i32), VertexHash>;
/// Vertex map with [`VertexHasher`].
pub type VertexMap<V> = std::collections::HashMap<(i32, i32), V, VertexHash>;

/// Mean width below which [`drop_slit_holes`] removes a hole (20 nm).
pub const SLIT_WIDTH: Coord = 20 * NM;

/// Remove slit holes: holes whose mean width `2 · area / perimeter` is
/// below `w` (model units). The overlay's outline offset can leave a
/// zero-width loop as a hole where two nearly collinear edges meet (found by
/// the neck check: a 50 µm × 10 nm needle hole after the pour's min-width
/// regrowth next to a rotated pad's clearance arc, `online_props` seed 400).
/// Such a hole is no gap in the copper; real holes are orders wider.
pub fn drop_slit_holes(s: Shapes, w: Coord) -> Shapes {
    let wg = w as f64 / GRID as f64;
    s.into_iter()
        .map(|shape| {
            let mut it = shape.into_iter();
            let mut out: Vec<Vec<IP>> = it.next().into_iter().collect();
            out.extend(it.filter(|c| {
                let a2 = (ring_area2(c) as f64).abs();
                let per: f64 = (0..c.len())
                    .map(|i| {
                        let (p, q) = (c[i], c[(i + 1) % c.len()]);
                        ((q.x as f64 - p.x as f64).powi(2) + (q.y as f64 - p.y as f64).powi(2))
                            .sqrt()
                    })
                    .sum();
                per > 0.0 && a2 / per >= wg
            }));
            out
        })
        .collect()
}

/// Canonical vertex order: every ring starts at its lowest-left vertex, holes
/// sorted, shapes sorted (the overlay may start a ring anywhere, depending on
/// its input order) – same copper, same `Shapes`.
pub fn canonical(s: Shapes) -> Shapes {
    let key = |r: &Vec<IP>| r.first().map(|p| (p.x, p.y));
    let mut out: Shapes = s
        .into_iter()
        .map(|shape| {
            let mut rings: Vec<Vec<IP>> = shape
                .into_iter()
                .map(|mut r| {
                    if let Some(k) = (0..r.len()).min_by_key(|&i| (r[i].x, r[i].y)) {
                        r.rotate_left(k);
                    }
                    r
                })
                .collect();
            if rings.len() > 2 {
                rings[1..].sort_by_key(key);
            }
            rings
        })
        .collect();
    out.sort_by_key(|sh| sh.first().and_then(key));
    out
}

/// Drop the vertices lying within `eps` (model units) of the straight line
/// through their two neighbours, between them – the extra vertices a grid cut
/// leaves on an edge after the cells are united again (rounded to the grid, so
/// up to ~0.7 grid units off the line). One pass against the original
/// neighbours (no drift along gentle curves); a run of adjacent candidates is
/// dropped only when all of it lies within `eps` of the segment that replaces
/// it (start-independent: runs are maximal). Makes a window cut from cells
/// and the uncut fill share their vertices (DESIGN.md §6f).
pub fn drop_collinear(s: Shapes, eps: Coord) -> Shapes {
    let e = (eps as f64 / GRID as f64).max(0.0);
    let off = |a: IP, b: IP, c: IP| -> bool {
        let (ux, uy) = (c.x as f64 - a.x as f64, c.y as f64 - a.y as f64);
        let (vx, vy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
        let l2 = ux * ux + uy * uy;
        if l2 == 0.0 {
            return false;
        }
        let t = (ux * vx + uy * vy) / l2;
        t > 0.0 && t < 1.0 && (ux * vy - uy * vx).abs() / l2.sqrt() <= e
    };
    let thin = |c: Vec<IP>| -> Vec<IP> {
        let n = c.len();
        if n <= 3 {
            return c;
        }
        let mut keep: Vec<bool> = (0..n)
            .map(|i| !off(c[(i + n - 1) % n], c[i], c[(i + 1) % n]))
            .collect();
        // a run of adjacent candidates goes only if every vertex of it lies
        // within `eps` of the segment between the kept vertices around it –
        // two vertices 1 nm apart at a corner each sit on the line of their
        // neighbours but dropping both cuts the corner off (run 46: a
        // flat-cut pour tip lost 0.2 mm², a false neck site)
        if let Some(k0) = (0..n).find(|&i| keep[i]) {
            let mut i = 1;
            while i <= n {
                let a = (k0 + i) % n;
                if keep[a] {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while !keep[(k0 + j) % n] {
                    j += 1;
                }
                // run (k0+i .. k0+j-1), kept ends k0+i-1 and k0+j
                if j - i >= 2 {
                    let (pa, pb) = (c[(k0 + i - 1) % n], c[(k0 + j) % n]);
                    if !(i..j).all(|m| off(pa, c[(k0 + m) % n], pb)) {
                        for m in i..j {
                            keep[(k0 + m) % n] = true;
                        }
                    }
                }
                i = j + 1;
            }
        } else {
            return c;
        }
        let out: Vec<IP> = (0..n).filter(|&i| keep[i]).map(|i| c[i]).collect();
        if out.len() < 3 {
            c
        } else {
            out
        }
    };
    s.into_iter()
        .map(|shape| shape.into_iter().map(thin).collect::<Vec<_>>())
        .collect()
}

/// Remove needle spikes: a vertex `b` between `a` and `d` where the
/// boundary turns back (`(b − a)·(d − b) < 0`) and `d` lies within `w` of the
/// line `a b` (or `a` within `w` of `d b`) – a zero-width excursion. The
/// overlay's outline offset can leave one at a regrown corner (a 127 µm × 1 nm
/// spike on a hatched pour, `online_props` seed 5); it carries no copper but
/// a later offset (the neck check's re-opening) cuts a notch around it.
/// Rings left with < 3 vertices are dropped (an outer with its shape).
pub fn drop_spikes(s: Shapes, w: Coord) -> Shapes {
    let wg = (w / GRID).max(1) as f64;
    let spike = |a: IP, b: IP, d: IP| -> bool {
        let (ux, uy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
        let (vx, vy) = (d.x as f64 - b.x as f64, d.y as f64 - b.y as f64);
        if ux * vx + uy * vy >= 0.0 {
            return false;
        }
        let cr = (ux * vy - uy * vx).abs();
        let (lu, lv) = ((ux * ux + uy * uy).sqrt(), (vx * vx + vy * vy).sqrt());
        lu > 0.0 && lv > 0.0 && cr / lu.max(lv) <= wg
    };
    let clean = |c: Vec<IP>| -> Vec<IP> {
        let mut v = c;
        loop {
            let n = v.len();
            if n < 3 {
                return v;
            }
            let Some(i) = (0..n).find(|&i| spike(v[(i + n - 1) % n], v[i], v[(i + 1) % n])) else {
                return v;
            };
            v.remove(i);
            // a spike's base may now repeat a vertex: drop exact duplicates
            let n = v.len();
            if n > 1 {
                let j = if i < n { i } else { 0 };
                if v[j] == v[(j + n - 1) % n] {
                    v.remove(j);
                }
            }
        }
    };
    s.into_iter()
        .filter_map(|shape| {
            let mut it = shape.into_iter();
            let outer = clean(it.next()?);
            if outer.len() < 3 {
                return None;
            }
            let mut out = vec![outer];
            out.extend(it.map(clean).filter(|c| c.len() >= 3));
            Some(out)
        })
        .collect()
}

/// Signed area sum (outer CCW positive, holes negative) in model units².
pub fn area(s: &Shapes) -> f64 {
    let mut a = 0.0;
    for shape in s {
        for c in shape {
            let n = c.len();
            let mut acc: i128 = 0;
            for i in 0..n {
                let (p, q) = (c[i], c[(i + 1) % n]);
                acc += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
            }
            a += acc as f64 / 2.0;
        }
    }
    a * (GRID as f64) * (GRID as f64)
}

fn ring_area2(c: &[IP]) -> i128 {
    let n = c.len();
    let mut acc: i128 = 0;
    for i in 0..n {
        let (p, q) = (c[i], c[(i + 1) % n]);
        acc += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
    }
    acc
}

/// Some shape has a vertex repeated across or within its rings (the fast-path
/// test of [`split_pinched`]).
pub fn has_pinch(s: &Shapes) -> bool {
    let mut seen = VertexSet::default();
    s.iter().any(|shape| {
        seen.clear();
        shape.iter().flatten().any(|p| !seen.insert((p.x, p.y)))
    })
}

/// Split shapes at pinch points: regions of one overlay shape that meet only
/// in a vertex (zero-width contact – e.g. a pocket enclosed by two holes that
/// touch at two corners, or two lobes touching at a corner) become separate
/// shapes. Copper connectivity needs positive width, so island removal and
/// "one object per connected piece" work on the split form.
///
/// Shapes without a repeated vertex are returned unchanged (fast path). A
/// pinched shape's boundary is re-traced with interior on the left, taking at
/// every vertex the first outgoing edge clockwise from the reversed incoming
/// edge (exact integer angle order); positive cycles are outers, negative ones
/// holes, each assigned to the smallest outer containing it. If the boundary
/// is degenerate (rays not alternating in / out, overlapping edges) or the
/// re-traced area differs, the shape is kept as it was.
pub fn split_pinched(s: Shapes) -> Shapes {
    let mut out = Shapes::with_capacity(s.len());
    for shape in s {
        let mut seen: VertexMap<u32> = VertexMap::default();
        let mut pinched = false;
        for c in &shape {
            for p in c {
                let e = seen.entry((p.x, p.y)).or_insert(0);
                *e += 1;
                pinched |= *e > 1;
            }
        }
        if !pinched {
            out.push(shape);
            continue;
        }
        match retrace(&shape) {
            Some(parts) => out.extend(parts),
            None => out.push(shape),
        }
    }
    out
}

fn retrace(shape: &[Vec<IP>]) -> Option<Shapes> {
    // directed edges (interior on the left), zero-length ones dropped
    let mut edges: Vec<(IP, IP)> = Vec::new();
    for c in shape {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            if a != b {
                edges.push((a, b));
            }
        }
    }
    let mut outgoing: VertexMap<Vec<usize>> = VertexMap::default();
    for (k, e) in edges.iter().enumerate() {
        outgoing.entry((e.0.x, e.0.y)).or_default().push(k);
    }
    let dir = |k: usize| -> (i64, i64) {
        let (a, b) = edges[k];
        (b.x as i64 - a.x as i64, b.y as i64 - a.y as i64)
    };
    let cross =
        |u: (i64, i64), v: (i64, i64)| u.0 as i128 * v.1 as i128 - u.1 as i128 * v.0 as i128;
    let dot = |u: (i64, i64), v: (i64, i64)| u.0 as i128 * v.0 as i128 + u.1 as i128 * v.1 as i128;
    // successor of every edge: at its end vertex, the outgoing edge with the
    // largest counter-clockwise angle from the reversed incoming direction
    // (= first clockwise)
    let mut next = vec![usize::MAX; edges.len()];
    let mut taken = vec![false; edges.len()];
    for k in 0..edges.len() {
        let v = edges[k].1;
        let outs = outgoing.get(&(v.x, v.y))?;
        let (dx, dy) = dir(k);
        let r = (-dx, -dy);
        // ccw angle key from r: (half, direction) – half 0 = [0, π), 1 = [π, 2π)
        let half = |o: (i64, i64)| -> Option<u8> {
            let c = cross(r, o);
            if c == 0 && dot(r, o) > 0 {
                None // U-turn onto the incoming edge: degenerate
            } else if c > 0 || (c == 0 && dot(r, o) > 0) {
                Some(0)
            } else {
                Some(1)
            }
        };
        let mut best: Option<(usize, u8)> = None;
        for &o in outs {
            let d = dir(o);
            let h = half(d)?;
            best = match best {
                None => Some((o, h)),
                Some((b, hb)) => {
                    let db = dir(b);
                    let c = cross(db, d);
                    if h == hb && c == 0 {
                        return None; // two outgoing edges in one direction
                    }
                    // larger ccw angle wins
                    if h > hb || (h == hb && c > 0) {
                        Some((o, h))
                    } else {
                        Some((b, hb))
                    }
                }
            };
        }
        let (b, _) = best?;
        if taken[b] {
            return None; // not a bijection: rays do not alternate
        }
        taken[b] = true;
        next[k] = b;
    }
    // cycles
    let mut used = vec![false; edges.len()];
    let mut cycles: Vec<Vec<IP>> = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        let mut c = Vec::new();
        let mut k = s;
        while !used[k] {
            used[k] = true;
            c.push(edges[k].0);
            k = next[k];
        }
        if k != s {
            return None;
        }
        cycles.push(c);
    }
    let total: i128 = shape.iter().map(|c| ring_area2(c)).sum();
    let areas: Vec<i128> = cycles.iter().map(|c| ring_area2(c)).collect();
    if areas.iter().sum::<i128>() != total {
        return None;
    }
    let outers: Vec<usize> = (0..cycles.len()).filter(|&i| areas[i] > 0).collect();
    if outers.is_empty() {
        return None;
    }
    let mut parts: Vec<Vec<Vec<IP>>> = outers.iter().map(|&i| vec![cycles[i].clone()]).collect();
    for (i, c) in cycles.iter().enumerate() {
        if areas[i] >= 0 {
            continue;
        }
        let k = if outers.len() == 1 {
            0
        } else {
            // a hole edge midpoint (doubled coordinates: exact) strictly inside
            // the smallest containing outer
            let (a, b) = (c[0], c[1 % c.len()]);
            let q = (a.x as i64 + b.x as i64, a.y as i64 + b.y as i64);
            let mut found: Option<usize> = None;
            for (j, &o) in outers.iter().enumerate() {
                if inside2(&cycles[o], q) && found.is_none_or(|f| areas[o] < areas[outers[f]]) {
                    found = Some(j);
                }
            }
            found?
        };
        parts[k].push(c.clone());
    }
    Some(parts)
}

/// `q` (doubled coordinates) strictly inside ring `c` (crossing number).
fn inside2(c: &[IP], q: (i64, i64)) -> bool {
    let n = c.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (c[i], c[(i + 1) % n]);
        let (ax, ay, bx, by) = (
            2 * a.x as i64,
            2 * a.y as i64,
            2 * b.x as i64,
            2 * b.y as i64,
        );
        if (ay > q.1) != (by > q.1) {
            let s = (bx - ax) as i128 * (q.1 - ay) as i128 - (q.0 - ax) as i128 * (by - ay) as i128;
            if (s > 0) == (by > ay) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Vertices (offsets from the origin) of the circumscribed regular N-gon
/// with apothem `rho`, N = [`ngon_count`](crate::shape::ngon_count)`(rho, tol)`
/// (a multiple of 8: centrally symmetric), vertex at 0°. Rounded outward to
/// the boolean grid (each vertex moves away from the centre), so the polygon
/// contains the disc of radius `rho`.
pub fn ngon(rho: Coord, tol: Coord) -> Vec<(i64, i64)> {
    let n = crate::shape::ngon_count(rho as f64, tol as f64);
    let big = rho as f64 / (std::f64::consts::PI / n as f64).cos();
    let g = GRID as f64;
    let away = |v: f64| {
        if v >= 0.0 {
            (v / g).ceil() as i64
        } else {
            (v / g).floor() as i64
        }
    };
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (away(big * a.cos()), away(big * a.sin()))
        })
        .collect()
}

/// Convex hull (CCW, no collinear points) of grid points.
fn hull(mut p: Vec<(i64, i64)>) -> Vec<Pt> {
    p.sort_unstable();
    p.dedup();
    if p.len() < 3 {
        return p
            .into_iter()
            .map(|(x, y)| Pt::new(x * GRID, y * GRID))
            .collect();
    }
    let cross = |o: (i64, i64), a: (i64, i64), b: (i64, i64)| {
        (a.0 - o.0) as i128 * (b.1 - o.1) as i128 - (a.1 - o.1) as i128 * (b.0 - o.0) as i128
    };
    let mut h: Vec<(i64, i64)> = Vec::with_capacity(p.len() + 1);
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &(i64, i64)>> = if pass == 0 {
            Box::new(p.iter())
        } else {
            Box::new(p.iter().rev())
        };
        for &q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h.into_iter()
        .map(|(x, y)| Pt::new(x * GRID, y * GRID))
        .collect()
}

/// The band `rings' boundary ⊕ K`, K = [`ngon`]`(rho, tol)`: union of the
/// Minkowski sums of every ring edge with the N-gon (each the convex hull of
/// the N-gon at both edge ends). Every point within `rho` of a ring edge
/// lies in the band.
pub fn ngon_band(rings: &[Vec<Pt>], rho: Coord, tol: Coord) -> Shapes {
    let k = ngon(rho, tol);
    let mut parts: Vec<Shapes> = Vec::new();
    for r in rings {
        let n = r.len();
        for i in 0..n {
            let (a, b) = (ip(r[i]), ip(r[(i + 1) % n]));
            if a == b && n > 1 {
                continue;
            }
            let mut pts = Vec::with_capacity(2 * k.len());
            for &(dx, dy) in &k {
                pts.push((a.x as i64 + dx, a.y as i64 + dy));
                pts.push((b.x as i64 + dx, b.y as i64 + dy));
            }
            parts.push(vec![vec![grown_ring(hull(pts))]]);
        }
    }
    union_all(parts.iter())
}

/// Area `s` grown by the N-gon (RefEDA's outline / round-obstacle offset as
/// found by main's corpus comparison, see [`crate::shape::ngon_count`]):
/// `s ∪ (∂s ⊕ K)`. Contains every point within `rho` − 2 grid units of `s`
/// (the union rounds intersection vertices to the grid; callers add
/// [`OBSTACLE_SLACK`]).
pub fn ngon_dilate(s: &Shapes, rho: Coord, tol: Coord) -> Shapes {
    if rho <= 0 {
        return s.clone();
    }
    let rings: Vec<Vec<Pt>> = s
        .iter()
        .flat_map(|sh| sh.iter().map(|r| r.iter().map(|p| pt(*p)).collect()))
        .collect();
    union(s, &ngon_band(&rings, rho, tol))
}

/// Area `s` shrunk by the N-gon: `s − (∂s ⊕ K)`. Every point left is at
/// least `rho` − 2 grid units from the complement of `s` (see [`ngon_dilate`]).
pub fn ngon_erode(s: &Shapes, rho: Coord, tol: Coord) -> Shapes {
    if rho <= 0 {
        return s.clone();
    }
    let rings: Vec<Vec<Pt>> = s
        .iter()
        .flat_map(|sh| sh.iter().map(|r| r.iter().map(|p| pt(*p)).collect()))
        .collect();
    difference(s, &ngon_band(&rings, rho, tol))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<IP> {
        vec![
            IP::new(x0, y0),
            IP::new(x1, y0),
            IP::new(x1, y1),
            IP::new(x0, y1),
        ]
    }
    fn rev(mut v: Vec<IP>) -> Vec<IP> {
        v.reverse();
        v
    }
    fn a2(s: &Shapes) -> i128 {
        s.iter().flatten().map(|c| ring_area2(c)).sum()
    }

    #[test]
    fn split_pinched_cases() {
        // not pinched: unchanged
        let plain = vec![vec![r(0, 0, 10, 10), rev(r(2, 2, 4, 4))]];
        assert_eq!(split_pinched(plain.clone()), plain);
        // figure eight: two squares meeting at (10, 10) in one contour
        let p = |x, y| IP::new(x, y);
        let eight = vec![vec![vec![
            p(0, 0),
            p(10, 0),
            p(10, 10),
            p(20, 10),
            p(20, 20),
            p(10, 20),
            p(10, 10),
            p(0, 10),
        ]]];
        let s = split_pinched(eight.clone());
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(a2(&s), a2(&eight));
        // pocket: a U-shaped hole and a rectangular hole touching at two
        // corners enclose a 2 × 4 pocket that is only point-connected
        let u = rev(vec![
            p(10, 10),
            p(16, 10),
            p(16, 12),
            p(14, 12),
            p(14, 16),
            p(16, 16),
            p(16, 18),
            p(10, 18),
        ]);
        let rect = rev(r(16, 12, 20, 16));
        let pocket = vec![vec![r(0, 0, 40, 40), u, rect]];
        let s = split_pinched(pocket.clone());
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(a2(&s), a2(&pocket));
        let small = s.iter().map(|sh| ring_area2(&sh[0])).min().unwrap();
        assert_eq!(small, 2 * 2 * 4, "pocket 2 × 4");
        // a hole touching the outer boundary at one vertex: still one piece
        let touch = vec![vec![r(0, 0, 10, 10), rev(vec![p(0, 5), p(4, 3), p(4, 7)])]];
        let s = split_pinched(touch.clone());
        assert_eq!(s.len(), 1);
        assert_eq!(a2(&s), a2(&touch));
    }

    #[test]
    fn circle_area_within_tolerance() {
        let s = Shape::Circle {
            c: Pt::new(0, 0),
            r: MM,
        };
        let inner = area(&to_polys(&s, 100 * NM, false));
        let outer = area(&to_polys(&s, 100 * NM, true));
        let truth = std::f64::consts::PI * (MM as f64).powi(2);
        assert!(inner < truth && outer > truth, "{inner} {truth} {outer}");
        assert!((outer - inner) / truth < 1e-3);
    }

    #[test]
    fn capsule_area() {
        let s = Shape::Capsule {
            a: Pt::new(0, 0),
            b: Pt::new(10 * MM, 0),
            hw: MM / 2,
        };
        let a = area(&to_polys(&s, 50 * NM, true));
        let truth = 10.0 * MM as f64 * MM as f64 + std::f64::consts::PI * (MM as f64 / 2.0).powi(2);
        assert!((a - truth).abs() / truth < 1e-3, "{a} {truth}");
    }

    #[test]
    fn arc_area() {
        let s = Shape::Arc {
            c: Pt::new(0, 0),
            radius: 5 * MM,
            start_deg: 0.0,
            sweep_deg: 180.0,
            hw: MM / 2,
        };
        let a = area(&to_polys(&s, 50 * NM, true));
        let pi = std::f64::consts::PI;
        let m = MM as f64;
        let truth = pi * (5.5f64.powi(2) - 4.5f64.powi(2)) * m * m / 2.0 + pi * 0.25 * m * m;
        assert!((a - truth).abs() / truth < 2e-3, "{a} {truth}");
        let neg = Shape::Arc {
            c: Pt::new(0, 0),
            radius: 5 * MM,
            start_deg: 180.0,
            sweep_deg: -180.0,
            hw: MM / 2,
        };
        assert!((area(&to_polys(&neg, 50 * NM, true)) - a).abs() / a < 1e-6);
    }

    #[test]
    fn booleans_basic() {
        let a = to_polys(
            &Shape::Rect {
                c: Pt::new(0, 0),
                hx: MM,
                hy: MM,
                rot_deg: 0.0,
                corner: Corner::Sharp,
            },
            100 * NM,
            false,
        );
        let b = to_polys(
            &Shape::Rect {
                c: Pt::new(MM, 0),
                hx: MM,
                hy: MM,
                rot_deg: 0.0,
                corner: Corner::Sharp,
            },
            100 * NM,
            false,
        );
        let m2 = (MM as f64).powi(2);
        assert_eq!(area(&union(&a, &b)), 6.0 * m2);
        assert_eq!(area(&intersection(&a, &b)), 2.0 * m2);
        assert_eq!(area(&difference(&a, &b)), 2.0 * m2);
    }

    #[test]
    fn offset_round_and_miter() {
        let sq = to_polys(
            &Shape::Rect {
                c: Pt::new(0, 0),
                hx: MM,
                hy: MM,
                rot_deg: 0.0,
                corner: Corner::Sharp,
            },
            100 * NM,
            false,
        );
        let m = MM as f64;
        let mit = area(&offset(&sq, MM / 2, Join::Miter(0.1)));
        assert!((mit - 9.0 * m * m).abs() < 1e-3 * m * m, "{mit}");
        let rnd = area(&offset(&sq, MM / 2, Join::Round(100 * NM)));
        let truth = 4.0 * m * m + 4.0 * 2.0 * m * 0.5 * m + std::f64::consts::PI * 0.25 * m * m;
        assert!((rnd - truth).abs() / truth < 2e-3, "{rnd} {truth}");
        let shrunk = area(&offset(&sq, -MM / 2, Join::Miter(0.1)));
        assert!((shrunk - m * m).abs() < 1e-3 * m * m, "{shrunk}");
    }

    #[test]
    fn inflated_rect_equals_round_rect() {
        let r = Shape::Rect {
            c: Pt::new(0, 0),
            hx: MM,
            hy: MM / 2,
            rot_deg: 30.0,
            corner: Corner::Sharp,
        };
        let a = area(&inflated(&r, 200 * UM, 50 * NM, true));
        let m = MM as f64;
        let truth =
            2.0 * m * m + 2.0 * (2.0 * m + m) * 0.2 * m + std::f64::consts::PI * 0.04 * m * m;
        assert!((a - truth).abs() / truth < 1e-3, "{a} {truth}");
    }
}
