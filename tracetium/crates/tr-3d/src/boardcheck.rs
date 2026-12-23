//! Validation of a [`BoardSpec`] before the board solid is written.
//!
//! The board solid is written directly as a B-rep (no kernel), so the
//! profile loops must form a valid face: a simple outline, inner loops
//! strictly inside it, pairwise disjoint and not nested. Board data comes
//! from files and edits (a drill outside the outline, two overlapping
//! holes, a zero-width slot, a NaN from a broken import); the mutation run of
//! run 10 found that such input produced zero-length DIRECTIONs and invalid
//! solids, or a panic on a NaN thickness. [`sanitize`] refuses an unusable
//! outline / thickness and drops inner loops that would break the solid,
//! with one warning each.
//!
//! Geometry tests use the profiles polygonised with a chord error below
//! `tol` (1 µm by default), and loops count as touching below `tol` – a
//! drill closer than 1 µm to another drill or to the edge is not
//! manufacturable either.

use crate::assembly::BoardSpec;
use crate::brep::{self, Profile, Seg};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Multiplicative hasher for the grid's integer cell keys (the default
/// SipHash dominated the board validation time).
#[derive(Default)]
struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type CellMap<V> = HashMap<(i64, i64), V, BuildHasherDefault<CellHasher>>;

/// Largest coordinate accepted (mm): 1 km.
pub const MAX_COORD: f64 = 1e6;
/// Touching distance and polygonisation chord error (mm).
pub const TOL: f64 = 1e-3;

type P = [f64; 2];

fn finite(p: P) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[0].abs() <= MAX_COORD && p[1].abs() <= MAX_COORD
}

/// Why a profile cannot be a loop of the board face.
fn profile_problem(p: &Profile) -> Option<String> {
    if p.is_empty() {
        return Some("empty profile".into());
    }
    for (i, s) in p.iter().enumerate() {
        let st = s.start();
        if !finite(st) {
            return Some(format!(
                "segment {i}: coordinate not finite or beyond {MAX_COORD} mm"
            ));
        }
        if let Seg::Arc { start, center, .. } = *s {
            if !finite(center) {
                return Some(format!("segment {i}: arc centre not finite"));
            }
            let en = p[(i + 1) % p.len()].start();
            let (r0, r1) = (
                (start[0] - center[0]).hypot(start[1] - center[1]),
                (en[0] - center[0]).hypot(en[1] - center[1]),
            );
            if r0 <= TOL {
                return Some(format!("segment {i}: arc radius {r0:e}"));
            }
            if (r0 - r1).abs() > TOL.max(r0 * 1e-6) {
                return Some(format!(
                    "segment {i}: arc end not on its circle (radii {r0} / {r1})"
                ));
            }
        }
    }
    let d = brep::dedup(p);
    let arcs = d.iter().filter(|s| matches!(s, Seg::Arc { .. })).count();
    if d.len() < 3 && !(d.len() == 2 && arcs > 0) && !(d.len() == 1 && arcs == 1) {
        return Some(format!("{} distinct segment(s)", d.len()));
    }
    let a = brep::signed_area(&d);
    if !a.is_finite() || a.abs() <= TOL * TOL {
        return Some(format!("area {a:e}"));
    }
    None
}

/// Points per arc so that the chord error stays below `TOL`.
fn per_arc(p: &Profile) -> usize {
    let mut n = 8;
    for (i, s) in p.iter().enumerate() {
        if let Seg::Arc { start, center, ccw } = *s {
            let en = p[(i + 1) % p.len()].start();
            let r = (start[0] - center[0]).hypot(start[1] - center[1]);
            let (_, sweep) = brep::arc_sweep(start, en, center, ccw);
            // chord error r (1 − cos(φ/2)) ≤ TOL
            let step = 2.0 * (1.0 - (TOL / r).min(1.0)).acos();
            if step > 0.0 {
                n = n.max(((sweep.abs() / step).ceil() as usize).min(4096));
            }
        }
    }
    n
}

