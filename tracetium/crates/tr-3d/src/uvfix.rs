//! Repair and watertight fallback for face boundaries in parameter space.
//!
//! The own face mesher triangulates a face's boundary loops (projected to
//! the surface's parameter space) with a constrained Delaunay triangulation.
//! Projection noise, tangent holes and seam round-off can make those loops
//! self-intersect or touch, and the CDT then refuses them. Two remedies,
//! both keeping the face boundary exactly as sampled (3D boundary points are
//! the shared edge samples, so the mesh stays watertight across faces):
//!
//! * [`untangle`]: moves offending loop vertices in parameter space only
//!   (by the smallest amount that separates the crossing / touching
//!   segments). The 3D position of a moved vertex is still its original edge
//!   sample; only the parameter-space embedding changes.
//! * [`refine_keep_boundary`]: refinement of an arbitrary (e.g. ear-clipped)
//!   triangulation that never splits a boundary edge: interior edges are
//!   bisected (both neighbours split), boundary-only triangles get a centroid
//!   split, Lawson flips keep interior edges locally Delaunay. Replaces the
//!   old uniform subdivision, which split boundary edges and left open edges.

use std::collections::{HashMap, HashSet};

type P = [f64; 2];

fn cross(o: P, a: P, b: P) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn dist_seg(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// Proper crossing (interiors intersect, exact sign tests).
fn crosses(a: P, b: P, c: P, d: P) -> bool {
    let (d1, d2, d3, d4) = (
        cross(c, d, a),
        cross(c, d, b),
        cross(a, b, c),
        cross(a, b, d),
    );
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Conflicts that make a CDT refuse the loops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Conflict {
    /// segments (loop, start index) cross
    Cross((usize, usize), (usize, usize)),
    /// vertex (loop, index) lies on / within eps of a segment not incident to it
    Near((usize, usize), (usize, usize)),
}

/// Distinct vertices of a loop after dropping consecutive duplicates (what
/// the CDT sees): indices into the loop.
fn kept(l: &[P]) -> Vec<usize> {
    let mut k: Vec<usize> = vec![];
    for (i, p) in l.iter().enumerate() {
        if k.last()
            .is_none_or(|&j| (l[j][0] - p[0]).abs() + (l[j][1] - p[1]).abs() > 1e-12)
        {
            k.push(i);
        }
    }
    while k.len() > 1 && {
        let (a, b) = (l[k[0]], l[k[k.len() - 1]]);
        (a[0] - b[0]).abs() + (a[1] - b[1]).abs() <= 1e-12
    } {
        k.pop();
    }
    k
}

/// Extent diagonal of all loops.
fn diag(loops: &[Vec<P>]) -> f64 {
    let (lo, hi) = loops
        .iter()
        .flatten()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    if lo[0] > hi[0] {
        0.0
    } else {
        (hi[0] - lo[0]).hypot(hi[1] - lo[1])
    }
}

/// All crossing / touching segment pairs (grid-accelerated).
pub fn conflicts(loops: &[Vec<P>], eps: f64) -> Vec<Conflict> {
    // segments over the kept vertices: (loop, kept position) -> (a idx, b idx)
    let ks: Vec<Vec<usize>> = loops.iter().map(|l| kept(l)).collect();
    let mut segs: Vec<(usize, usize, usize, usize)> = vec![]; // loop, kpos, ia, ib
    for (li, k) in ks.iter().enumerate() {
        let n = k.len();
        if n < 2 {
            continue;
        }
        for j in 0..n {
            segs.push((li, j, k[j], k[(j + 1) % n]));
        }
    }
    let d = diag(loops).max(1e-300);
    let cell = (d / (segs.len() as f64).sqrt().max(1.0) * 2.0).max(eps * 4.0);
    let (lo, _) = loops
        .iter()
        .flatten()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    let key = |x: f64, y: f64| {
        (
            ((x - lo[0]) / cell).floor() as i64,
            ((y - lo[1]) / cell).floor() as i64,
        )
    };
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (si, &(li, _, ia, ib)) in segs.iter().enumerate() {
        let (a, b) = (loops[li][ia], loops[li][ib]);
        let (x0, y0) = key(a[0].min(b[0]) - eps, a[1].min(b[1]) - eps);
        let (x1, y1) = key(a[0].max(b[0]) + eps, a[1].max(b[1]) + eps);
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 1_000_000 {
            return vec![];
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                grid.entry((x, y)).or_default().push(si);
            }
        }
    }
    // degenerate loops (one far outlier stretching the grid, thousands of
    // coincident samples) put everything into a few cells: the pair test is
    // quadratic there – give up instead (the caller falls back to ear clipping)
    let pairs: usize = grid
        .values()
        .map(|c| c.len() * c.len().saturating_sub(1) / 2)
        .sum();
    if pairs > 4_000_000 {
        return vec![];
    }
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut out = vec![];
    // cells in key order (Q-226): the conflict list (and so the untangling) must not follow the hash order
    let mut cells: Vec<(&(i64, i64), &Vec<usize>)> = grid.iter().collect();
    cells.sort_unstable_by_key(|c| *c.0);
    for (_, cellv) in cells {
        for (x, &s1) in cellv.iter().enumerate() {
            for &s2 in &cellv[x + 1..] {
                let pr = (s1.min(s2), s1.max(s2));
                if !seen.insert(pr) {
                    continue;
                }
                let (l1, j1, a1, b1) = segs[pr.0];
                let (l2, j2, a2, b2) = segs[pr.1];
                let (pa, pb, pc, pd) = (loops[l1][a1], loops[l1][b1], loops[l2][a2], loops[l2][b2]);
                let n1 = ks[l1].len();
                let adjacent = l1 == l2 && (j1 == (j2 + 1) % n1 || j2 == (j1 + 1) % n1);
                if adjacent {
                    // spike: the far end of one segment folds back onto the other
                    let fwd = b1 == a2; // s1 then s2 along the loop
                    let (f1, f1k) = if fwd { (pa, j1) } else { (pb, (j1 + 1) % n1) };
                    let (f2, f2k) = if fwd { (pd, (j2 + 1) % n1) } else { (pc, j2) };
                    if dist_seg(f2, pa, pb) < eps {
                        out.push(Conflict::Near((l2, f2k), (l1, j1)));
                    } else if dist_seg(f1, pc, pd) < eps {
                        out.push(Conflict::Near((l1, f1k), (l2, j2)));
                    }
                    continue;
                }
                if crosses(pa, pb, pc, pd) {
                    out.push(Conflict::Cross((l1, j1), (l2, j2)));
                    continue;
                }
                // vertex near a non-incident segment (incl. coincident vertices)
                let n2 = ks[l2].len();
                let cand = [
                    ((l1, j1), pa, (l2, j2), pc, pd),
                    ((l1, (j1 + 1) % n1), pb, (l2, j2), pc, pd),
                    ((l2, j2), pc, (l1, j1), pa, pb),
                    ((l2, (j2 + 1) % n2), pd, (l1, j1), pa, pb),
                ];
                for (v, p, s, a, b) in cand {
                    if dist_seg(p, a, b) < eps {
                        out.push(Conflict::Near(v, s));
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Move loop vertices (parameter space only) until no segment pair crosses
/// or touches. Returns the number of vertex moves, `None` if the loops could
/// not be separated within the move limit (a vertex would move more than 2 %
/// of the loops' extent – not noise but a genuinely self-intersecting
/// boundary) or in `max_rounds` rounds.
pub fn untangle(loops: &mut [Vec<P>], max_rounds: usize) -> Option<usize> {
    let d = diag(loops);
    if d <= 0.0 || !d.is_finite() {
        return None;
    }
    let eps = d * 1e-9;
    let gap = d * 1e-7;
    let limit = d * 0.02;
    let mut moves = 0;
    for _ in 0..max_rounds {
        if budget::expired() {
            budget::note_cut();
            return None;
        }
        let cs = conflicts(loops, eps);
        if cs.is_empty() {
            return Some(moves);
        }
        let ks: Vec<Vec<usize>> = loops.iter().map(|l| kept(l)).collect();
        let vtx = |l: usize, kpos: usize| ks[l][kpos % ks[l].len()];
        let mut touched: HashSet<(usize, usize)> = HashSet::new();
        for c in cs {
            match c {
                Conflict::Near((lv, kv), (ls, js)) => {
                    let iv = vtx(lv, kv);
                    if !touched.insert((lv, iv)) {
                        continue;
                    }
                    let (a, b) = (loops[ls][vtx(ls, js)], loops[ls][vtx(ls, js + 1)]);
                    if dist_seg(loops[lv][iv], a, b) >= eps {
                        touched.remove(&(lv, iv));
                        continue;
                    }
                    let nk = ks[lv].len();
                    let (pp, pn) = (loops[lv][vtx(lv, kv + nk - 1)], loops[lv][vtx(lv, kv + 1)]);
                    let p = loops[lv][iv];
                    let mid = [(pp[0] + pn[0]) * 0.5, (pp[1] + pn[1]) * 0.5];
                    // perpendicular of the segment, towards the side of the
                    // vertex's neighbours (degenerate segment: away from it)
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let l = dx.hypot(dy);
                    let mut nrm = if l > 0.0 {
                        [-dy / l, dx / l]
                    } else {
                        [0.0, 0.0]
                    };
                    let side = cross(a, b, mid);
                    if l == 0.0 || side.abs() <= gap * l {
                        let (vx, vy) = (mid[0] - p[0], mid[1] - p[1]);
                        let vl = vx.hypot(vy);
                        if vl <= 0.0 {
                            return None;
                        }
                        nrm = [vx / vl, vy / vl];
                        let step = (2.0 * gap).min(vl * 0.5);
                        loops[lv][iv] = [p[0] + nrm[0] * step, p[1] + nrm[1] * step];
                    } else {
                        if side < 0.0 {
                            nrm = [-nrm[0], -nrm[1]];
                        }
                        let cur = cross(a, b, p) / l * side.signum();
                        let mv = 2.0 * gap - cur;
                        if mv > limit {
                            return None;
                        }
                        loops[lv][iv] = [p[0] + nrm[0] * mv, p[1] + nrm[1] * mv];
                    }
                    moves += 1;
                }
                Conflict::Cross((l1, j1), (l2, j2)) => {
                    let s1 = (vtx(l1, j1), vtx(l1, j1 + 1));
                    let s2 = (vtx(l2, j2), vtx(l2, j2 + 1));
                    // an earlier fix this round may have resolved it already
                    if !crosses(
                        loops[l1][s1.0],
                        loops[l1][s1.1],
                        loops[l2][s2.0],
                        loops[l2][s2.1],
                    ) {
                        continue;
                    }
                    // candidates: move one endpoint across the other segment's
                    // line to its partner's side
                    let mut best: Option<((usize, usize), P, f64)> = None;
                    for (lp, (ip, iq), lo, (ia, ib)) in [
                        (l1, s1, l2, s2),
                        (l1, (s1.1, s1.0), l2, s2),
                        (l2, s2, l1, s1),
                        (l2, (s2.1, s2.0), l1, s1),
                    ] {
                        if touched.contains(&(lp, ip)) {
                            continue;
                        }
                        let (p, q, a, b) =
                            (loops[lp][ip], loops[lp][iq], loops[lo][ia], loops[lo][ib]);
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let l = dx.hypot(dy);
                        if l <= 0.0 {
                            continue;
                        }
                        let sq = cross(a, b, q) / l;
                        if sq.abs() <= 2.0 * gap {
                            continue;
                        }
                        let sp = cross(a, b, p) / l;
                        let target = 2.0 * gap * sq.signum();
                        let mv = target - sp;
                        let nrm = [-dy / l, dx / l];
                        if best.is_none_or(|(_, _, c)| mv.abs() < c) {
                            best = Some((
                                (lp, ip),
                                [p[0] + nrm[0] * mv, p[1] + nrm[1] * mv],
                                mv.abs(),
                            ));
                        }
                    }
                    let Some(((lp, ip), np, cost)) = best else {
                        continue;
                    };
                    if cost > limit {
                        return None;
                    }
                    touched.insert((lp, ip));
                    loops[lp][ip] = np;
                    moves += 1;
                }
            }
        }
    }
    conflicts(loops, eps).is_empty().then_some(moves)
}

/// Triangle orientation helper.
fn ccw(t: [usize; 3], p: &[P]) -> f64 {
    cross(p[t[0]], p[t[1]], p[t[2]])
}

fn ekey(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

/// Strictly inside the circumcircle of the CCW triangle (a, b, c).
fn in_circle(a: P, b: P, c: P, d: P) -> bool {
    let (ax, ay) = (a[0] - d[0], a[1] - d[1]);
    let (bx, by) = (b[0] - d[0], b[1] - d[1]);
    let (cx, cy) = (c[0] - d[0], c[1] - d[1]);
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by) - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    det > 1e-12
        * (ax * ax + ay * ay + bx * bx + by * by + cx * cx + cy * cy)
            .powi(2)
            .max(1e-300)
            .sqrt()
}

fn edge_map(tris: &[[usize; 3]]) -> HashMap<(usize, usize), Vec<usize>> {
    let mut m: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            m.entry(ekey(t[k], t[(k + 1) % 3])).or_default().push(ti);
        }
    }
    m
}

/// Rotate `t` so that the directed edge (a, b) is t[0] → t[1].
fn rot_to(t: [usize; 3], a: usize, b: usize) -> Option<[usize; 3]> {
    (0..3)
        .map(|k| [t[k], t[(k + 1) % 3], t[(k + 2) % 3]])
        .find(|r| r[0] == a && r[1] == b)
}

/// Lawson flips of interior (non-fixed) edges towards a locally Delaunay
/// triangulation; never touches `fixed` edges.
fn flip_pass(
    pts: &[P],
    tris: &mut [[usize; 3]],
    fixed: &HashSet<(usize, usize)>,
    max_passes: usize,
) {
    // flips only improve quality (every flip leaves a valid triangulation),
    // so they stop at the own-mesher budget too (run 12: 8 passes over 170 k
    // triangles ran ≈ 2 s past the budget on an overflowing torus)
    for _ in 0..max_passes {
        if budget::expired() {
            budget::note_cut();
            return;
        }
        let em = edge_map(tris);
        let mut done: HashSet<usize> = HashSet::new();
        let mut flips = 0;
        let mut keys: Vec<&(usize, usize)> = em.keys().collect();
        keys.sort_unstable();
        for (n, e) in keys.into_iter().enumerate() {
            if n % 4096 == 4095 && budget::expired() {
                budget::note_cut();
                return;
            }
            let ts = &em[e];
            if ts.len() != 2 || fixed.contains(e) || done.contains(&ts[0]) || done.contains(&ts[1])
            {
                continue;
            }
            let (t1, t2) = (tris[ts[0]], tris[ts[1]]);
            // t1 = (a, b, c), t2 = (b, a, d)
            let Some(r1) = rot_to(t1, e.0, e.1).or_else(|| rot_to(t1, e.1, e.0)) else {
                continue;
            };
            let (a, b, c) = (r1[0], r1[1], r1[2]);
            let Some(r2) = rot_to(t2, b, a) else { continue };
            let d = r2[2];
            // zero-area triangles (collinear ear-clip remnants) are flipped
            // away whenever the flip gives two proper triangles
            let scale = [a, b, c, d]
                .iter()
                .map(|&i| pts[i][0].abs() + pts[i][1].abs())
                .fold(1e-300, f64::max);
            let flat = ccw(t1, pts).abs() <= 1e-13 * scale * scale
                || ccw(t2, pts).abs() <= 1e-13 * scale * scale;
            if c == d || !(flat || in_circle(pts[a], pts[b], pts[c], pts[d])) {
                continue;
            }
            let n1 = [c, a, d];
            let n2 = [d, b, c];
            if ccw(n1, pts) <= 0.0 || ccw(n2, pts) <= 0.0 {
                continue;
            }
            tris[ts[0]] = n1;
            tris[ts[1]] = n2;
            done.insert(ts[0]);
            done.insert(ts[1]);
            flips += 1;
        }
        if flips == 0 {
            return;
        }
    }
}

/// Refine a CCW triangulation (`tris` over `pts`) until `bad` holds for no
/// triangle or `max_new` points were added, without splitting any `fixed`
/// edge (the face boundary). `bad(a, b, c, fixed)` gets the triangle and
/// which of its edges (a→b, b→c, c→a) are fixed – an error measured on a
/// fixed edge cannot be repaired and must not count. Returns the number of
/// points added.
pub fn refine_keep_boundary(
    pts: &mut Vec<P>,
    tris: &mut Vec<[usize; 3]>,
    fixed: &HashSet<(usize, usize)>,
    bad: &dyn Fn(P, P, P, [bool; 3]) -> bool,
    max_new: usize,
) -> usize {
    for t in tris.iter_mut() {
        if ccw(*t, pts) < 0.0 {
            t.swap(1, 2);
        }
    }
    let mut added = 0;
    flip_pass(pts, tris, fixed, 8);
    for _round in 0..64 {
        let em = edge_map(tris);
        let mut touched = vec![false; tris.len()];
        let mut new_tris: Vec<[usize; 3]> = vec![];
        let mut any = false;
        for ti in 0..tris.len() {
            if touched[ti] || added >= max_new {
                continue;
            }
            if ti % 256 == 0 && budget::expired() {
                budget::note_cut();
                tris.extend(new_tris);
                return added;
            }
            let t = tris[ti];
            let (a, b, c) = (pts[t[0]], pts[t[1]], pts[t[2]]);
            let fx = [0, 1, 2].map(|k| fixed.contains(&ekey(t[k], t[(k + 1) % 3])));
            if ccw(t, pts).abs() <= 0.0 || !bad(a, b, c, fx) {
                continue;
            }
            any = true;
            // interior edges by length, longest first
            let mut es: Vec<(f64, usize)> = (0..3)
                .map(|k| {
                    let (p, q) = (pts[t[k]], pts[t[(k + 1) % 3]]);
                    ((p[0] - q[0]).hypot(p[1] - q[1]), k)
                })
                .collect();
            es.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap_or(std::cmp::Ordering::Equal));
            let longest = es[0].0;
            let mut split_done = false;
            for &(len, k) in &es {
                if len < 0.5 * longest {
                    break;
                }
                let (ea, eb) = (t[k], t[(k + 1) % 3]);
                let key = ekey(ea, eb);
                if fixed.contains(&key) {
                    continue;
                }
                let Some(ts) = em.get(&key) else { continue };
                if ts.len() != 2 {
                    continue;
                }
                let other = if ts[0] == ti { ts[1] } else { ts[0] };
                if touched[other] {
                    continue;
                }
                let r1 = rot_to(t, ea, eb).expect("edge of t");
                let Some(r2) = rot_to(tris[other], eb, ea) else {
                    continue;
                };
                let m = pts.len();
                pts.push([
                    (pts[ea][0] + pts[eb][0]) * 0.5,
                    (pts[ea][1] + pts[eb][1]) * 0.5,
                ]);
                added += 1;
                tris[ti] = [r1[0], m, r1[2]];
                new_tris.push([m, r1[1], r1[2]]);
                tris[other] = [r2[0], m, r2[2]];
                new_tris.push([m, r2[1], r2[2]]);
                touched[ti] = true;
                touched[other] = true;
                split_done = true;
                break;
            }
            if !split_done {
                // boundary-only triangle: centroid split keeps all three edges
                let m = pts.len();
                pts.push([(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]);
                added += 1;
                tris[ti] = [t[0], t[1], m];
                new_tris.push([t[1], t[2], m]);
                new_tris.push([t[2], t[0], m]);
                touched[ti] = true;
            }
        }
        tris.extend(new_tris);
        if !any || added >= max_new {
            break;
        }
        flip_pass(pts, tris, fixed, 8);
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(c: P, r: f64, n: usize, cw: bool) -> Vec<P> {
        (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64 * if cw { -1.0 } else { 1.0 };
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect()
    }

    #[test]
    fn fold_is_untangled() {
        // square with a vertex on the top edge pushed below the next-but-one
        // segment: (0,1)…(1,1) top, a spike crossing the right side
        let mut l = vec![vec![
            [0.0, 0.0],
            [0.6, 0.0],
            [0.58, 0.002],
            [0.59, -0.002],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ]];
        assert!(!conflicts(&l, 1e-12).is_empty());
        let n = untangle(&mut l, 20).expect("separable");
        assert!(n >= 1);
        assert!(conflicts(&l, 1e-12).is_empty());
        // tiny move only
        assert!(l[0].iter().all(|p| p[1] > -0.01 && p[1] < 1.01));
    }

    #[test]
    fn touching_hole_is_separated() {
        let outer = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        // hole circle touching the bottom edge in a vertex, slightly crossing
        let hole = circle([1.0, 0.5], 0.5 + 1e-8, 32, true)
            .into_iter()
            .map(|p| [p[0], p[1]])
            .collect::<Vec<_>>();
        let mut l = vec![outer, hole];
        assert!(!conflicts(&l, 1e-12).is_empty());
        untangle(&mut l, 20).expect("separable");
        assert!(conflicts(&l, 1e-12).is_empty());
    }

    #[test]
    fn real_self_intersection_is_refused() {
        // bow tie: not noise
        let mut l = vec![vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]];
        assert!(untangle(&mut l, 20).is_none());
    }

    #[test]
    fn refinement_keeps_boundary_edges() {
        let poly = circle([0.0, 0.0], 1.0, 40, false);
        let mut pts = poly.clone();
        let mut tris = crate::facet::ear_clip(&pts);
        let fixed: HashSet<(usize, usize)> = (0..40).map(|i| ekey(i, (i + 1) % 40)).collect();
        let area = |pts: &[P], tris: &[[usize; 3]]| {
            tris.iter().map(|t| ccw(*t, pts).abs() * 0.5).sum::<f64>()
        };
        let a0 = area(&pts, &tris);
        let bad = |a: P, b: P, c: P, _: [bool; 3]| cross(a, b, c).abs() * 0.5 > 0.01;
        let n = refine_keep_boundary(&mut pts, &mut tris, &fixed, &bad, 10_000);
        assert!(n > 50, "{n}");
        assert!((area(&pts, &tris) - a0).abs() < 1e-9);
        assert!(tris.iter().all(|t| ccw(*t, &pts) > 0.0));
        assert!(tris
            .iter()
            .all(|t| !bad(pts[t[0]], pts[t[1]], pts[t[2]], [false; 3])));
        // every boundary edge still present exactly once, every other edge twice
        let em = edge_map(&tris);
        for e in &fixed {
            assert_eq!(em.get(e).map(|v| v.len()), Some(1), "{e:?}");
        }
        for (e, ts) in &em {
            if !fixed.contains(e) {
                assert_eq!(ts.len(), 2, "{e:?}");
            }
        }
    }
}

#[cfg(test)]
mod rect_tests {
    use super::*;

    /// Whole-domain rectangle with collinear boundary samples (as the face
    /// mesher builds it for vertex-loop faces).
    #[test]
    fn collinear_rectangle_keeps_boundary() {
        let (u1, v0, v1) = (2.0 * std::f64::consts::PI, -1.5, 1.5);
        let k = 8;
        let mut r: Vec<P> = vec![];
        for i in 0..k {
            r.push([u1 * i as f64 / k as f64, v0]);
        }
        for i in 0..k {
            r.push([u1, v0 + (v1 - v0) * i as f64 / k as f64]);
        }
        for i in 0..k {
            r.push([u1 * (k - i) as f64 / k as f64, v1]);
        }
        for i in 0..k {
            r.push([0.0, v1 - (v1 - v0) * i as f64 / k as f64]);
        }
        let n0 = r.len();
        let mut pts = r.clone();
        let mut tris = crate::facet::ear_clip(&pts);
        let fixed: HashSet<(usize, usize)> = (0..n0).map(|i| ekey(i, (i + 1) % n0)).collect();
        let bad = |a: P, b: P, c: P, _: [bool; 3]| cross(a, b, c).abs() * 0.5 > 0.02;
        refine_keep_boundary(&mut pts, &mut tris, &fixed, &bad, 100_000);
        let flat: Vec<_> = tris
            .iter()
            .filter(|t| ccw(**t, &pts).abs() < 1e-12)
            .collect();
        assert!(flat.is_empty(), "zero-area triangles: {flat:?}");
        let em = edge_map(&tris);
        for e in &fixed {
            assert_eq!(em.get(e).map(|v| v.len()), Some(1), "boundary {e:?}");
        }
        for (e, ts) in &em {
            if !fixed.contains(e) {
                assert_eq!(ts.len(), 2, "interior {e:?}");
            }
        }
    }
}

/// Budget of the own mesher on the current thread (wall clock; the nominal work clock for deterministic
/// meshes, Q-226).
///
/// Refinement loops are bounded by point counts, but on hostile geometry
/// (an extreme radius next to a millimetre-sized boundary) those bounds still
/// mean seconds per face. [`mesh_shell_own`](crate::mesh::mesh_shell_own) sets
/// a deadline per body; the refinement loops poll [`budget::expired`] and stop
/// early – the triangulation stays valid and watertight (the boundary is never
/// touched by refinement), only coarser. Faces cut short are counted.
pub mod budget {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    thread_local! {
        static END: Cell<Option<Instant>> = const { Cell::new(None) };
        static CUT: Cell<usize> = const { Cell::new(0) };
        /// Tests only (Q-157): a work clock – origin, cost of one unit of work, units done. Without it the budget
        /// runs on the real clock.
        static WORK: Cell<Option<(Instant, Duration, u32)>> = const { Cell::new(None) };
        /// Q-226: the nominal work clock of a deterministic tessellation – origin, nominal nanoseconds spent
        /// ([`spend`]), and the wall-clock cap (factor on every budget set while it runs).
        static NOMINAL: Cell<Option<(Instant, u64, u32)>> = const { Cell::new(None) };
        /// Wall-clock safety deadline under the nominal clock (work the clock does not count cannot run unbounded).
        static WALL_END: Cell<Option<Instant>> = const { Cell::new(None) };
        static WALL_CUT: Cell<usize> = const { Cell::new(0) };
        #[cfg(test)]
        static SLOW: Cell<u32> = const { Cell::new(0) };
    }

    /// Nominal cost of one new vertex in a refinement call of the CDT (ns; measured ≈ 0.85 µs in the 2-core
    /// container, Q-226 phase 9 step 6).
    pub const NS_REFINE_NEW: u64 = 900;
    /// Nominal cost per vertex already in the CDT when a refinement call starts (ns; the call scans the whole
    /// triangulation again: ≈ 0.4–0.6 µs per vertex measured).
    pub const NS_REFINE_SCAN: u64 = 500;
    /// Nominal cost of one point inserted by the chord refinement (ns).
    pub const NS_INSERT: u64 = 1000;
    /// Nominal cost of one triangle checked by the chord refinement, besides its surface evaluations (ns).
    pub const NS_CHORD_TRIANGLE: u64 = 150;
    /// Nominal cost per control point of one B-spline surface evaluation (ns; ≈ 14 ns measured).
    pub const NS_BSPLINE_CP: u64 = 14;

    /// The clock the budget of this thread runs on: the real clock, under a test's work clock the origin plus
    /// the counted work (so a budget test proves the same on a busy machine as on an idle one), or under the
    /// nominal clock of a deterministic tessellation the origin plus the nominal cost of the work done.
    pub fn now() -> Instant {
        if let Some((origin, per, n)) = WORK.with(|w| w.get()) {
            return origin + per * n;
        }
        match NOMINAL.with(|c| c.get()) {
            Some((origin, ns, _)) => origin + Duration::from_nanos(ns),
            None => Instant::now(),
        }
    }

    /// True while this thread's budget runs on the nominal clock ([`nominal_clock`]).
    pub fn is_nominal() -> bool {
        NOMINAL.with(|c| c.get()).is_some()
    }

    /// Count `units` of work on the test work clock (no effect on the real clock).
    pub fn work(units: usize) {
        WORK.with(|w| {
            if let Some((o, per, n)) = w.get() {
                w.set(Some((
                    o,
                    per,
                    n.saturating_add(units.min(u32::MAX as usize) as u32),
                )));
            }
        });
    }

    /// Count `ns` nominal nanoseconds of work on the nominal clock (no effect on the real or the test clock).
    pub fn spend(ns: u64) {
        NOMINAL.with(|c| {
            if let Some((o, t, cap)) = c.get() {
                c.set(Some((o, t.saturating_add(ns), cap)));
            }
        });
        #[cfg(test)]
        slow_down(ns);
    }

    /// Tests: pretend a slower (or busier) machine – every nominal nanosecond of work ([`spend`], counted on
    /// either clock) also burns `factor` real nanoseconds of CPU on this thread.
    #[cfg(test)]
    pub fn set_slowdown(factor: u32) {
        SLOW.with(|s| s.set(factor));
    }

    #[cfg(test)]
    fn slow_down(ns: u64) {
        let f = SLOW.with(|s| s.get());
        if f > 0 {
            let t = Instant::now();
            let d = Duration::from_nanos(ns.saturating_mul(f as u64));
            while t.elapsed() < d {
                std::hint::spin_loop();
            }
        }
    }

    /// Ends the nominal clock (and its wall-clock cap) when dropped; a clock already running stays.
    pub struct NominalClock(bool);

    impl Drop for NominalClock {
        fn drop(&mut self) {
            if self.0 {
                NOMINAL.with(|c| c.set(None));
                WALL_END.with(|e| e.set(None));
            }
        }
    }

    /// Run this thread's budget on the nominal clock (Q-226): a budget then ends after the same work on every
    /// machine and at every load, so the same input gives the same mesh. Every budget set while it runs also
    /// gets a wall-clock cap of `wall_cap` times its length (work the clock does not count stays bounded);
    /// a refinement stopped by that cap is counted ([`take_wall_cut`]) – the only case the mesh may differ.
    pub fn nominal_clock(wall_cap: u32) -> NominalClock {
        let fresh = NOMINAL.with(|c| {
            if c.get().is_some() {
                false
            } else {
                c.set(Some((Instant::now(), 0, wall_cap.max(1))));
                true
            }
        });
        NominalClock(fresh)
    }

    /// Time on this thread's nominal clock since it was started ([`nominal_clock`]); `None` when it does not run
    /// (the caller then uses its own clock). A start taken from the real clock would be ahead of the nominal one.
    pub fn nominal_elapsed() -> Option<Duration> {
        let (start, _, _) = NOMINAL.with(|c| c.get())?;
        Some(now().saturating_duration_since(start))
    }

    /// Budget checks on this thread that found the wall-clock cap of the nominal clock passed (and reset it);
    /// > 0 means a refinement may have stopped at a load-dependent point.
    pub fn take_wall_cut() -> usize {
        WALL_CUT.with(|c| c.replace(0))
    }

    /// Ends the test work clock when dropped.
    #[cfg(test)]
    pub struct WorkClock;

    #[cfg(test)]
    impl Drop for WorkClock {
        fn drop(&mut self) {
            WORK.with(|w| w.set(None));
        }
    }

    /// Tests: run this thread's budget on a work clock where one unit of [`work`] costs `per_unit`.
    #[cfg(test)]
    pub fn work_clock(per_unit: Duration) -> WorkClock {
        WORK.with(|w| w.set(Some((Instant::now(), per_unit, 0))));
        WorkClock
    }

    /// A deadline `d` from now on this thread's budget clock (`None` stays `None`).
    pub fn after(d: Option<Duration>) -> Option<Instant> {
        d.map(|d| now() + d)
    }

    /// Restores the previous deadline (and wall-clock cap) when dropped.
    pub struct Guard(Option<Instant>, Option<Instant>);

    impl Drop for Guard {
        fn drop(&mut self) {
            END.with(|e| e.set(self.0));
            WALL_END.with(|e| e.set(self.1));
        }
    }

    fn tighten(old: Option<Instant>, end: Option<Instant>) -> Option<Instant> {
        match (old, end) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Tighten the deadline of the current thread to `end` (an earlier deadline already set stays; `None`
    /// leaves it unchanged). `end` is on this thread's budget clock ([`now`], [`after`]); under the nominal
    /// clock the wall-clock cap is tightened to `wall_cap` times the time left as well.
    pub fn set(end: Option<Instant>) -> Guard {
        let wall = match (NOMINAL.with(|c| c.get()), end) {
            (Some((_, _, cap)), Some(e)) => {
                Some(Instant::now() + e.saturating_duration_since(now()) * cap)
            }
            _ => None,
        };
        let old_wall = WALL_END.with(|w| w.replace(tighten(w.get(), wall)));
        let old = END.with(|e| e.replace(tighten(e.get(), end)));
        Guard(old, old_wall)
    }

    /// Tighten the deadline of the current thread to the real-clock instant `end` (deadlines that are wall
    /// clock by nature, e.g. the truck worker's). Under the nominal clock it tightens the wall-clock cap only.
    pub fn set_wall(end: Option<Instant>) -> Guard {
        if is_nominal() {
            let old_wall = WALL_END.with(|w| w.replace(tighten(w.get(), end)));
            Guard(END.with(|e| e.get()), old_wall)
        } else {
            set(end)
        }
    }

    fn wall_expired() -> bool {
        let hit = WALL_END
            .with(|e| e.get())
            .is_some_and(|end| Instant::now() >= end);
        if hit {
            WALL_CUT.with(|c| c.set(c.get() + 1));
        }
        hit
    }

    /// True once the deadline of the current thread has passed.
    pub fn expired() -> bool {
        END.with(|e| e.get()).is_some_and(|end| now() >= end) || wall_expired()
    }

    /// Time left before the deadline of the current thread (`None` without one).
    pub fn remaining() -> Option<Duration> {
        if wall_expired() {
            return Some(Duration::ZERO);
        }
        END.with(|e| e.get())
            .map(|end| end.saturating_duration_since(now()))
    }

    /// Record that a refinement stopped because of the deadline.
    pub fn note_cut() {
        CUT.with(|c| c.set(c.get() + 1));
    }

    /// Number of refinements cut short on this thread (and reset it).
    pub fn take_cut() -> usize {
        CUT.with(|c| c.replace(0))
    }
}
