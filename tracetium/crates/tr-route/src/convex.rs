//! Exact convex decomposition of polygons with holes, so non-convex fixed copper (custom pads,
//! copper regions, keep-out areas) enters the router as a few exact convex
//! [`Shape::Poly`](crate::item::Shape::Poly) items instead of an enclosing box.
//!
//! Method (textbook, clean room): holes are bridged into the outer ring (a hole's rightmost
//! vertex is joined to the nearest outer vertex it sees), the resulting weakly simple ring is
//! triangulated by ear clipping (exact integer orientation tests), and triangles are merged
//! across shared diagonals while the union stays convex (greedy diagonal removal; at most 4×
//! the minimum number of convex pieces). References (title / venue / year): "Triangulation by
//! Ear Clipping" (Geometric Tools note, 2002); "Fast triangulation of simple polygons"
//! (FCT 1983).

use std::collections::HashMap;

use crate::geom::{orient, segments_intersect, simplify, Pt};

/// Twice the signed area (positive = counter-clockwise).
pub fn area2(p: &[Pt]) -> i128 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
        })
        .sum()
}

/// Clean a closed ring: no duplicate or collinear vertices, counter-clockwise if `ccw`.
fn clean_ring(ring: &[Pt], ccw: bool) -> Vec<Pt> {
    let mut v = ring.to_vec();
    v.dedup();
    while v.len() > 1 && v[0] == *v.last().unwrap() {
        v.pop();
    }
    // drop collinear vertices (cyclically)
    let mut changed = true;
    while changed && v.len() >= 3 {
        changed = false;
        let n = v.len();
        for i in 0..n {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            if orient(a, b, c) == 0 {
                v.remove(i);
                changed = true;
                break;
            }
        }
    }
    if v.len() >= 3 && (area2(&v) > 0) != ccw {
        v.reverse();
    }
    v
}

/// Point strictly inside or on triangle a, b, c (counter-clockwise).
fn in_triangle(a: Pt, b: Pt, c: Pt, p: Pt) -> bool {
    orient(a, b, p) >= 0 && orient(b, c, p) >= 0 && orient(c, a, p) >= 0
}

/// Join the holes into the outer ring with zero-width bridges (outer CCW, holes CW).
fn bridge_holes(outer: Vec<Pt>, mut holes: Vec<Vec<Pt>>) -> Vec<Pt> {
    let mut ring = outer;
    // rightmost holes first (their bridges never cross later ones' search rays)
    holes.sort_by_key(|h| std::cmp::Reverse(h.iter().map(|p| p.x).max().unwrap_or(0)));
    for (hi, hole) in holes.iter().enumerate() {
        let (mi, m) = hole
            .iter()
            .copied()
            .enumerate()
            .max_by_key(|&(i, p)| (p.x, std::cmp::Reverse(p.y), std::cmp::Reverse(i)))
            .unwrap();
        // nearest ring vertex visible from m: the bridge crosses no ring or hole edge
        let blocked = |v: Pt| {
            let n = ring.len();
            let edges = (0..n).map(|i| (ring[i], ring[(i + 1) % n])).chain(
                holes[hi..]
                    .iter()
                    .flat_map(|h| (0..h.len()).map(move |i| (h[i], h[(i + 1) % h.len()]))),
            );
            for (a, b) in edges {
                if a == v || b == v || a == m || b == m {
                    continue;
                }
                if segments_intersect(m, v, a, b) {
                    return true;
                }
            }
            false
        };
        let mut cand: Vec<(i128, usize)> = ring
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let (dx, dy) = ((v.x - m.x) as i128, (v.y - m.y) as i128);
                (dx * dx + dy * dy, i)
            })
            .collect();
        cand.sort();
        // the bridge must also leave the ring vertex into the polygon's interior
        let n = ring.len();
        let inward = |i: usize| {
            let (p, v, q) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            if orient(p, v, q) >= 0 {
                // convex vertex: m inside the angle p-v-q
                orient(v, q, m) >= 0 && orient(p, v, m) >= 0
            } else {
                // reflex vertex: anywhere outside the (outer) wedge
                !(orient(v, q, m) < 0 && orient(p, v, m) < 0)
            }
        };
        let Some(&(_, vi)) = cand
            .iter()
            .find(|&&(_, i)| inward(i) && !blocked(ring[i]))
            .or_else(|| cand.iter().find(|&&(_, i)| !blocked(ring[i])))
        else {
            continue; // degenerate hole: ignore (conservative: the hole is filled)
        };
        // ring[..=vi], m, hole from m around back to m, ring[vi], ring[vi+1..]
        let mut joined: Vec<Pt> = ring[..=vi].to_vec();
        let k = hole.len();
        joined.extend((0..=k).map(|j| hole[(mi + j) % k]));
        joined.push(ring[vi]);
        joined.extend_from_slice(&ring[vi + 1..]);
        ring = joined;
    }
    ring
}

