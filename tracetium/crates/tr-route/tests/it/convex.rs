//! Convex decomposition property test: random star-shaped polygons (with and without holes)
//! split into convex pieces whose areas add up exactly and whose union matches the polygon at
//! random sample points.

use crate::perf;
use tr_route::convex::{area2, decompose, decompose_large};
use tr_route::gen::Rng;
use tr_route::geom::{dist_point_seg, orient, Pt};

fn star(rng: &mut Rng, c: Pt, n: usize, rmin: i64, rmax: i64) -> Vec<Pt> {
    (0..n)
        .map(|i| {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            let r = rng.range(rmin, rmax) as f64;
            Pt::new(c.x + (r * a.cos()) as i64, c.y + (r * a.sin()) as i64)
        })
        .collect()
}

fn inside(poly: &[Pt], q: Pt) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.y > q.y) != (b.y > q.y) {
            let o = orient(a, b, q);
            if (b.y > a.y) == (o > 0) {
                c = !c;
            }
        }
    }
    c
}

fn near_edge(poly: &[Pt], q: Pt, d: f64) -> bool {
    let n = poly.len();
    (0..n).any(|i| dist_point_seg(q, poly[i], poly[(i + 1) % n]) < d)
}

fn convex_ccw(p: &[Pt]) -> bool {
    let n = p.len();
    n >= 3 && (0..n).all(|i| orient(p[i], p[(i + 1) % n], p[(i + 2) % n]) >= 0) && area2(p) > 0
}

#[test]
fn random_polygons_decompose_exactly() {
    let mut rng = Rng::new(7);
    let mut pieces_total = 0;
    for case in 0..300 {
        let c = Pt::new(0, 0);
        let n = 5 + (rng.next_u64() % 40) as usize;
        let outer = star(&mut rng, c, n, 40_000, 100_000);
        // holes: up to 2 small stars well inside the inner radius
        let nh = (rng.next_u64() % 3) as usize;
        let holes: Vec<Vec<Pt>> = (0..nh)
            .map(|k| {
                let hc = Pt::new(if k == 0 { -12_000 } else { 12_000 }, 0);
                let hn = 4 + (rng.next_u64() % 6) as usize;
                let mut h = star(&mut rng, hc, hn, 3_000, 9_000);
                if case % 2 == 0 {
                    h.reverse();
                }
                h
            })
            .collect();
        let v = decompose(&outer, &holes);
        pieces_total += v.len();
        for q in &v {
            assert!(convex_ccw(q), "case {case}: piece not convex/ccw {q:?}");
        }
        let want = area2(&outer).abs() - holes.iter().map(|h| area2(h).abs()).sum::<i128>();
        let got: i128 = v.iter().map(|q| area2(q)).sum();
        assert_eq!(got, want, "case {case}: area");
        for _ in 0..200 {
            let q = Pt::new(rng.range(-100_000, 100_000), rng.range(-100_000, 100_000));
            if near_edge(&outer, q, 50.0) || holes.iter().any(|h| near_edge(h, q, 50.0)) {
                continue;
            }
            let truth = inside(&outer, q) && !holes.iter().any(|h| inside(h, q));
            let got = v.iter().any(|p| inside(p, q));
            assert_eq!(truth, got, "case {case}: point {q:?}");
        }
        // greedy diagonal removal: at most 4× the reflex-vertex lower bound + 1, plus 2 per hole
        let reflex = (0..outer.len())
            .filter(|&i| {
                let m = outer.len();
                let o = if area2(&outer) > 0 { 1 } else { -1 };
                orient(outer[i], outer[(i + 1) % m], outer[(i + 2) % m]) * o < 0
            })
            .count();
        assert!(
            v.len() <= 4 * (reflex + 1) + 4 * nh + 4,
            "case {case}: {} pieces for {reflex} reflex vertices",
            v.len()
        );
    }
    eprintln!("300 polygons, {pieces_total} convex pieces");
}

