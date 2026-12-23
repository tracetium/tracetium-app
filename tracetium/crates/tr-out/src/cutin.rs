//! Cut-ins: turn a polygon with holes into one weakly simple contour (Gerber spec 4.10.3 – "cut-ins" are the
//! recommended way to express holes in a region; clear polarity would also erase objects drawn earlier).
//!
//! Algorithm (hole bridging as in Eberly, "Triangulation by Ear Clipping", 2002 §3, simplified): holes are processed
//! by descending maximum x. From the hole's rightmost vertex `M` a ray in +x is cast; the nearest hit on the current
//! contour (a vertex or a proper edge crossing, split there) is joined to `M` by a two-way bridge. Because every
//! unprocessed hole lies entirely at x ≤ M.x, the bridge never crosses another hole, and because the hit is the
//! nearest one, it never crosses the contour. Outer is made CCW and holes CW, so the joined contour is weakly simple.
//!
//! Integer arithmetic on nm (i128 for products); a split point is rounded to the nearest nm on the ray line, which
//! moves it off the original edge by < 1 nm.

use crate::geom::{Nm, Pt};

fn area2(c: &[Pt]) -> i128 {
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % n]);
            a.x as i128 * b.y as i128 - a.y as i128 * b.x as i128
        })
        .sum()
}

