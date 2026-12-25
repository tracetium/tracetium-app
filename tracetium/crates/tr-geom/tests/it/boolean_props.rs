//! Property tests of the boolean / offset layer (`tr_geom::boolean`) on random
//! and deliberately degenerate inputs, against brute-force oracles.
//!
//! Inputs are built directly on the boolean grid (1 nm, i32): rectangles,
//! random star polygons in either orientation, rectangles with holes,
//! self-intersecting bow-ties, and every input may carry duplicate vertices,
//! collinear mid-points, zero-area spikes and edges that touch the other
//! operand exactly. Input semantics = non-zero winding (what `union` /
//! `difference` / `intersection` / `xor` use).
//!
//! Checked:
//! * no panic, results are valid: every sample point has winding 0 or 1 in
//!   the result (outer rings CCW, holes CW, no overlaps);
//! * point membership: for sample points farther than [`EDGE_EPS`] from every
//!   input and output edge, `p ∈ op(A, B)` ⇔ `op(p ∈ A, p ∈ B)`;
//! * area identities: |A∪B| + |A∩B| = |A| + |B|, |A∖B| = |A| − |A∩B|,
//!   |A⊕B| = |A∪B| − |A∩B| within a vertex-rounding tolerance;
//! * offsets: round inflate ⊇ A, deflate ⊆ A, bevel ⊆ round ⊆ miter; every
//!   vertex of a round offset by d lies at distance d from A's boundary
//!   (−chord tolerance, ± rounding) – i.e. the result is the Minkowski
//!   boundary, not just "something bigger".

use tr_geom::boolean::{self, area, Join, Shapes, GRID, IP};
use tr_geom::shape::Coord;
use tr_geom::synth::Rng;

/// Points closer than this (grid units) to any edge are not classified:
/// overlay vertices are rounded to the grid.
const EDGE_EPS: f64 = 4.0;

/// Vertex rounding slack (grid units) for distance bands: input and output
/// vertices are each rounded by <= 0.71.
const RND: f64 = 3.0;

/// Miter / bevel vertices are line–line intersections of the offset edges
/// computed by the overlay engine from rounded vertices; at very acute corners
/// they land a few nm short of d (measured: see the test's printed worst case).
/// Miter joins are only used for opening / edge pull-back, never for clearance.
const MITER_RND: f64 = 30.0;