/// Ear-clipping triangulation of a weakly simple counter-clockwise ring.
fn triangulate(ring: &[Pt]) -> Vec<[Pt; 3]> {
    let mut idx: Vec<usize> = (0..ring.len()).collect();
    let mut out = Vec::new();
    let mut guard = 0usize;
    // the scan resumes next to the last clip (typical O(n²) ear clipping)
    let mut start = 0usize;
    while idx.len() > 3 && guard < 4 * ring.len() * ring.len() + 16 {
        guard += 1;
        let n = idx.len();
        let mut clipped = false;
        for s in 0..n {
            let i = (start + s) % n;
            let (ia, ib, ic) = (idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]);
            let (a, b, c) = (ring[ia], ring[ib], ring[ic]);
            let o = orient(a, b, c);
            if o < 0 {
                continue;
            }
            if o == 0 {
                // collinear (bridge or spike): drop the middle vertex, no triangle
                idx.remove(i);
                start = i.saturating_sub(1);
                clipped = true;
                break;
            }
            let ear = idx.iter().all(|&j| {
                let p = ring[j];
                p == a || p == b || p == c || !in_triangle(a, b, c, p)
            });
            if ear {
                out.push([a, b, c]);
                idx.remove(i);
                start = i.saturating_sub(1);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // numerically stuck (self-touching input): clip the most convex vertex
            let n = idx.len();
            let i = (0..n)
                .max_by_key(|&i| {
                    orient(
                        ring[idx[(i + n - 1) % n]],
                        ring[idx[i]],
                        ring[idx[(i + 1) % n]],
                    )
                })
                .unwrap();
            let (a, b, c) = (
                ring[idx[(i + n - 1) % n]],
                ring[idx[i]],
                ring[idx[(i + 1) % n]],
            );
            if orient(a, b, c) > 0 {
                out.push([a, b, c]);
            }
            idx.remove(i);
        }
    }
    if idx.len() == 3 {
        let (a, b, c) = (ring[idx[0]], ring[idx[1]], ring[idx[2]]);
        if orient(a, b, c) > 0 {
            out.push([a, b, c]);
        }
    }
    out
}

fn is_convex(p: &[Pt]) -> bool {
    let n = p.len();
    (0..n).all(|i| orient(p[i], p[(i + 1) % n], p[(i + 2) % n]) >= 0)
}

/// Merge triangles across shared edges while the union stays convex (greedy diagonal removal).
fn merge_convex(tris: Vec<[Pt; 3]>) -> Vec<Vec<Pt>> {
    let mut polys: Vec<Option<Vec<Pt>>> = tris.into_iter().map(|t| Some(t.to_vec())).collect();
    // directed edge → polygon index
    let mut edge: HashMap<(Pt, Pt), usize> = HashMap::new();
    for (k, p) in polys.iter().enumerate() {
        let p = p.as_ref().unwrap();
        for i in 0..p.len() {
            edge.insert((p[i], p[(i + 1) % p.len()]), k);
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for k in 0..polys.len() {
            let Some(p) = polys[k].clone() else { continue };
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let Some(&o) = edge.get(&(b, a)) else {
                    continue;
                };
                if o == k {
                    continue;
                }
                let Some(q) = polys[o].clone() else { continue };
                // union: p from b around to a, then q from a around to b (exclusive)
                let j = q.iter().position(|&x| x == a).unwrap();
                let mut u: Vec<Pt> = (0..p.len()).map(|t| p[(i + 1 + t) % p.len()]).collect();
                // u = b … a; append q's vertices after a up to (excluding) b
                let m = q.len();
                for t in 1..m {
                    let v = q[(j + t) % m];
                    if v == b {
                        break;
                    }
                    u.push(v);
                }
                let mut s = u.clone();
                s.push(s[0]);
                simplify(&mut s);
                s.pop();
                if s.len() < 3 || !is_convex(&s) {
                    continue;
                }
                for poly in [&p, &q] {
                    for t in 0..poly.len() {
                        edge.remove(&(poly[t], poly[(t + 1) % poly.len()]));
                    }
                }
                for t in 0..s.len() {
                    edge.insert((s[t], s[(t + 1) % s.len()]), k);
                }
                polys[o] = None;
                polys[k] = Some(s);
                changed = true;
                break;
            }
        }
    }
    polys.into_iter().flatten().collect()
}