fn cross(o: Pt, a: Pt, b: Pt) -> i128 {
    (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128
}

/// Does direction −x (back towards the hole) leave vertex `i` of `c` (CCW contour) into the interior wedge?
fn ray_in_wedge(c: &[Pt], i: usize) -> bool {
    let n = c.len();
    let (p, v, q) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
    let r = Pt::new(v.x - 1, v.y);
    // Interior of a CCW contour is to the left of v→q and of p→v.
    let convex = cross(p, v, q) >= 0;
    let left_of_out = cross(v, q, r) > 0; // r strictly left of v→q
    let left_of_in = cross(p, v, r) > 0; // r strictly left of p→v
    if convex {
        left_of_out && left_of_in
    } else {
        left_of_out || left_of_in
    }
}

/// Join `holes` into `outer`. Degenerate holes (< 3 points) are dropped.
pub fn cut_in(outer: &[Pt], holes: &[Vec<Pt>]) -> Vec<Pt> {
    let mut c: Vec<Pt> = outer.to_vec();
    if area2(&c) < 0 {
        c.reverse();
    }
    let mut hs: Vec<Vec<Pt>> = holes.iter().filter(|h| h.len() >= 3).cloned().collect();
    for h in &mut hs {
        if area2(h) > 0 {
            h.reverse();
        }
    }
    let maxx = |h: &Vec<Pt>| h.iter().map(|p| p.x).max().unwrap_or(Nm::MIN);
    hs.sort_by_key(|h| std::cmp::Reverse(maxx(h)));

    for h in hs {
        // Rightmost vertex (lowest y among ties for determinism).
        let mi = (0..h.len())
            .max_by_key(|&i| (h[i].x, std::cmp::Reverse(h[i].y)))
            .expect("non-empty");
        let m = h[mi];
        // Nearest hit along +x: (x as rational num/den, kind)
        let n = c.len();
        let mut best: Option<(i128, i128, usize, bool)> = None; // (num, den, index, is_vertex)
        let better = |num: i128, den: i128, b: &Option<(i128, i128, usize, bool)>| match b {
            None => true,
            Some((bn, bd, _, _)) => num * bd < bn * den,
        };
        for i in 0..n {
            let v = c[i];
            if v.y == m.y && v.x > m.x && better(v.x as i128, 1, &best) && ray_in_wedge(&c, i) {
                best = Some((v.x as i128, 1, i, true));
            }
            let w = c[(i + 1) % n];
            if (v.y < m.y && w.y > m.y) || (v.y > m.y && w.y < m.y) {
                // x = v.x + (m.y - v.y) * (w.x - v.x) / (w.y - v.y)
                let den = (w.y - v.y) as i128;
                let num = v.x as i128 * den + (m.y - v.y) as i128 * (w.x - v.x) as i128;
                let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
                if num > m.x as i128 * den && better(num, den, &best) {
                    best = Some((num, den, i, false));
                }
            }
        }
        let Some((num, den, i, is_vertex)) = best else {
            // Hole not inside the contour (bad input): keep the outer only.
            continue;
        };
        let (at, ip) = if is_vertex {
            (i, c[i])
        } else {
            // Round num/den to nearest integer (den > 0).
            let x = if num >= 0 {
                (2 * num + den) / (2 * den)
            } else {
                -((-2 * num + den) / (2 * den))
            } as Nm;
            let p = Pt::new(x, m.y);
            c.insert(i + 1, p);
            (i + 1, p)
        };
        // c[..=at], M, hole from M around back to M, I(again), c[at+1..]
        let mut joined = Vec::with_capacity(c.len() + h.len() + 3);
        joined.extend_from_slice(&c[..=at]);
        for k in 0..=h.len() {
            joined.push(h[(mi + k) % h.len()]);
        }
        joined.push(ip);
        joined.extend_from_slice(&c[at + 1..]);
        c = joined;
    }
    c
}

/// Even-odd point-in-polygon on a set of contours (test helper, also used by the region self-check).
pub fn inside(contours: &[&[Pt]], x: f64, y: f64) -> bool {
    let mut odd = false;
    for c in contours {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let (ay, by) = (a.y as f64, b.y as f64);
            if (ay > y) != (by > y) {
                let xi = a.x as f64 + (y - ay) * (b.x - a.x) as f64 / (by - ay);
                if x < xi {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// The inverse of [`cut_in`] for formats that carry holes as their own contours (ODB++ `OB … H`, like RefEDA's export):
/// split a weakly simple contour at every two-way bridge (an edge `a→b` that comes back later as `b→a`, arcs never
/// count as bridges) into its loops. Returns the loops with the largest-area one (the outer) first, the others (holes)
/// after it in contour order; loops without area (a bridge to nothing) are dropped. A contour without bridges comes back
/// unchanged as the only loop. Works on any vertex type through `pt` / `straight` (straight = the edge from this vertex
/// to the next is a line).
pub fn uncut<V: Clone>(
    c: &[V],
    pt: impl Fn(&V) -> Pt,
    straight: impl Fn(&V) -> bool,
) -> Vec<Vec<V>> {
    let mut done: Vec<Vec<V>> = Vec::new();
    let mut todo: Vec<Vec<V>> = vec![c.to_vec()];
    while let Some(v) = todo.pop() {
        let n = v.len();
        let mut found = None;
        if n >= 4 {
            let mut edges: std::collections::HashMap<(Pt, Pt), usize> =
                std::collections::HashMap::new();
            for k in 0..n {
                if straight(&v[k]) {
                    edges.entry((pt(&v[k]), pt(&v[(k + 1) % n]))).or_insert(k);
                }
            }
            for k in 0..n {
                if !straight(&v[k]) {
                    continue;
                }
                let (a, b) = (pt(&v[k]), pt(&v[(k + 1) % n]));
                if a == b {
                    continue;
                }
                if let Some(&j) = edges.get(&(b, a)) {
                    if j > k {
                        found = Some((k, j));
                        break;
                    }
                }
            }
        }
        match found {
            // edge i: v[i] → v[i+1], edge j: v[j] → v[j+1] = v[i+1] → v[i]
            Some((i, j)) => {
                let inner: Vec<V> = v[i + 1..j].to_vec();
                let mut rest: Vec<V> = v[..=i].to_vec();
                rest.extend_from_slice(&v[(j + 2).min(n)..]);
                if j + 1 == n {
                    // edge j closes the contour (v[j+1] = v[0] = v[i+1]): v[0] is the bridge end, drop it once
                    rest.remove(0);
                }
                todo.push(inner);
                todo.push(rest);
            }
            None => {
                let pts: Vec<Pt> = v.iter().map(&pt).collect();
                if pts.len() >= 3 && area2(&pts) != 0 {
                    done.push(v);
                }
            }
        }
    }
    let area = |l: &Vec<V>| area2(&l.iter().map(&pt).collect::<Vec<_>>()).abs();
    if let Some(k) = (0..done.len()).max_by_key(|&k| area(&done[k])) {
        let outer = done.remove(k);
        done.insert(0, outer);
    }
    done
}

#[cfg(test)]
mod t {
    use super::*;

    fn sq(x: Nm, y: Nm, s: Nm) -> Vec<Pt> {
        vec![
            Pt::new(x, y),
            Pt::new(x + s, y),
            Pt::new(x + s, y + s),
            Pt::new(x, y + s),
        ]
    }

    fn check(outer: &[Pt], holes: &[Vec<Pt>], seed: u64) {
        let j = cut_in(outer, holes);
        let mut all: Vec<&[Pt]> = vec![outer];
        all.extend(holes.iter().map(|h| h.as_slice()));
        let mut r = crate::synth::Rng::new(seed);
        let (mut x0, mut y0, mut x1, mut y1) = (Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN);
        for p in outer {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        for _ in 0..4000 {
            // Off-grid sample points (never on an edge / bridge).
            let x = r.range(x0 - 10, x1 + 10) as f64 + 0.37;
            let y = r.range(y0 - 10, y1 + 10) as f64 + 0.61;
            assert_eq!(
                inside(&[&j], x, y),
                inside(&all, x, y),
                "point {x},{y} differs"
            );
        }
        // Every hole adds its vertices + M again + I again (+ at most one split point).
        let min = outer.len() + holes.iter().map(|h| h.len() + 2).sum::<usize>();
        assert!(j.len() >= min && j.len() <= min + holes.len());
    }

    #[test]
    fn one_hole() {
        let o = sq(0, 0, 100);
        let h = sq(30, 30, 20);
        let j = cut_in(&o, std::slice::from_ref(&h));
        // outer 4 + split 1 + hole 4 + M again + I again
        assert_eq!(j.len(), 4 + 1 + 4 + 1 + 1);
        assert_eq!(area2(&j), area2(&o) - area2(&h));
        check(&o, &[h], 1);
    }

    #[test]
    fn many_holes_any_order_and_orientation() {
        let mut o = sq(0, 0, 1000);
        o.reverse(); // CW outer
        let mut holes = Vec::new();
        for i in 0..5 {
            for k in 0..4 {
                let mut h = sq(50 + i * 190, 60 + k * 230, 90);
                if (i + k) % 2 == 0 {
                    h.reverse();
                }
                holes.push(h);
            }
        }
        // Same-y rightmost vertices hit hole vertices of earlier bridges (vertex-hit path).
        check(&o, &holes, 2);
    }

    #[test]
    fn concave_outer_and_triangle_holes() {
        let o = vec![
            Pt::new(0, 0),
            Pt::new(1000, 0),
            Pt::new(1000, 1000),
            Pt::new(500, 400),
            Pt::new(0, 1000),
        ];
        let holes = vec![
            vec![Pt::new(100, 100), Pt::new(300, 120), Pt::new(150, 300)],
            vec![Pt::new(700, 100), Pt::new(900, 150), Pt::new(800, 500)],
            vec![Pt::new(400, 100), Pt::new(450, 100), Pt::new(450, 150)],
        ];
        check(&o, &holes, 3);
    }

    #[test]
    fn uncut_restores_outer_and_holes() {
        let outer = sq(0, 0, 100);
        let holes = vec![sq(10, 10, 20), sq(60, 60, 20), sq(60, 10, 20)];
        let c = cut_in(&outer, &holes);
        let loops = uncut(&c, |p| *p, |_| true);
        assert_eq!(loops.len(), 4, "{loops:?}");
        assert_eq!(area2(&loops[0]).abs(), 2 * 100 * 100);
        let mut ha: Vec<i128> = loops[1..].iter().map(|l| area2(l).abs()).collect();
        ha.sort();
        assert_eq!(ha, vec![800, 800, 800]);
        for l in &loops[1..] {
            let mut a = l.clone();
            a.sort();
            assert!(
                holes.iter().any(|h| {
                    let mut b = h.clone();
                    b.sort();
                    a == b
                }),
                "{l:?}"
            );
        }
    }

    #[test]
    fn uncut_keeps_a_plain_contour() {
        let c = sq(0, 0, 50);
        assert_eq!(uncut(&c, |p| *p, |_| true), vec![c.clone()]);
        // an arc edge is never a bridge
        let loops = uncut(
            &cut_in(&sq(0, 0, 100), &[sq(40, 40, 10)]),
            |p| *p,
            |_| false,
        );
        assert_eq!(loops.len(), 1);
    }
}