#[test]
fn timing_large_polygon_is_fast() {
    let mut rng = Rng::new(3);
    let outer = star(&mut rng, Pt::new(0, 0), 1500, 400_000, 1_000_000);
    let t0 = std::time::Instant::now();
    let v = decompose(&outer, &[]);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let got: i128 = v.iter().map(|q| area2(q)).sum();
    assert_eq!(got, area2(&outer).abs());
    eprintln!("1500-vertex star: {} pieces in {ms:.1} ms", v.len());
    if !cfg!(debug_assertions) {
        assert!(ms < perf::slacked(500.0), "{ms:.1} ms");
    }
}

/// A pour-like polygon: a star-shaped outer ring with a grid of small star holes (anti-pads),
/// up to ~6000 vertices. `decompose_large` must cover exactly the same area within the
/// rounding of its cut points (≤ 1 unit per cut edge), pieces convex, fast.
fn pour(rng: &mut Rng, holes_per_side: i64, hole_n: usize) -> (Vec<Pt>, Vec<Vec<Pt>>) {
    let outer = star(rng, Pt::new(0, 0), 200, 900_000, 1_000_000);
    let mut holes = Vec::new();
    let step = 1_100_000 / holes_per_side;
    for i in 0..holes_per_side {
        for j in 0..holes_per_side {
            let c = Pt::new(
                -550_000 + i * step + step / 2,
                -550_000 + j * step + step / 2,
            );
            let mut h = star(rng, c, hole_n, step / 6, step / 3);
            if (i + j) % 2 == 0 {
                h.reverse();
            }
            holes.push(h);
        }
    }
    (outer, holes)
}

#[test]
fn timing_large_pour_splits_exactly_and_fast() {
    let mut rng = Rng::new(21);
    for (k, (hps, hn)) in [(4, 7), (10, 12), (20, 14)].into_iter().enumerate() {
        let (outer, holes) = pour(&mut rng, hps, hn);
        let nv = outer.len() + holes.iter().map(Vec::len).sum::<usize>();
        let t0 = std::time::Instant::now();
        let (v, cut) = decompose_large(&outer, &holes);
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        assert!(cut, "case {k}: not split");
        for q in &v {
            assert!(convex_ccw(q), "case {k}: piece not convex/ccw");
        }
        let want = area2(&outer).abs() - holes.iter().map(|h| area2(h).abs()).sum::<i128>();
        let got: i128 = v.iter().map(|q| area2(q)).sum();
        // rounding: each cut point moves ≤ 0.5 unit along a cut line of length ≤ 2e6
        let tol = (v.len() as i128 + 1) * 8_000_000;
        assert!((got - want).abs() <= tol, "case {k}: area {got} vs {want}");
        let mut checked = 0;
        for _ in 0..4000 {
            let q = Pt::new(
                rng.range(-1_000_000, 1_000_000),
                rng.range(-1_000_000, 1_000_000),
            );
            if near_edge(&outer, q, 5.0) || holes.iter().any(|h| near_edge(h, q, 5.0)) {
                continue;
            }
            // points on a cut line belong to two pieces or (rounded) to none: skip ±2 units
            let on_cut = v.iter().any(|p| near_edge(p, q, 2.0));
            if on_cut {
                continue;
            }
            let truth = inside(&outer, q) && !holes.iter().any(|h| inside(h, q));
            let got = v.iter().any(|p| inside(p, q));
            assert_eq!(truth, got, "case {k}: point {q:?}");
            checked += 1;
        }
        assert!(checked > 3000);
        // small boxes: no piece spans more than half the polygon (the index stays local)
        let wide = v
            .iter()
            .filter(|p| {
                let (a, b) = p
                    .iter()
                    .fold((i64::MAX, i64::MIN), |(a, b), q| (a.min(q.x), b.max(q.x)));
                b - a > 1_000_000
            })
            .count();
        eprintln!(
            "pour {k}: {nv} vertices, {} holes -> {} pieces in {ms:.1} ms, {wide} wide",
            holes.len(),
            v.len()
        );
        assert_eq!(wide, 0, "case {k}: wide pieces");
        if !cfg!(debug_assertions) {
            assert!(ms < perf::slacked(200.0), "case {k}: {ms:.1} ms");
        }
    }
}