fn p(x: i64, y: i64) -> IP {
    IP::new(x as i32, y as i32)
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<IP> {
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

/// Degrade a ring without changing its point set: duplicate vertices,
/// collinear mid-points, zero-area spikes (out and back along a line).
fn degrade(r: &mut Rng, ring: Vec<IP>) -> Vec<IP> {
    let mut out = Vec::with_capacity(ring.len() * 2);
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        out.push(a);
        if r.chance(0.15) {
            out.push(a); // duplicate
        }
        if r.chance(0.2) && (b.x - a.x) % 2 == 0 && (b.y - a.y) % 2 == 0 {
            out.push(p(((a.x + b.x) / 2) as i64, ((a.y + b.y) / 2) as i64)); // collinear
        }
        if r.chance(0.1) {
            // spike: out to a point and straight back
            let s = p(
                a.x as i64 + r.range(-200_000, 200_000),
                a.y as i64 + r.range(-200_000, 200_000),
            );
            out.push(s);
            out.push(a);
        }
    }
    out
}

fn star(r: &mut Rng, cx: i64, cy: i64, rmax: i64) -> Vec<IP> {
    let n = r.range(3, 14) as usize;
    let mut angs: Vec<f64> = (0..n)
        .map(|_| r.range(0, 1_000_000) as f64 / 1e6 * std::f64::consts::TAU)
        .collect();
    angs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    angs.dedup();
    let mut ring: Vec<IP> = angs
        .iter()
        .map(|&a| {
            let rr = r.range(rmax / 5, rmax) as f64;
            p(
                cx + (rr * a.cos()).round() as i64,
                cy + (rr * a.sin()).round() as i64,
            )
        })
        .collect();
    if r.chance(0.5) {
        ring.reverse();
    }
    ring
}

/// One random operand: 1–3 shapes, each one contour list (non-zero winding).
fn operand(r: &mut Rng) -> Shapes {
    let k = r.range(1, 3);
    let mut out = Shapes::new();
    // operands share a 2 mm × 2 mm field (2e6 grid units), on a coarse grid
    // half of the time so edges coincide / touch exactly
    let snap = |r: &mut Rng, v: i64| {
        if r.chance(0.5) {
            v / 250_000 * 250_000
        } else {
            v
        }
    };
    for _ in 0..k {
        let v = r.range(-1_000_000, 800_000);
        let x0 = snap(r, v);
        let v = r.range(-1_000_000, 800_000);
        let y0 = snap(r, v);
        let v = r.range(250_000, 1_000_000);
        let w = snap(r, v).max(250_000);
        let v = r.range(250_000, 1_000_000);
        let h = snap(r, v).max(250_000);
        let shape: Vec<Vec<IP>> = match r.range(0, 4) {
            0 => vec![rect(x0, y0, x0 + w, y0 + h)],
            1 => vec![star(r, x0 + w / 2, y0 + h / 2, w.max(h) / 2)],
            2 => {
                // rect with a hole (hole reversed)
                let mut hole = rect(x0 + w / 4, y0 + h / 4, x0 + 3 * w / 4, y0 + 3 * h / 4);
                hole.reverse();
                vec![rect(x0, y0, x0 + w, y0 + h), hole]
            }
            3 => {
                // bow-tie (self-intersecting; lobes of opposite winding)
                vec![vec![
                    p(x0, y0),
                    p(x0 + w, y0 + h),
                    p(x0 + w, y0),
                    p(x0, y0 + h),
                ]]
            }
            _ => vec![rect(x0, y0, x0 + w, y0 + w)], // square, may touch others
        };
        out.push(shape.into_iter().map(|c| degrade(r, c)).collect());
    }
    out
}

/// Winding number of `q` over every contour of every shape.
fn winding(s: &Shapes, q: (f64, f64)) -> i32 {
    let mut w = 0;
    for shape in s {
        for c in shape {
            let n = c.len();
            for i in 0..n {
                let (a, b) = (c[i], c[(i + 1) % n]);
                let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
                let side = (bx - ax) * (q.1 - ay) - (q.0 - ax) * (by - ay);
                if ay <= q.1 {
                    if by > q.1 && side > 0.0 {
                        w += 1;
                    }
                } else if by <= q.1 && side < 0.0 {
                    w -= 1;
                }
            }
        }
    }
    w
}

fn seg_dist(q: (f64, f64), a: IP, b: IP) -> f64 {
    let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((q.0 - ax) * dx + (q.1 - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    let (px, py) = (ax + t * dx, ay + t * dy);
    ((q.0 - px).powi(2) + (q.1 - py).powi(2)).sqrt()
}

fn edge_dist(s: &Shapes, q: (f64, f64)) -> f64 {
    let mut d = f64::INFINITY;
    for shape in s {
        for c in shape {
            for i in 0..c.len() {
                d = d.min(seg_dist(q, c[i], c[(i + 1) % c.len()]));
            }
        }
    }
    d
}

fn perimeter(s: &Shapes) -> f64 {
    let mut l = 0.0;
    for shape in s {
        for c in shape {
            for i in 0..c.len() {
                let (a, b) = (c[i], c[(i + 1) % c.len()]);
                l += (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
            }
        }
    }
    l
}

/// Area in grid units².
fn ga(s: &Shapes) -> f64 {
    area(s) / (GRID as f64 * GRID as f64)
}

/// Non-zero-winding union of one operand = its point set as valid shapes.
fn solid(s: &Shapes) -> Shapes {
    boolean::union_all(std::iter::once(s))
}

fn assert_valid(name: &str, s: &Shapes, samples: &[(f64, f64)]) {
    for &q in samples {
        let w = winding(s, q);
        assert!(
            w == 0 || w == 1,
            "{name}: winding {w} at {q:?} – result overlaps itself or is mis-oriented"
        );
    }
    for shape in s {
        assert!(
            !shape.is_empty() && shape[0].len() >= 3,
            "{name}: empty contour"
        );
    }
}

#[test]
fn booleans_match_pointwise_oracle_and_area_identities() {
    let mut r = Rng::new(0xB001);
    let mut classified = 0usize;
    for case in 0..250 {
        let a = operand(&mut r);
        let b = operand(&mut r);
        let u = boolean::union(&a, &b);
        let i = boolean::intersection(&a, &b);
        let d = boolean::difference(&a, &b);
        let x = boolean::xor(&a, &b);
        let samples: Vec<(f64, f64)> = (0..300)
            .map(|_| {
                (
                    r.range(-1_300_000, 2_100_000) as f64 + 0.37,
                    r.range(-1_300_000, 2_100_000) as f64 + 0.61,
                )
            })
            .collect();
        for (name, s) in [
            ("union", &u),
            ("intersection", &i),
            ("difference", &d),
            ("xor", &x),
        ] {
            assert_valid(&format!("case {case} {name}"), s, &samples);
        }
        for &q in &samples {
            let near = [&a, &b, &u, &i, &d, &x]
                .iter()
                .map(|s| edge_dist(s, q))
                .fold(f64::INFINITY, f64::min);
            if near < EDGE_EPS {
                continue;
            }
            classified += 1;
            let (ia, ib) = (winding(&a, q) != 0, winding(&b, q) != 0);
            assert_eq!(winding(&u, q) != 0, ia || ib, "case {case} union at {q:?}");
            assert_eq!(
                winding(&i, q) != 0,
                ia && ib,
                "case {case} intersection at {q:?}"
            );
            assert_eq!(
                winding(&d, q) != 0,
                ia && !ib,
                "case {case} difference at {q:?}"
            );
            assert_eq!(winding(&x, q) != 0, ia != ib, "case {case} xor at {q:?}");
        }
        let (sa, sb) = (solid(&a), solid(&b));
        let (aa, ab, au, ai, ad, ax) = (ga(&sa), ga(&sb), ga(&u), ga(&i), ga(&d), ga(&x));
        // each output vertex moves by <= 0.71 grid units: area error <= perimeter
        let tol = 2.0 * (perimeter(&a) + perimeter(&b)) + 16.0;
        assert!(
            aa >= 0.0 && ab >= 0.0 && au >= 0.0 && ai >= -tol && ad >= -tol && ax >= -tol,
            "case {case}: negative area"
        );
        assert!(
            (au + ai - aa - ab).abs() <= tol,
            "case {case}: |A∪B|+|A∩B| = {} vs |A|+|B| = {} (tol {tol})",
            au + ai,
            aa + ab
        );
        assert!(
            (ad - (aa - ai)).abs() <= tol,
            "case {case}: |A∖B| = {ad} vs |A|−|A∩B| = {} (tol {tol})",
            aa - ai
        );
        assert!(
            (ax - (au - ai)).abs() <= tol,
            "case {case}: |A⊕B| = {ax} vs |A∪B|−|A∩B| = {} (tol {tol})",
            au - ai
        );
    }
    assert!(
        classified > 50_000,
        "too few classified samples: {classified}"
    );
}

/// Distance from `q` to the boundary of `s` (0 if `q` is on it).
fn boundary_dist(s: &Shapes, q: IP) -> f64 {
    edge_dist(s, (q.x as f64, q.y as f64))
}

#[test]
fn offsets_are_minkowski_boundaries_and_nest() {
    let mut r = Rng::new(0x0FF5);
    let mut worst = [0.0f64; 3]; // deepest undershoot below d − sag: round, shrink, miter
    for case in 0..150 {
        let a = solid(&operand(&mut r));
        if a.is_empty() {
            continue;
        }
        let d_grid = r.range(5_000, 150_000); // 5–150 µm
        let d = d_grid * GRID;
        let tol_model = r.range(100, 5_000) * GRID / 10; // 10–500 nm chord tolerance
        let sag = (tol_model / GRID) as f64;
        let round = boolean::offset(&a, d, Join::Round(tol_model));
        let miter = boolean::offset(&a, d, Join::Miter(0.1));
        let bevel = boolean::offset(&a, d, Join::Bevel);
        let shrink = boolean::offset(&a, -d, Join::Round(tol_model));
        let tol = 2.0 * perimeter(&round) + 16.0;
        let tol_s = 2.0 * perimeter(&a) + 16.0;
        // nesting (area of the part sticking out is only rounding)
        assert!(
            ga(&boolean::difference(&a, &round)) <= tol_s,
            "case {case}: inflate does not contain A"
        );
        assert!(
            ga(&boolean::difference(&shrink, &a)) <= tol_s,
            "case {case}: deflate leaves A"
        );
        assert!(
            ga(&boolean::difference(&bevel, &round)) <= tol,
            "case {case}: bevel ⊄ round"
        );
        assert!(
            ga(&boolean::difference(&round, &miter)) <= tol + 2.0 * perimeter(&miter),
            "case {case}: round ⊄ miter"
        );
        // Minkowski boundary: round-offset vertices at distance d from A
        // (outside A), deflate vertices at distance d from A's boundary
        // (inside A). Arc vertices lie on the circle of radius d; a vertex where
        // a chord meets another edge lies inside that circle (closer to the
        // corner it rounds) by at most the chord tolerance – for inflate at
        // convex corners of A, for deflate at reflex corners (so a deflate is
        // up to `sag` larger than the exact erosion). Band: [d − sag − RND, d + RND].
        let df = d_grid as f64;
        for v in round.iter().flatten().flatten() {
            let q = (v.x as f64, v.y as f64);
            assert_eq!(winding(&a, q), 0, "case {case}: inflate vertex inside A");
            let dist = boundary_dist(&a, *v);
            worst[0] = worst[0].max(df - sag - dist);
            assert!(
                dist >= df - sag - RND && dist <= df + RND,
                "case {case}: inflate vertex at {dist}, d = {df}, sag = {sag}"
            );
        }
        for v in shrink.iter().flatten().flatten() {
            let q = (v.x as f64, v.y as f64);
            assert_ne!(winding(&a, q), 0, "case {case}: deflate vertex outside A");
            let dist = boundary_dist(&a, *v);
            worst[1] = worst[1].max(df - sag - dist);
            assert!(
                dist >= df - sag - RND && dist <= df + RND,
                "case {case}: deflate vertex at {dist}, d = {df}, sag = {sag}"
            );
        }
        for v in miter.iter().flatten().flatten() {
            let dist = boundary_dist(&a, *v);
            worst[2] = worst[2].max(df - dist);
            assert!(
                dist >= df - MITER_RND,
                "case {case}: miter vertex at {dist}, d = {df}, vertex {v:?}"
            );
        }
    }
    println!(
        "offset undershoot (grid units) below the band: round {:.2}, deflate {:.2}, miter {:.2}",
        worst[0], worst[1], worst[2]
    );
}

/// Exact-touch and identical-operand edge cases (no randomness).
#[test]
fn degenerate_operands() {
    let sq = vec![vec![rect(0, 0, 1000, 1000)]];
    let right = vec![vec![rect(1000, 0, 2000, 1000)]]; // shares an edge
    let corner = vec![vec![rect(1000, 1000, 2000, 2000)]]; // shares a vertex
    let empty: Shapes = Vec::new();
    let a = |s: &Shapes| ga(s);
    assert_eq!(a(&boolean::union(&sq, &right)), 2e6);
    assert_eq!(
        boolean::union(&sq, &right).len(),
        1,
        "edge-sharing squares merge into one shape"
    );
    assert_eq!(a(&boolean::intersection(&sq, &right)), 0.0);
    assert_eq!(a(&boolean::union(&sq, &corner)), 2e6);
    assert_eq!(a(&boolean::intersection(&sq, &corner)), 0.0);
    assert_eq!(a(&boolean::union(&sq, &sq)), 1e6);
    assert_eq!(a(&boolean::intersection(&sq, &sq)), 1e6);
    assert!(boolean::difference(&sq, &sq).is_empty());
    assert!(boolean::xor(&sq, &sq).is_empty());
    assert_eq!(a(&boolean::union(&sq, &empty)), 1e6);
    assert!(boolean::intersection(&sq, &empty).is_empty());
    assert_eq!(a(&boolean::difference(&sq, &empty)), 1e6);
    assert!(boolean::difference(&empty, &sq).is_empty());
    // zero-area inputs vanish
    let line = vec![vec![vec![p(0, 0), p(500, 500), p(1000, 1000)]]];
    assert!(boolean::union(&line, &empty).is_empty());
    assert_eq!(a(&boolean::union(&sq, &line)), 1e6);
    // deflating past the half-width removes everything; inflating a square by
    // d with miter joins gives the exact bigger square
    assert!(boolean::offset(&sq, -600 * GRID, Join::Round(GRID)).is_empty());
    assert_eq!(
        a(&boolean::offset(&sq, 100 * GRID, Join::Miter(0.1))),
        1200.0 * 1200.0
    );
    assert!(boolean::offset(&empty, 100 * GRID, Join::Bevel).is_empty());
}

fn seg_seg(a: IP, b: IP, c: IP, d: IP) -> f64 {
    let orient = |p: IP, q: IP, r: IP| {
        (q.x as i64 - p.x as i64) * (r.y as i64 - p.y as i64)
            - (q.y as i64 - p.y as i64) * (r.x as i64 - p.x as i64)
    };
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if o1.signum() * o2.signum() < 0 && o3.signum() * o4.signum() < 0 {
        return 0.0;
    }
    let f = |q: IP| (q.x as f64, q.y as f64);
    seg_dist(f(a), c, d)
        .min(seg_dist(f(b), c, d))
        .min(seg_dist(f(c), a, b))
        .min(seg_dist(f(d), a, b))
}

fn split_edges(r: &mut Rng, s: &Shapes) -> Shapes {
    s.iter()
        .map(|sh| {
            sh.iter()
                .map(|ring| {
                    let mut out = Vec::new();
                    for i in 0..ring.len() {
                        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                        out.push(a);
                        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                        let l = dx.hypot(dy);
                        if l > 1000.0 && r.chance(0.5) {
                            let t = r.range(1, 999) as f64 / 1000.0;
                            let off = r.range(-12, 12) as f64;
                            let q = p(
                                (a.x as f64 + t * dx - off * dy / l).round() as i64,
                                (a.y as f64 + t * dy + off * dx / l).round() as i64,
                            );
                            out.push(q);
                            if r.chance(0.3) {
                                out.push(p(
                                    q.x as i64 + r.range(-1, 1),
                                    q.y as i64 + r.range(-1, 1),
                                ));
                            }
                        }
                    }
                    out.dedup();
                    out
                })
                .collect()
        })
        .collect()
}

fn edges_of(s: &Shapes) -> Vec<(IP, IP)> {
    s.iter()
        .flatten()
        .flat_map(|c| (0..c.len()).map(move |i| (c[i], c[(i + 1) % c.len()])))
        .collect()
}

fn check_margin(
    ea: &[(IP, IP)],
    ei: &[(IP, IP)],
    d: Coord,
    tol: Coord,
    case: usize,
    margin: &mut f64,
) {
    let mut m = f64::INFINITY;
    for &(p0, p1) in ei {
        for &(q0, q1) in ea {
            m = m.min(seg_seg(p0, p1, q0, q1));
        }
    }
    let df = (d / GRID) as f64;
    *margin = margin.min(m - df);
    assert!(
        m >= df,
        "case {case}: obstacle boundary {m} from A, d = {df}, tol = {}",
        tol / GRID
    );
}

/// The clearance-critical inflate (`inflated_area`, used for obstacle areas in
/// pours): every point of its boundary – chords included, not only vertices –
/// is at least `d` from A, so poured copper is never closer than the rule;
/// odd cases test `inflated(Shape::Polygon, d, tol, true)` (region / custom
/// pad obstacles) the same way.
#[test]
fn inflated_area_never_closer_than_d() {
    let mut r = Rng::new(0x1A7E);
    let mut margin = f64::INFINITY;
    let cases: usize = std::env::var("INFLATE_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    for case in 0..cases {
        let a = solid(&operand(&mut r));
        if a.is_empty() {
            continue;
        }
        // seam-like split points: vertices on (or a few nm off) the edges,
        // as tile clipping leaves them
        let a = if case % 4 >= 2 {
            split_edges(&mut r, &a)
        } else {
            a
        };
        // 5 µm – 150 µm, or up to 5 mm: the overlay's join arcs fall short
        // by ~1.3e-5 · d (OFFSET_REL), which only shows at large d
        let d = if r.chance(0.5) {
            r.range(5_000, 150_000)
        } else {
            r.range(150_000, 5_000_000)
        } * GRID;
        let tol = r.range(1, 1_000) * GRID; // 1 nm – 1 µm
                                            // the area form and the polygon-shape form of an obstacle
        let inf = if case % 2 == 0 {
            boolean::inflated_area(&a, d, tol)
        } else {
            let pts = |c: &Vec<IP>| c.iter().map(|q| boolean::pt(*q)).collect::<Vec<_>>();
            let sh = &a[0];
            let poly = tr_geom::shape::Shape::Polygon(tr_geom::shape::Poly {
                outer: pts(&sh[0]),
                holes: sh[1..].iter().map(pts).collect(),
            });
            let a0 = vec![sh.clone()];
            let inf = boolean::inflated(&poly, d, tol, true);
            // compare against the first shape only
            let (ea, ei) = (edges_of(&a0), edges_of(&inf));
            check_margin(&ea, &ei, d, tol, case, &mut margin);
            continue;
        };
        let (ea, ei) = (edges_of(&a), edges_of(&inf));
        check_margin(&ea, &ei, d, tol, case, &mut margin);
    }
    println!("inflated_area: smallest margin over d = {margin:.2} grid units");
}

/// Regression (run 13, found by `tests/online_props.rs`): a pour hole whose
/// ring has 1 nm jogs where two tile pieces meet on the seam x = 21 mm. The
/// overlay's offset turned the jogs into a zero-width needle reaching back to
/// the copper, so a later pour touched this one (distance 0 instead of
/// 16 mil). `drop_micro` removes the jogs before obstacle offsets.
#[test]
fn obstacle_offset_of_seam_jogs_has_no_needle() {
    // the pour copper of the failing board (grid units), as unioned from its tile pieces
    const COPPER: &[&[&[(i32, i32)]]] = &[
        &[
            &[
                (18000000, 6000000),
                (19215556, 6000000),
                (20279682, 6744888),
                (20296012, 6755749),
                (20346280, 6782724),
                (20399823, 6802413),
                (20455591, 6814430),
                (20512492, 6818540),
                (20569408, 6814661),
                (20625225, 6802871),
                (20678847, 6783400),
                (20729224, 6756629),
                (20775368, 6723084),
                (21000000, 6534393),
                (21240939, 6332004),
                (21283399, 6381719),
                (21572049, 6580102),
                (21902208, 6697018),
                (22251377, 6724498),
                (22850555, 6693096),
                (23194939, 6629269),
                (23511069, 6478483),
                (23777400, 6251014),
                (23949917, 6000000),
                (39000000, 6000000),
                (39000000, 10000000),
                (36706461, 10000000),
                (36719642, 9994598),
                (36843778, 9856732),
                (36895802, 9678658),
                (36865411, 9495647),
                (36758624, 9343945),
                (36759936, 9342488),
                (36236229, 8937655),
                (35657925, 8615595),
                (35038001, 8383535),
                (35000000, 8375505),
                (34390367, 8246681),
                (33729557, 8208106),
                (33070399, 8268674),
                (32427684, 8427027),
                (31815835, 8679610),
                (31248581, 9020757),
                (30738652, 9442812),
                (30297489, 9936304),
                (30255800, 10000000),
                (28500000, 10000000),
                (28500000, 14000000),
                (18000000, 14000000),
            ],
            &[
                (20650285, 7275468),
                (20650285, 7522120),
                (20750607, 7747448),
                (20933905, 7912490),
                (21000000, 7933966),
                (21000000, 7933965),
                (21168485, 7988710),
                (21413786, 7962927),
                (21627393, 7839601),
                (21772371, 7640056),
                (21823653, 7398794),
                (21772371, 7157532),
                (21657917, 7000000),
                (21627393, 6957986),
                (21413786, 6834660),
                (21168485, 6808878),
                (21000000, 6863623),
                (21000000, 6863622),
                (20933905, 6885098),
                (20806292, 7000000),
                (20750607, 7050140),
            ],
        ],
        &[&[
            (31356059, 10000000),
            (31725653, 9694097),
            (32186972, 9416660),
            (32684558, 9211247),
            (33207245, 9082466),
            (33743305, 9033209),
            (34280708, 9064581),
            (34807395, 9175877),
            (35000000, 9247976),
            (35311548, 9364600),
            (35781853, 9626515),
            (36207757, 9955745),
            (36200764, 9963512),
            (36266204, 10000000),
        ]],
    ];
    let copper: Shapes = COPPER
        .iter()
        .map(|sh| {
            sh.iter()
                .map(|r| r.iter().map(|&(x, y)| IP::new(x, y)).collect())
                .collect()
        })
        .collect();
    for d in [40_640_000 as Coord, 15_240_000, 63_500_000] {
        for tol in [GRID, 100 * GRID, 12_700 * GRID] {
            let ob = boolean::inflated_area(&copper, d, tol);
            let mut margin = f64::INFINITY;
            check_margin(&edges_of(&copper), &edges_of(&ob), d, tol, 0, &mut margin);
        }
    }
    // drop_micro moves the boundary by at most eps: xor ≤ eps × perimeter
    let cleaned = boolean::drop_micro(&copper, 3);
    assert!(
        cleaned.iter().flatten().map(|r| r.len()).sum::<usize>()
            < copper.iter().flatten().map(|r| r.len()).sum::<usize>()
    );
    let x = area(&boolean::xor(&cleaned, &copper));
    let lim = (3 * GRID) as f64 * 100.0 * tr_geom::shape::MM as f64;
    assert!(x <= lim, "xor area {x} > {lim}");
}

/// `drop_micro` on random rings with micro jogs: every removed vertex is
/// within eps of the new boundary, and the new boundary within eps of the old.
#[test]
fn drop_micro_moves_the_boundary_by_at_most_eps() {
    let mut r = Rng::new(0xD20);
    for case in 0..300 {
        let n = r.range(5, 40) as usize;
        let mut ring: Vec<IP> = Vec::new();
        for k in 0..n {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            let rr = r.range(100_000, 1_000_000) as f64;
            let q = p((rr * t.cos()) as i64, (rr * t.sin()) as i64);
            ring.push(q);
            if r.chance(0.3) {
                ring.push(p(q.x as i64 + r.range(-2, 2), q.y as i64 + r.range(-2, 2)));
            }
        }
        ring.dedup();
        let s: Shapes = vec![vec![ring.clone()]];
        let eps = r.range(1, 4);
        let c = boolean::drop_micro(&s, eps);
        let (old, new) = (&s[0][0], &c[0][0]);
        assert!(new.len() >= 3);
        let near = |q: IP, ring: &Vec<IP>| {
            (0..ring.len())
                .map(|i| {
                    seg_dist(
                        (q.x as f64, q.y as f64),
                        ring[i],
                        ring[(i + 1) % ring.len()],
                    )
                })
                .fold(f64::INFINITY, f64::min)
        };
        for q in old {
            assert!(
                near(*q, new) <= eps as f64 + 1e-9,
                "case {case}: old vertex {q:?} moved > {eps}"
            );
        }
        for q in new {
            assert!(
                near(*q, old) <= 1e-9,
                "case {case}: new vertex not an old one"
            );
        }
    }
}

/// Regression (run 14, found by `tests/online_props.rs` seed 200): an
/// earlier pour's two tile pieces meet on the seam y = 10 mm where a straight
/// copper edge crosses it, with a 1 nm jog (x = 29 752 841 / 29 752 842). The
/// one-pass `drop_micro` removed only the first jog vertex; the second (1 nm
/// off the straight line) made the overlay's offset leave a slit back to the
/// copper, and the later pour of another net put a zero-width needle into it
/// (distance 0, rule 7 mil).
#[test]
fn obstacle_offset_of_a_straight_seam_crossing_has_no_slit() {
    const A: &[(i32, i32)] = &[
        (24000000, 10000000),
        (24000000, 6064206),
        (26064206, 4000000),
        (29480832, 4000000),
        (29995842, 9498709),
        (29915438, 9592851),
        (29772927, 9891631),
        (29752841, 10000000),
        (28318922, 10000000),
        (28226076, 9896665),
        (28171599, 9706683),
        (28088318, 9544983),
        (27949496, 9427461),
        (27776268, 9372011),
        (27756168, 9373681),
        (25542312, 6909767),
        (25334255, 6746864),
        (25083029, 6664945),
        (24818936, 6673891),
        (24573829, 6772623),
        (24377272, 6949231),
        (24252973, 7182416),
        (24215923, 7444050),
        (24270592, 7702578),
        (24410386, 7926816),
        (26106062, 9814020),
        (25457473, 10000000),
    ];
    const B: &[(i32, i32)] = &[
        (30000000, 11870957),
        (28318922, 10000000),
        (29752842, 10000000),
        (29712602, 10217116),
        (29738574, 10547124),
        (29800948, 10840568),
        (29911447, 11152608),
        (30000000, 11281454),
    ];
    let ring = |v: &[(i32, i32)]| v.iter().map(|&(x, y)| IP::new(x, y)).collect::<Vec<IP>>();
    // the pour object as the geometry board holds it: both pieces in one even-odd set
    let copper = boolean::normalize(vec![vec![ring(A), ring(B)]]);
    for d in [177_800 as Coord * GRID, 152_400 * GRID, 457_200 * GRID] {
        for tol in [GRID, 100 * GRID, 12_700 * GRID] {
            let ob = boolean::inflated_area(&copper, d, tol);
            let mut margin = f64::INFINITY;
            check_margin(&edges_of(&copper), &edges_of(&ob), d, tol, 0, &mut margin);
        }
    }
    // both jog vertices go, the straight edge is one segment again
    let cleaned = boolean::drop_micro(&copper, 3);
    let has = |x: i32| {
        cleaned
            .iter()
            .flatten()
            .flatten()
            .any(|q| q.x == x && q.y == 10_000_000)
    };
    assert!(
        !has(29_752_841) && !has(29_752_842),
        "jog vertices kept: {cleaned:?}"
    );
}

/// RefEDA-style N-gon offsets (run 15, `ngon_dilate` / `ngon_erode`, used for
/// the board outline and cut-outs under an edge rule): the result boundary –
/// chords included – keeps at least `d` from A's boundary, and no vertex lies
/// farther than d / cos(π/N) (+ rounding) from it; dilate ⊇ A ⊇ erode.
#[test]
fn ngon_offsets_keep_d_and_stay_within_the_circumradius() {
    let mut r = Rng::new(0x9C0);
    let mut margin = f64::INFINITY;
    for case in 0..300usize {
        let a = solid(&operand(&mut r));
        if a.is_empty() {
            continue;
        }
        let a = if case % 4 >= 2 {
            split_edges(&mut r, &a)
        } else {
            a
        };
        let d = r.range(5_000, 600_000) * GRID;
        let tol = r.range(100, 20_000) * GRID;
        let n = tr_geom::shape::ngon_count(d as f64, tol as f64);
        let far = (d / GRID) as f64 / (std::f64::consts::PI / n as f64).cos() + RND;
        let ea = edges_of(&a);
        for (name, s) in [
            ("dilate", boolean::ngon_dilate(&a, d, tol)),
            ("erode", boolean::ngon_erode(&a, d, tol)),
        ] {
            if s.is_empty() {
                continue;
            }
            let es = edges_of(&s);
            // union / difference vertices are rounded to the grid: callers add
            // OBSTACLE_SLACK on top of the rule
            check_margin(&ea, &es, d - 2 * GRID, tol, case, &mut margin);
            for c in s.iter().flatten() {
                for q in c {
                    let bd = boundary_dist(&a, *q);
                    assert!(
                        bd <= far,
                        "case {case} {name}: vertex {bd} from A, circumradius {far}"
                    );
                }
            }
            let (aa, sa) = (ga(&a), ga(&s));
            if name == "dilate" {
                assert!(
                    sa >= aa && ga(&boolean::difference(&a, &s)) < 1.0,
                    "case {case}: dilate ⊉ A"
                );
            } else {
                assert!(
                    sa <= aa && ga(&boolean::difference(&s, &a)) < 1.0,
                    "case {case}: erode ⊄ A"
                );
            }
        }
    }
    println!("ngon offsets: smallest margin over d = {margin:.2} grid units");
}

/// `clip_shape_to_box` keeps the non-zero point set inside the box: random
/// clean operands (holes, stars, touching rectangles) clipped to random
/// boxes – every sample inside the box away from edges has the same
/// inside / outside verdict, and an overlay with a star inside the box gives
/// the same copper up to a band of ≤ 1 grid unit along its boundary.
#[test]
fn clip_to_box_keeps_the_point_set_inside_the_box() {
    use tr_geom::shape::{BBox, Pt};
    let mut r = Rng::new(0xC11B);
    let mut samples_checked = 0usize;
    let mut worst = 0f64;
    for case in 0..400 {
        let a = solid(&operand(&mut r));
        let (x0, y0) = (r.range(-1_200_000, 600_000), r.range(-1_200_000, 600_000));
        let (w, h) = (r.range(100_000, 1_500_000), r.range(100_000, 1_500_000));
        let g = GRID;
        let bb = BBox {
            min: Pt::new(x0 * g, y0 * g),
            max: Pt::new((x0 + w) * g, (y0 + h) * g),
        };
        let c: Shapes = a
            .iter()
            .filter_map(|s| boolean::clip_shape_to_box(s, &bb))
            .collect();
        for _ in 0..200 {
            let q = (
                r.range(x0 + 5, x0 + w - 5) as f64,
                r.range(y0 + 5, y0 + h - 5) as f64,
            );
            if edge_dist(&a, q) < EDGE_EPS || edge_dist(&c, q) < EDGE_EPS {
                continue;
            }
            assert_eq!(
                winding(&a, q) != 0,
                winding(&c, q) != 0,
                "case {case} at {q:?}"
            );
            samples_checked += 1;
        }
        // an operand strictly inside the box
        let (sw, sh) = (w / 2 - 10, h / 2 - 10);
        let star_in = vec![vec![star(&mut r, x0 + w / 2, y0 + h / 2, sw.min(sh))]];
        let want = boolean::intersection(&a, &star_in);
        let got = boolean::intersection(&c, &star_in);
        let x = ga(&boolean::xor(&want, &got));
        // a clipped edge's new end is rounded along the box edge by ≤ 0.5:
        // inside the box the edge moves by ≤ 0.5 grid units (plus the
        // overlay's own vertex rounding) – a band along the boundary
        let p = perimeter(&want);
        assert!(
            x <= 1.0 * p + 4.0,
            "case {case}: xor {x} grid² vs perimeter {p}"
        );
        worst = worst.max(x / (p + 1.0));
    }
    println!("clip to box: {samples_checked} samples, worst xor / perimeter {worst:.3} grid units");
    assert!(samples_checked > 40_000, "{samples_checked}");
}

/// Q-434: questions that do not depend on the place are answered beyond the range of the overlay too, with the same
/// answer as at the origin; also for a place that is no whole step of the grid.
#[test]
fn questions_about_a_shape_far_from_the_origin() {
    use tr_geom::shape::{Poly, Pt, Shape, MM};
    use tr_geom::{boolean, dist, outline_ops};
    let sq = |o: Pt, a: i64, b: i64| {
        [(a, a), (b, a), (b, b), (a, b)].map(|(x, y)| Pt::new(o.x + x * MM, o.y + y * MM))
    };
    let poly = |r: [Pt; 4]| {
        Shape::Polygon(Poly {
            outer: r.to_vec(),
            holes: vec![],
        })
    };
    for far in [0, 1_270 * MM + 50, 2_540 * MM + 7, -2_540 * MM - 33] {
        let o = Pt::new(far, -far);
        let (big, small, off) = (sq(o, 0, 10), sq(o, 2, 5), sq(o, 8, 12));
        assert!(dist::contains(&poly(big), &poly(small)), "{far}");
        assert!(!dist::contains(&poly(big), &poly(off)), "{far}");
        // a bow tie has no signed area and is not flat, a line there and back is
        let [a, b, c, d] = big;
        assert!(!boolean::ring_is_flat(&[a, c, b, d]), "{far}");
        assert!(boolean::ring_is_flat(&[a, b, a]), "{far}");
        let area = outline_ops::area(&tr_model::Contour::from_points(big), 1000);
        assert_eq!(area, (100 * MM * MM) as f64, "{far}");
        let crossed = outline_ops::area(&tr_model::Contour::from_points([a, c, b, d]), 1000);
        assert_eq!(crossed, (50 * MM * MM) as f64, "{far}");
    }
    // a circle at the very edge of the range: its circumscribed polygon is larger than its box
    let edge = ((1i64 << 30) - 1) * boolean::GRID;
    for d in (-3 * MM..=3 * MM).step_by(20_000) {
        let circle = |r| Shape::Circle {
            c: Pt::new(edge + d, 0),
            r,
        };
        assert!(dist::contains(&circle(MM), &circle(MM / 2)), "{d}");
        assert!(!dist::contains(&circle(MM / 2), &circle(MM)), "{d}");
    }
    // larger than the range: no answer from the overlay, and no stop
    let far = |x: i64, y: i64| Pt::new(x * MM, y * MM);
    let r = [far(0, 0), far(2_500, 0), far(2_500, 1), far(0, 1)];
    assert!(!dist::contains(&poly(r), &poly(sq(Pt::ORIGIN, 0, 1))));
    assert!(!boolean::ring_is_flat(&[r[0], r[2], r[1], r[3]]));
    assert!(boolean::ring_is_flat(&[r[0], r[1], r[0]]));
    let c = tr_model::Contour::from_points(r);
    assert_eq!(outline_ops::area(&c, 1000), 2_500.0 * (MM * MM) as f64);
}

/// Corners at the ends of the range of a board file or of `i64` and rings without a corner: an answer, no overflow
/// (Q-434).
#[test]
fn questions_about_one_shape_do_not_overflow() {
    use tr_geom::outline_ops;
    use tr_model::{Contour, Point as Pt, Shape};
    let hi = tr_model::bounds::LIMIT;
    let lo = -hi;
    for (a, b) in [(lo, hi), (hi - 1000, hi), (lo, lo + 1000), (-hi / 2, hi)] {
        let p = |x, y| Pt::new(x, y);
        assert!(boolean::ring_is_flat(&[p(a, a), p(b, b), p(a, a)]));
        assert!(!boolean::ring_is_flat(&[
            p(a, a),
            p(b, a),
            p(b, b),
            p(a, b)
        ]));
        assert!(!boolean::ring_is_flat(&[
            p(a, a),
            p(b, b),
            p(b, a),
            p(a, b)
        ]));
        let square = Contour::from_points([p(a, a), p(b, a), p(b, b), p(a, b)]);
        assert!(outline_ops::area(&square, 1000) > 0.0);
    }
    // no place at all: the numbers of a damaged file
    let (lo, hi) = (i64::MIN, i64::MAX);
    for (a, b) in [
        (lo, hi),
        (hi - 1000, hi),
        (lo, lo + 1000),
        (-hi / 2, hi),
        (0, hi),
        (lo, 0),
    ] {
        let ring = [Pt::new(a, a), Pt::new(b, a), Pt::new(b, b), Pt::new(a, b)];
        assert!(boolean::ring_is_flat(&[ring[0], ring[2], ring[0]]));
        boolean::ring_is_flat(&ring);
        boolean::ring_is_flat(&[ring[0], ring[2], ring[1], ring[3]]);
        let c = Contour::from_points(ring);
        assert_eq!(outline_ops::area(&c, 1000), 0.0);
        let mut arc = c.clone();
        arc.vertices[0].arc = Some(tr_model::ArcEdge {
            center: ring[2],
            ccw: true,
        });
        assert_eq!(outline_ops::area(&arc, 1000), 0.0);
        assert!(tr_geom::neck::too_large(&[Shape::new(c)]), "{a} {b}");
        let poly = tr_geom::shape::Shape::Polygon(tr_geom::shape::Poly {
            outer: ring.to_vec(),
            holes: vec![],
        });
        assert!(!tr_geom::dist::contains(&poly, &poly));
    }
    assert_eq!(outline_ops::area(&Contour { vertices: vec![] }, 1000), 0.0);
    // an area without a corner touches nothing, at the origin neither
    let area = |outer: Vec<Pt>, holes| {
        tr_geom::shape::Shape::Polygon(tr_geom::shape::Poly { outer, holes })
    };
    let dot = tr_geom::shape::Shape::Circle {
        c: Pt::ORIGIN,
        r: 1000,
    };
    let ring = [(-9000, -9000), (9000, -9000), (9000, 9000), (-9000, 9000)];
    let ring = ring.map(|(x, y)| Pt::new(x, y)).to_vec();
    for none in [area(vec![], vec![]), area(vec![], vec![vec![]])] {
        assert!(!tr_geom::dist::intersects(&none, &dot));
        assert!(!tr_geom::dist::intersects(&dot, &none));
        assert!(boolean::to_polys(&none, 1000, true).is_empty());
    }
    assert!(tr_geom::dist::intersects(&area(ring, vec![vec![]]), &dot));
    let empty = Shape::new(Contour { vertices: vec![] });
    assert!(!tr_geom::neck::too_large(std::slice::from_ref(&empty)));
    let _ = tr_geom::neck::sites_of_model_fill(&[empty], 1000, 1000);
}