/// Convex pieces (counter-clockwise) whose union is exactly the polygon `outer` minus `holes`
/// (rings in any orientation, implicitly closed). Degenerate rings are skipped.
pub fn decompose(outer: &[Pt], holes: &[Vec<Pt>]) -> Vec<Vec<Pt>> {
    let outer = clean_ring(outer, true);
    if outer.len() < 3 {
        return Vec::new();
    }
    if holes.is_empty() && is_convex(&outer) {
        return vec![outer];
    }
    let holes: Vec<Vec<Pt>> = holes
        .iter()
        .map(|h| clean_ring(h, false))
        .filter(|h| h.len() >= 3)
        .collect();
    let ring = bridge_holes(outer, holes);
    merge_convex(triangulate(&ring))
}

/// Above this many vertices (outer + holes) [`decompose_large`] splits the polygon first.
pub const SPLIT_ABOVE: usize = 96;

/// [`decompose`] for polygons of any size: large inputs (poured copper with hundreds of
/// anti-pad holes) are first cut recursively by axis-parallel lines (alternating at the
/// middle of the longer bounding-box side) into parts of at most [`SPLIT_ABOVE`] vertices,
/// and every part is decomposed on its own. Bridging and ear clipping are quadratic, so this
/// turns seconds into milliseconds, and the pieces stay small (tight boxes for the spatial
/// index).
///
/// The cut points on edges are rounded to the integer grid, so when a cut happened the second
/// value is `true` and the pieces are exact only within one unit: inflate them by 1 (the
/// `r` of `Shape::Poly`) to stay conservative. Small inputs go to [`decompose`] unchanged.
pub fn decompose_large(outer: &[Pt], holes: &[Vec<Pt>]) -> (Vec<Vec<Pt>>, bool) {
    let n = outer.len() + holes.iter().map(Vec::len).sum::<usize>();
    if n <= SPLIT_ABOVE {
        return (decompose(outer, holes), false);
    }
    let outer = clean_ring(outer, true);
    if outer.len() < 3 {
        return (Vec::new(), false);
    }
    let mut rings = vec![outer];
    rings.extend(
        holes
            .iter()
            .map(|h| clean_ring(h, false))
            .filter(|h| h.len() >= 3),
    );
    let mut out = Vec::new();
    let mut cut = false;
    split_rec(rings, 0, &mut out, &mut cut);
    (out, cut)
}

/// Decompose a set of disjoint rings (outers CCW, holes CW) after splitting it while large.
fn split_rec(rings: Vec<Vec<Pt>>, depth: u32, out: &mut Vec<Vec<Pt>>, cut: &mut bool) {
    let n: usize = rings.iter().map(Vec::len).sum();
    if n > SPLIT_ABOVE && depth < 40 {
        if let Some((a, b)) = split_once(&rings) {
            *cut = true;
            split_rec(a, depth + 1, out, cut);
            split_rec(b, depth + 1, out, cut);
            return;
        }
    }
    for (o, hs) in group_rings(rings) {
        out.extend(decompose(&o, &hs));
    }
}