struct Loop {
    pts: Vec<P>,
    lo: P,
    hi: P,
}

impl Loop {
    fn new(p: &Profile) -> Loop {
        let d = brep::dedup(p);
        let pts = brep::polygonize(&d, per_arc(&d));
        let lo = pts
            .iter()
            .fold([f64::MAX; 2], |m, q| [m[0].min(q[0]), m[1].min(q[1])]);
        let hi = pts
            .iter()
            .fold([f64::MIN; 2], |m, q| [m[0].max(q[0]), m[1].max(q[1])]);
        Loop { pts, lo, hi }
    }
    fn seg(&self, i: usize) -> (P, P) {
        (self.pts[i], self.pts[(i + 1) % self.pts.len()])
    }
    fn contains(&self, q: P) -> bool {
        let mut inside = false;
        let n = self.pts.len();
        for i in 0..n {
            let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
            if (a[1] > q[1]) != (b[1] > q[1])
                && q[0] < a[0] + (q[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
            {
                inside = !inside;
            }
        }
        inside
    }
}

fn dist_pt_seg(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn cross(o: P, a: P, b: P) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Segments crossing properly, or collinear and overlapping by more than
/// `TOL`. Touching at a point is allowed (a cut-out meeting the board edge
/// or two tangent drills give a valid solid; the mesher repairs the loops).
fn seg_conflict(a: P, b: P, c: P, d: P) -> bool {
    let (d1, d2, d3, d4) = (
        cross(c, d, a),
        cross(c, d, b),
        cross(a, b, c),
        cross(a, b, d),
    );
    let (lab, lcd) = (
        (b[0] - a[0]).hypot(b[1] - a[1]),
        (d[0] - c[0]).hypot(d[1] - c[1]),
    );
    let eps = 1e-12 * (lab * lcd).max(1e-300);
    if ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
    {
        return true;
    }
    // collinear overlap: both of c, d on the line of ab within TOL, and the
    // projections overlap by more than TOL
    if lab > 0.0 && dist_line(c, a, b) < TOL && dist_line(d, a, b) < TOL {
        let u = [(b[0] - a[0]) / lab, (b[1] - a[1]) / lab];
        let t = |p: P| (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1];
        let (tc, td) = (t(c), t(d));
        let (lo, hi) = (tc.min(td).max(0.0), tc.max(td).min(lab));
        return hi - lo > TOL;
    }
    false
}

fn dist_line(p: P, a: P, b: P) -> f64 {
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    if l == 0.0 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    cross(a, b, p).abs() / l
}

/// Distance from `q` to the boundary of `l`.
fn boundary_dist(l: &Loop, q: P) -> f64 {
    (0..l.pts.len())
        .map(|i| {
            let (a, b) = l.seg(i);
            dist_pt_seg(q, a, b)
        })
        .fold(f64::MAX, f64::min)
}

/// Some sampled vertex of `inner` lies strictly inside / outside `outer`
/// (farther than `TOL` from its boundary).
fn vertex_strictly(inner: &Loop, outer: &Loop, inside: bool) -> bool {
    let n = inner.pts.len();
    let step = (n / 16).max(1);
    (0..n).step_by(step).any(|i| {
        let q = inner.pts[i];
        outer.contains(q) == inside && boundary_dist(outer, q) > TOL
    })
}

/// Like [`vertex_strictly`] for the outline (loop 0 of `grid`): the
/// boundary distance is looked up in the grid cells around each vertex, and
/// the inside test of a vertex in a cell the outline does not pass through
/// is the cached test of that cell's centre (such a cell lies wholly on one
/// side).
fn vertex_strictly_outline(
    inner: &Loop,
    grid: &Grid,
    loops: &[Loop],
    side: &mut CellMap<bool>,
    inside: bool,
) -> bool {
    let n = inner.pts.len();
    let step = (n / 16).max(1);
    let outer = &loops[0];
    (0..n).step_by(step).any(|i| {
        let q = inner.pts[i];
        let c = grid.key(q);
        let crossed = grid
            .segs
            .get(&c)
            .is_some_and(|v| v.iter().any(|&(lj, _)| lj == 0));
        let ins = if crossed {
            outer.contains(q)
        } else {
            *side.entry(c).or_insert_with(|| {
                outer.contains([
                    grid.org[0] + (c.0 as f64 + 0.5) * grid.cell,
                    grid.org[1] + (c.1 as f64 + 0.5) * grid.cell,
                ])
            })
        };
        ins == inside && !grid.near(loops, 0, q)
    })
}

/// Uniform grid of loop segments and loop boxes.
struct Grid {
    cell: f64,
    org: P,
    segs: CellMap<Vec<(usize, usize)>>,
    boxes: CellMap<Vec<usize>>,
}

impl Grid {
    fn key(&self, p: P) -> (i64, i64) {
        (
            ((p[0] - self.org[0]) / self.cell).floor() as i64,
            ((p[1] - self.org[1]) / self.cell).floor() as i64,
        )
    }
    fn cells(&self, lo: P, hi: P) -> impl Iterator<Item = (i64, i64)> {
        let (a, b) = (
            self.key([lo[0] - TOL, lo[1] - TOL]),
            self.key([hi[0] + TOL, hi[1] + TOL]),
        );
        (a.0..=b.0).flat_map(move |x| (a.1..=b.1).map(move |y| (x, y)))
    }
    fn add(&mut self, li: usize, l: &Loop) {
        for i in 0..l.pts.len() {
            let (a, b) = l.seg(i);
            let cells: Vec<_> = self
                .cells(
                    [a[0].min(b[0]), a[1].min(b[1])],
                    [a[0].max(b[0]), a[1].max(b[1])],
                )
                .collect();
            for c in cells {
                self.segs.entry(c).or_default().push((li, i));
            }
        }
        let cells: Vec<_> = self.cells(l.lo, l.hi).collect();
        for c in cells {
            self.boxes.entry(c).or_default().push(li);
        }
    }
    /// `q` lies within `TOL` of a segment of loop `li` (the grid cells
    /// around `q` hold every segment that close).
    fn near(&self, loops: &[Loop], li: usize, q: P) -> bool {
        self.cells(q, q).any(|c| {
            self.segs.get(&c).is_some_and(|v| {
                v.iter().any(|&(lj, j)| {
                    lj == li && {
                        let (a, b) = loops[lj].seg(j);
                        dist_pt_seg(q, a, b) <= TOL
                    }
                })
            })
        })
    }
    /// Some accepted loop's segment conflicts with a segment of `l`
    /// (adjacent segments of the same loop `self_id` skipped).
    fn touches(&self, loops: &[Loop], l: &Loop, self_id: Option<usize>) -> bool {
        let n = l.pts.len();
        for i in 0..n {
            let (a, b) = l.seg(i);
            for c in self.cells(
                [a[0].min(b[0]), a[1].min(b[1])],
                [a[0].max(b[0]), a[1].max(b[1])],
            ) {
                for &(lj, j) in self.segs.get(&c).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if Some(lj) == self_id && (i == j || (i + 1) % n == j || (j + 1) % n == i) {
                        continue;
                    }
                    let (c0, d0) = loops[lj].seg(j);
                    if seg_conflict(a, b, c0, d0) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Checked copy of `b`: `Err` when the board itself is unusable (thickness,
/// outline), otherwise the board with every inner loop that would make the
/// solid invalid removed (warnings name them).
pub fn sanitize(b: &BoardSpec) -> Result<(BoardSpec, Vec<String>), String> {
    if !(b.thickness.is_finite() && b.thickness > 0.0 && b.thickness <= MAX_COORD) {
        return Err(format!(
            "thickness {} must be positive and finite",
            b.thickness
        ));
    }
    if let Some(e) = profile_problem(&b.outline) {
        return Err(format!("outline: {e}"));
    }
    let outline = Loop::new(&b.outline);
    let diag = (outline.hi[0] - outline.lo[0]).hypot(outline.hi[1] - outline.lo[1]);
    let nseg = outline.pts.len() + 64 * (b.holes.len() + b.slots.len() + b.cutouts.len());
    let cell = (diag / (nseg as f64).sqrt().max(1.0) * 4.0).max(TOL * 8.0);
    let mut grid = Grid {
        cell,
        org: outline.lo,
        segs: CellMap::default(),
        boxes: CellMap::default(),
    };
    let mut loops = vec![outline];
    grid.add(0, &loops[0]);
    if grid.touches(&loops, &loops[0], Some(0)) {
        return Err("outline intersects itself".into());
    }
    let mut outline_side = CellMap::default();
    let mut out = BoardSpec {
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        ..b.clone()
    };
    let mut warn = vec![];
    // candidate inner loops in export order
    enum Item {
        Cutout(usize),
        Hole(usize),
        Slot(usize),
    }
    let mut items: Vec<(Item, Profile)> = vec![];
    for (i, c) in b.cutouts.iter().enumerate() {
        items.push((Item::Cutout(i), c.clone()));
    }
    for (i, &(x, y, d)) in b.holes.iter().enumerate() {
        if !(d.is_finite() && d > 2.0 * TOL) || !finite([x, y]) {
            warn.push(format!(
                "hole {i} at ({x}, {y}) diameter {d}: not a valid drill, skipped"
            ));
            continue;
        }
        items.push((Item::Hole(i), brep::circle([x, y], d * 0.5)));
    }
    for (i, &(x1, y1, x2, y2, w)) in b.slots.iter().enumerate() {
        if !(w.is_finite() && w > 2.0 * TOL) || !finite([x1, y1]) || !finite([x2, y2]) {
            warn.push(format!("slot {i} width {w}: not a valid slot, skipped"));
            continue;
        }
        items.push((Item::Slot(i), brep::slot([x1, y1], [x2, y2], w)));
    }
    for (item, prof) in items {
        let name = match item {
            Item::Cutout(i) => format!("cut-out {i}"),
            Item::Hole(i) => format!("hole {i} at ({:.4}, {:.4})", b.holes[i].0, b.holes[i].1),
            Item::Slot(i) => format!("slot {i}"),
        };
        if let Some(e) = profile_problem(&prof) {
            warn.push(format!("{name}: {e}, skipped"));
            continue;
        }
        let l = Loop::new(&prof);
        // drills and slots are convex by construction: no self-intersection test
        let convex = !matches!(item, Item::Cutout(_));
        let reason = if grid.touches(&loops, &l, None)
            || !convex && {
                // self-intersection of the inner loop itself
                let mut g = Grid {
                    cell,
                    org: grid.org,
                    segs: CellMap::default(),
                    boxes: CellMap::default(),
                };
                g.add(0, &l);
                g.touches(std::slice::from_ref(&l), &l, Some(0))
            } {
            Some("crosses the outline or another opening")
        } else if vertex_strictly_outline(&l, &grid, &loops, &mut outline_side, false) {
            Some("outside or across the board outline")
        } else {
            // nesting: inside an accepted opening, or containing one
            let mut nested = false;
            'cells: for c in grid.cells(l.lo, l.hi) {
                for &j in grid.boxes.get(&c).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let o = &loops[j];
                    let overlap = j > 0
                        && o.lo[0] <= l.hi[0]
                        && o.hi[0] >= l.lo[0]
                        && o.lo[1] <= l.hi[1]
                        && o.hi[1] >= l.lo[1];
                    if overlap && (vertex_strictly(&l, o, true) || vertex_strictly(o, &l, true)) {
                        nested = true;
                        break 'cells;
                    }
                }
            }
            nested.then_some(
                "overlaps another opening (crossing at a vertex, nested or containing it)",
            )
        };
        if let Some(r) = reason {
            warn.push(format!("{name}: {r}, skipped"));
            continue;
        }
        let li = loops.len();
        grid.add(li, &l);
        loops.push(l);
        match item {
            Item::Cutout(i) => out.cutouts.push(b.cutouts[i].clone()),
            Item::Hole(i) => out.holes.push(b.holes[i]),
            Item::Slot(i) => out.slots.push(b.slots[i]),
        }
    }
    Ok((out, warn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_circles_conflict() {
        let (a, b) = (
            Loop::new(&brep::circle([5.0, 5.0], 1.0)),
            Loop::new(&brep::circle([6.3, 5.1], 1.0)),
        );
        let n = (0..a.pts.len())
            .flat_map(|i| (0..b.pts.len()).map(move |j| (i, j)))
            .filter(|&(i, j)| {
                let (p, q) = a.seg(i);
                let (r, s) = b.seg(j);
                seg_conflict(p, q, r, s)
            })
            .count();
        assert_eq!(n, 2);
        let tangent = Loop::new(&brep::circle([7.0, 5.0], 1.0));
        let m = (0..a.pts.len())
            .flat_map(|i| (0..tangent.pts.len()).map(move |j| (i, j)))
            .filter(|&(i, j)| {
                let (p, q) = a.seg(i);
                let (r, s) = tangent.seg(j);
                seg_conflict(p, q, r, s)
            })
            .count();
        assert_eq!(m, 0);
    }

    /// Brute-force reference of [`sanitize`]'s inner-loop decisions: every
    /// segment pair, full boundary scans, no grid, no caches.
    fn kept_reference(b: &BoardSpec) -> Option<(usize, usize, usize)> {
        if !(b.thickness.is_finite() && b.thickness > 0.0) || profile_problem(&b.outline).is_some()
        {
            return None;
        }
        let outline = Loop::new(&b.outline);
        let conflict = |x: &Loop, y: &Loop, same: bool| {
            let n = x.pts.len();
            (0..n).any(|i| {
                (0..y.pts.len()).any(|j| {
                    if same && (i == j || (i + 1) % n == j || (j + 1) % n == i) {
                        return false;
                    }
                    let (a, b2) = x.seg(i);
                    let (c, d) = y.seg(j);
                    seg_conflict(a, b2, c, d)
                })
            })
        };
        if conflict(&outline, &outline, true) {
            return None;
        }
        let mut loops = vec![outline];
        let mut kept = (0, 0, 0);
        let mut items: Vec<(usize, Profile)> = b.cutouts.iter().map(|c| (0, c.clone())).collect();
        for &(x, y, d) in &b.holes {
            if d.is_finite() && d > 2.0 * TOL && finite([x, y]) {
                items.push((1, brep::circle([x, y], d * 0.5)));
            }
        }
        for &(x1, y1, x2, y2, w) in &b.slots {
            if w.is_finite() && w > 2.0 * TOL && finite([x1, y1]) && finite([x2, y2]) {
                items.push((2, brep::slot([x1, y1], [x2, y2], w)));
            }
        }
        for (k, prof) in items {
            if profile_problem(&prof).is_some() {
                continue;
            }
            let l = Loop::new(&prof);
            if loops.iter().any(|o| conflict(&l, o, false)) || (k == 0 && conflict(&l, &l, true)) {
                continue;
            }
            if vertex_strictly(&l, &loops[0], false) {
                continue;
            }
            let nested = loops[1..].iter().any(|o| {
                let overlap = o.lo[0] <= l.hi[0]
                    && o.hi[0] >= l.lo[0]
                    && o.lo[1] <= l.hi[1]
                    && o.hi[1] >= l.lo[1];
                overlap && (vertex_strictly(&l, o, true) || vertex_strictly(o, &l, true))
            });
            if nested {
                continue;
            }
            loops.push(l);
            match k {
                0 => kept.0 += 1,
                1 => kept.1 += 1,
                _ => kept.2 += 1,
            }
        }
        Some(kept)
    }

    /// The grid / cache shortcuts of [`sanitize`] (run 11) decide exactly
    /// like the brute-force reference on dense random boards: concave and
    /// arc outlines, drills and slots crossing the edge, each other and
    /// cut-outs, tangent and nested openings.
    #[test]
    fn sanitize_matches_brute_force() {
        let mut rng = crate::fuzz::Rng::new(77);
        let (mut kept_total, mut dropped_total) = (0, 0);
        for s in 0..160 {
            let c = |rng: &mut crate::fuzz::Rng, m: usize| rng.below(m * 100) as f64 / 100.0;
            let outline = match s % 4 {
                0 => brep::rounded_rect(0.0, 0.0, 40.0, 30.0, 1.0 + c(&mut rng, 8)),
                1 => brep::polygon(&[
                    [0.0, 0.0],
                    [40.0, 0.0],
                    [40.0, 12.0],
                    [15.0, 12.0],
                    [15.0, 30.0],
                    [0.0, 30.0],
                ]),
                2 => brep::circle([20.0, 15.0], 14.0),
                _ => brep::polygon(
                    &(0..12)
                        .map(|k| {
                            let a = k as f64 * std::f64::consts::TAU / 12.0;
                            let r = if k % 2 == 0 { 15.0 } else { 7.0 };
                            [20.0 + r * a.cos(), 15.0 + r * a.sin()]
                        })
                        .collect::<Vec<_>>(),
                ),
            };
            let n_h = 5 + rng.below(60);
            let mut holes: Vec<_> = (0..n_h)
                .map(|_| {
                    (
                        c(&mut rng, 44) - 2.0,
                        c(&mut rng, 34) - 2.0,
                        0.2 + c(&mut rng, 3),
                    )
                })
                .collect();
            // exact tangencies: a drill touching the previous one
            if s % 3 == 0 && holes.len() > 1 {
                let (x, y, d) = holes[0];
                holes[1] = (x + d, y, d);
            }
            let slots = (0..rng.below(6))
                .map(|_| {
                    let (x, y) = (c(&mut rng, 40), c(&mut rng, 30));
                    (
                        x,
                        y,
                        x + c(&mut rng, 6) - 3.0,
                        y + c(&mut rng, 6) - 3.0,
                        0.3 + c(&mut rng, 2),
                    )
                })
                .collect();
            let cutouts = (0..rng.below(4))
                .map(|_| {
                    let (x, y) = (c(&mut rng, 38), c(&mut rng, 28));
                    if rng.below(3) == 0 {
                        // concave (L) cut-out
                        let (w, h) = (2.0 + c(&mut rng, 6), 2.0 + c(&mut rng, 6));
                        brep::polygon(&[
                            [x, y],
                            [x + w, y],
                            [x + w, y + h / 2.0],
                            [x + w / 2.0, y + h / 2.0],
                            [x + w / 2.0, y + h],
                            [x, y + h],
                        ])
                    } else {
                        brep::rounded_rect(
                            x,
                            y,
                            x + 1.0 + c(&mut rng, 8),
                            y + 1.0 + c(&mut rng, 8),
                            c(&mut rng, 1) * 0.4,
                        )
                    }
                })
                .collect();
            let b = BoardSpec {
                name: "B".into(),
                outline,
                cutouts,
                holes,
                slots,
                thickness: 1.6,
                color: None,
            };
            let want = kept_reference(&b);
            let got = sanitize(&b)
                .ok()
                .map(|(o, _)| (o.cutouts.len(), o.holes.len(), o.slots.len()));
            assert_eq!(got, want, "board {s}");
            if let Some(k) = got {
                kept_total += k.0 + k.1 + k.2;
                dropped_total +=
                    b.cutouts.len() + b.holes.len() + b.slots.len() - (k.0 + k.1 + k.2);
            }
        }
        eprintln!("brute-force comparison: kept {kept_total}, dropped {dropped_total}");
        // both decisions exercised often
        assert!(
            kept_total > 1200 && dropped_total > 400,
            "kept {kept_total}, dropped {dropped_total}"
        );
    }
}