/// Holes to the outer that contains them (outer = positive area). A hole whose outer is not
/// found is dropped (cannot happen for valid input).
fn group_rings(rings: Vec<Vec<Pt>>) -> Vec<(Vec<Pt>, Vec<Vec<Pt>>)> {
    let (outers, holes): (Vec<_>, Vec<_>) = rings.into_iter().partition(|r| area2(r) > 0);
    let mut groups: Vec<(Vec<Pt>, Vec<Vec<Pt>>)> =
        outers.into_iter().map(|o| (o, Vec::new())).collect();
    for h in holes {
        let probe = h[0];
        let k = if groups.len() == 1 {
            Some(0)
        } else {
            groups.iter().position(|(o, _)| point_in_ring(o, probe))
        };
        if let Some(k) = k {
            groups[k].1.push(h);
        }
    }
    groups
}

/// Even-odd point-in-ring test (points on the boundary count either way).
fn point_in_ring(r: &[Pt], p: Pt) -> bool {
    let n = r.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (r[i], r[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            // x of the edge at p.y, compared exactly: p.x < a.x + (p.y-a.y)(b.x-a.x)/(b.y-a.y)
            let lhs = (p.x - a.x) as i128 * (b.y - a.y) as i128;
            let rhs = (p.y - a.y) as i128 * (b.x - a.x) as i128;
            if (b.y > a.y && lhs < rhs) || (b.y < a.y && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Cut the rings along the middle of the longer bounding-box side; `None` if no cut line
/// separates anything or the crossings are degenerate.
/// Left / lower and right / upper rings of a cut.
type Halves = (Vec<Vec<Pt>>, Vec<Vec<Pt>>);

fn split_once(rings: &[Vec<Pt>]) -> Option<Halves> {
    let (mut x0, mut x1, mut y0, mut y1) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    for p in rings.iter().flatten() {
        x0 = x0.min(p.x);
        x1 = x1.max(p.x);
        y0 = y0.min(p.y);
        y1 = y1.max(p.y);
    }
    if x1 - x0 >= y1 - y0 {
        split_vertical(rings, x0, x1)
    } else {
        // rotate by -90° ((x, y) -> (y, -x), orientation kept), cut, rotate back
        let rot: Vec<Vec<Pt>> = rings
            .iter()
            .map(|r| r.iter().map(|p| Pt::new(p.y, -p.x)).collect())
            .collect();
        let back = |v: Vec<Vec<Pt>>| -> Vec<Vec<Pt>> {
            v.into_iter()
                .map(|r| r.into_iter().map(|p| Pt::new(-p.y, p.x)).collect())
                .collect()
        };
        let (a, b) = split_vertical(&rot, y0, y1)?;
        Some((back(a), back(b)))
    }
}

/// Crossing of a ring edge with the cut line.
struct Crossing {
    /// Ring index and index of the edge's first vertex.
    ring: usize,
    edge: usize,
    /// Exact y as a fraction (num / den, den > 0) for ordering, and the rounded point.
    num: i128,
    den: i128,
    at: Pt,
    /// The edge goes towards +x (bottom of an interior interval on the line).
    up: bool,
}

/// Cut along x = c (c between x0 and x1, on no vertex) into the left and right parts.
fn split_vertical(rings: &[Vec<Pt>], x0: i64, x1: i64) -> Option<Halves> {
    if x1 - x0 < 4 {
        return None;
    }
    let mut c = x0 + (x1 - x0) / 2;
    let xs: std::collections::BTreeSet<i64> = rings.iter().flatten().map(|p| p.x).collect();
    while xs.contains(&c) {
        c += 1;
    }
    if c >= x1 {
        return None;
    }
    let mut cr: Vec<Crossing> = Vec::new();
    for (ri, r) in rings.iter().enumerate() {
        let n = r.len();
        for i in 0..n {
            let (p, q) = (r[i], r[(i + 1) % n]);
            if (p.x < c) == (q.x < c) {
                continue;
            }
            // y = p.y + (q.y - p.y)(c - p.x)/(q.x - p.x)
            let (dx, dy) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
            let (mut num, mut den) = (p.y as i128 * dx + dy * (c - p.x) as i128, dx);
            if den < 0 {
                num = -num;
                den = -den;
            }
            let y = (num as f64 / den as f64).round() as i64;
            cr.push(Crossing {
                ring: ri,
                edge: i,
                num,
                den,
                at: Pt::new(c, y),
                up: q.x > p.x,
            });
        }
    }
    let mut order: Vec<usize> = (0..cr.len()).collect();
    order.sort_by(|&a, &b| {
        (cr[a].num * cr[b].den)
            .cmp(&(cr[b].num * cr[a].den))
            .then(a.cmp(&b))
    });
    // interior intervals: bottom (+x) then top (-x), alternating
    let mut partner = vec![usize::MAX; cr.len()];
    for pair in order.chunks(2) {
        let [b, t] = pair else { return None };
        if !cr[*b].up || cr[*t].up {
            return None;
        }
        partner[*b] = *t;
        partner[*t] = *b;
    }
    // per ring: crossings in edge order → chains between consecutive crossings
    let mut by_ring: Vec<Vec<usize>> = vec![Vec::new(); rings.len()];
    for (k, x) in cr.iter().enumerate() {
        by_ring[x.ring].push(k);
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    // chain starting at crossing k: its point, the vertices after it, up to the next crossing
    let mut chain_of: Vec<Vec<Pt>> = vec![Vec::new(); cr.len()];
    let mut next_of = vec![usize::MAX; cr.len()];
    for (ri, ks) in by_ring.iter().enumerate() {
        let r = &rings[ri];
        if ks.is_empty() {
            if r[0].x < c {
                left.push(r.clone());
            } else {
                right.push(r.clone());
            }
            continue;
        }
        let n = r.len();
        for (j, &k) in ks.iter().enumerate() {
            let k2 = ks[(j + 1) % ks.len()];
            let mut ch = vec![cr[k].at];
            let (e1, e2) = (cr[k].edge, cr[k2].edge);
            let mut v = (e1 + 1) % n;
            loop {
                ch.push(r[v]);
                if v == e2 {
                    break;
                }
                v = (v + 1) % n;
            }
            ch.push(cr[k2].at);
            chain_of[k] = ch;
            next_of[k] = k2;
        }
    }
    // a chain starting at a top crossing (-x) runs on the left; at a bottom (+x) on the right.
    // Left: chain ends at a bottom → line up to its top partner → next left chain.
    // Right: chain ends at a top → line down to its bottom partner → next right chain.
    let mut used = vec![false; cr.len()];
    for s in 0..cr.len() {
        if used[s] {
            continue;
        }
        let mut ring: Vec<Pt> = Vec::new();
        let mut k = s;
        let mut guard = 0;
        while !used[k] {
            guard += 1;
            if guard > cr.len() + 1 {
                return None;
            }
            used[k] = true;
            ring.extend_from_slice(&chain_of[k]);
            let end = next_of[k];
            k = partner[end];
        }
        if k != s {
            return None;
        }
        let ring = clean_ring(&ring, true);
        let ring = if ring.len() >= 3 { ring } else { continue };
        // orientation: keep the traversal's own sign (outers stay CCW, holes CW)
        let mut raw = Vec::new();
        let mut k = s;
        loop {
            raw.extend_from_slice(&chain_of[k]);
            k = partner[next_of[k]];
            if k == s {
                break;
            }
        }
        let ring = if area2(&raw) > 0 {
            ring
        } else {
            ring.into_iter().rev().collect()
        };
        if cr[s].up {
            right.push(ring);
        } else {
            left.push(ring);
        }
    }
    if left.is_empty() || right.is_empty() {
        return None;
    }
    Some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> Pt {
        Pt::new(x, y)
    }

    #[test]
    fn l_shape_gives_two_pieces() {
        let l = [p(0, 0), p(20, 0), p(20, 10), p(10, 10), p(10, 20), p(0, 20)];
        let v = decompose(&l, &[]);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v.iter().all(|q| is_convex(q)));
        let a: i128 = v.iter().map(|q| area2(q)).sum();
        assert_eq!(a, area2(&l));
    }

    #[test]
    fn square_with_hole_covers_the_ring_only() {
        let o = [p(0, 0), p(30, 0), p(30, 30), p(0, 30)];
        let h = vec![p(10, 10), p(20, 10), p(20, 20), p(10, 20)];
        let v = decompose(&o, std::slice::from_ref(&h));
        assert!(v.iter().all(|q| is_convex(q) && area2(q) > 0));
        let a: i128 = v.iter().map(|q| area2(q)).sum();
        assert_eq!(a, area2(&o) - area2(&h));
    }
}
