//! Property tests: random shapes of every kind against a brute-force oracle.
//!
//! Oracle: each shape polygonized with vertices on the curve (inscribed,
//! chord tolerance 10 nm, 1 nm grid), then exact brute-force polygon distance.
//! Inscribed polygons lie inside the shapes and the shapes lie within
//! sagitta of them, so for the true distance d*:
//!   d* <= oracle <= d* + sag_a + sag_b (+ grid rounding).
//! `distance` is exact for every shape kind (arcs included).

use tr_geom::boolean::{self, to_polys};
use tr_geom::dist::{
    contains_point, distance, intersects, point_in_rings, pt_seg_dist2, seg_seg_dist2,
    segs_intersect,
};
use tr_geom::shape::*;
use tr_geom::synth::Rng;

const ORACLE_TOL: Coord = 10 * NM;

fn rand_shape(r: &mut Rng) -> Shape {
    let c = Pt::new(r.range(-3 * MM, 3 * MM), r.range(-3 * MM, 3 * MM));
    let len = |r: &mut Rng| r.range(50 * UM, 2 * MM);
    match r.range(0, 7) {
        0 => Shape::Circle { c, r: len(r) / 2 },
        1 => Shape::Capsule {
            a: c,
            b: Pt::new(
                c.x + r.range(-2 * MM, 2 * MM),
                c.y + r.range(-2 * MM, 2 * MM),
            ),
            hw: r.range(25 * UM, 400 * UM),
        },
        2 => Shape::Arc {
            c,
            radius: r.range(300 * UM, 3 * MM),
            start_deg: r.range(0, 359) as f64 + 0.5,
            sweep_deg: r.range(5, 350) as f64,
            hw: r.range(25 * UM, 250 * UM),
        },
        3 | 4 => {
            let (hx, hy) = (len(r) / 2, len(r) / 2);
            let corner = match r.range(0, 2) {
                0 => Corner::Sharp,
                1 => Corner::Round(r.range(0, hx.min(hy))),
                _ => Corner::Chamfer(r.range(0, hx.min(hy))),
            };
            Shape::Rect {
                c,
                hx,
                hy,
                rot_deg: r.range(0, 359) as f64,
                corner,
            }
        }
        5 => Shape::Octagon {
            c,
            hx: len(r) / 2,
            hy: len(r) / 2,
            rot_deg: (r.range(0, 7) * 45) as f64,
        },
        _ => {
            // star polygon, sometimes with a hole
            let n = r.range(5, 40) as usize;
            let (r0, r1) = (
                r.range(500 * UM, 2 * MM) as f64,
                r.range(200 * UM, 500 * UM) as f64,
            );
            let outer: Vec<Pt> = (0..n)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / n as f64;
                    let rr = if i % 2 == 0 { r0 } else { r0 * 0.6 };
                    Pt::new(c.x + (rr * a.cos()) as Coord, c.y + (rr * a.sin()) as Coord)
                })
                .collect();
            let holes = if r.chance(0.5) {
                vec![(0..12)
                    .map(|i| {
                        let a = -(i as f64) * std::f64::consts::TAU / 12.0;
                        Pt::new(
                            c.x + (r1 * 0.5 * a.cos()) as Coord,
                            c.y + (r1 * 0.5 * a.sin()) as Coord,
                        )
                    })
                    .collect()]
            } else {
                vec![]
            };
            Shape::Polygon(Poly { outer, holes })
        }
    }
}

fn is_arc(s: &Shape) -> bool {
    matches!(s, Shape::Arc { .. })
}

/// Inscribed polygon rings (model units).
fn rings(s: &Shape) -> Vec<Vec<Pt>> {
    to_polys(s, ORACLE_TOL, false)
        .into_iter()
        .flatten()
        .map(|c| c.into_iter().map(boolean::pt).collect())
        .collect()
}

fn ring_edges(rs: &[Vec<Pt>]) -> Vec<(Pt, Pt)> {
    rs.iter()
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .collect()
}

fn oracle(a: &[Vec<Pt>], b: &[Vec<Pt>]) -> f64 {
    if point_in_rings(a[0][0], b) || point_in_rings(b[0][0], a) {
        return 0.0;
    }
    let (ea, eb) = (ring_edges(a), ring_edges(b));
    let mut best = f64::INFINITY;
    for &(p, q) in &ea {
        for &(s, t) in &eb {
            if segs_intersect(p, q, s, t) {
                return 0.0;
            }
            best = best.min(seg_seg_dist2(p, q, s, t));
        }
    }
    best.sqrt()
}

#[test]
fn distance_matches_oracle_and_is_symmetric() {
    let mut r = Rng::new(2026);
    let grid = 4.0 * NM as f64;
    let mut checked = 0;
    for k in 0..1500 {
        let (a, b) = (rand_shape(&mut r), rand_shape(&mut r));
        let d = distance(&a, &b);
        assert!(
            (d - distance(&b, &a)).abs() <= 1e-6,
            "case {k}: symmetry\n{a:?}\n{b:?}"
        );
        let o = oracle(&rings(&a), &rings(&b));
        // arcs are exact; their oracle ring is inscribed only on the outer side
        // (the inner chords bulge into the arc's hole by up to the oracle tolerance)
        let arc_in = (is_arc(&a) as i64 + is_arc(&b) as i64) as f64 * ORACLE_TOL as f64;
        let upper = 2.0 * ORACLE_TOL as f64 + grid;
        assert!(
            d <= o + grid + arc_in,
            "case {k}: d {d} > oracle {o}\n{a:?}\n{b:?}"
        );
        assert!(
            o - d <= upper,
            "case {k}: d {d} too small vs oracle {o} (allowed {upper})\n{a:?}\n{b:?}"
        );
        // intersects agrees with distance 0
        assert_eq!(intersects(&a, &b), d == 0.0, "case {k}");
        checked += 1;
    }
    assert_eq!(checked, 1500);
}

#[test]
fn containment_matches_oracle() {
    let mut r = Rng::new(77);
    for k in 0..800 {
        let s = rand_shape(&mut r);
        let rs = rings(&s);
        for _ in 0..20 {
            let p = Pt::new(r.range(-6 * MM, 6 * MM), r.range(-6 * MM, 6 * MM));
            let inside = contains_point(&s, p);
            // decide by distance to the oracle boundary: skip points within the tolerance band
            let edge_d = ring_edges(&rs)
                .iter()
                .map(|&(a, b)| pt_seg_dist2(p, a, b))
                .fold(f64::INFINITY, f64::min)
                .sqrt();
            let band = ORACLE_TOL as f64 + 4.0 * NM as f64;
            if edge_d <= band {
                continue;
            }
            assert_eq!(inside, point_in_rings(p, &rs), "case {k}: {p:?} in {s:?}");
        }
    }
}

#[test]
fn obstacle_inflation_contains_true_offset() {
    // circumscribed inflation by d must keep every point at distance <= d outside-of-shape
    // inside the polygon: sample points at distance exactly d (just inside) via the oracle
    let mut r = Rng::new(5);
    for k in 0..300 {
        let s = rand_shape(&mut r);
        let d = r.range(50 * UM, 300 * UM);
        let infl: Vec<Vec<Pt>> = boolean::inflated(&s, d, 5 * UM, true)
            .into_iter()
            .flatten()
            .map(|c| c.into_iter().map(boolean::pt).collect())
            .collect();
        let bb = s.bbox().inflate(d + 50 * UM);
        for _ in 0..60 {
            let p = Pt::new(r.range(bb.min.x, bb.max.x), r.range(bb.min.y, bb.max.y));
            let dp = distance(&s, &Shape::Circle { c: p, r: 0 });
            if dp <= d as f64 {
                assert!(
                    point_in_rings(p, &infl),
                    "case {k}: point {p:?} at {dp} <= {d} outside the obstacle\n{s:?}"
                );
            }
        }
    }
}

fn rand_arc(r: &mut Rng, c: Option<Pt>) -> Shape {
    let c = c.unwrap_or_else(|| Pt::new(r.range(-3 * MM, 3 * MM), r.range(-3 * MM, 3 * MM)));
    Shape::Arc {
        c,
        radius: r.range(200 * UM, 3 * MM),
        start_deg: r.range(0, 719) as f64 * 0.5,
        sweep_deg: if r.chance(0.1) {
            360.0
        } else {
            r.range(2, 359) as f64
        },
        hw: r.range(10 * UM, 250 * UM),
    }
}

#[test]
fn arc_distances_match_oracle() {
    let mut r = Rng::new(31);
    let grid = 4.0 * NM as f64;
    for k in 0..400 {
        let a = rand_arc(&mut r, None);
        let b = match k % 4 {
            0 => rand_arc(&mut r, None),
            // concentric pairs
            1 => rand_arc(
                &mut r,
                if let Shape::Arc { c, .. } = a {
                    Some(c)
                } else {
                    None
                },
            ),
            // big (indexed) polygon
            2 => {
                let n = 200;
                let c = Pt::new(r.range(-2 * MM, 2 * MM), r.range(-2 * MM, 2 * MM));
                Shape::Polygon(Poly {
                    outer: (0..n)
                        .map(|i| {
                            let t = i as f64 * std::f64::consts::TAU / n as f64;
                            let rr = (1.5 + 0.4 * (5.0 * t).sin()) * MM as f64;
                            Pt::new(c.x + (rr * t.cos()) as Coord, c.y + (rr * t.sin()) as Coord)
                        })
                        .collect(),
                    holes: vec![],
                })
            }
            _ => rand_shape(&mut r),
        };
        let d = distance(&a, &b);
        assert!((d - distance(&b, &a)).abs() <= 1e-6, "case {k}: symmetry");
        let o = oracle(&rings(&a), &rings(&b));
        let arc_in = (1 + is_arc(&b) as i64) as f64 * ORACLE_TOL as f64;
        assert!(
            d <= o + grid + arc_in,
            "case {k}: d {d} > oracle {o}\n{a:?}\n{b:?}"
        );
        assert!(
            o - d <= 2.0 * ORACLE_TOL as f64 + grid,
            "case {k}: d {d} < oracle {o}\n{a:?}\n{b:?}"
        );
    }
}

/// Annular ring of random holes (round / slot) in random convex lands vs the
/// oracle: min over hole boundary vertices of the signed depth in the land
/// polygon. The inscribed land boundary lies within ORACLE_TOL inside the
/// true one (oracle depth too small by ≤ ORACLE_TOL); sampling the hole at
/// its vertices can over-estimate the minimum by ≤ the hole sagitta
/// (ORACLE_TOL). So |ring − oracle| ≤ ORACLE_TOL + ε.
#[test]
fn annular_ring_matches_oracle() {
    use tr_geom::dist::{annular_ring, core_of};
    let mut r = Rng::new(0xA11);
    let mut checked = 0;
    for _ in 0..1500 {
        let c = Pt::new(r.range(-MM, MM), r.range(-MM, MM));
        let (hx, hy) = (r.range(300 * UM, 2 * MM), r.range(300 * UM, 2 * MM));
        let land = match r.range(0, 4) {
            0 => Shape::Circle { c, r: hx },
            1 => Shape::Capsule {
                a: Pt::new(c.x - hx / 2, c.y),
                b: Pt::new(c.x + hx / 2, c.y),
                hw: hy / 2,
            },
            2 => {
                let corner = match r.range(0, 2) {
                    0 => Corner::Sharp,
                    1 => Corner::Round(r.range(0, hx.min(hy))),
                    _ => Corner::Chamfer(r.range(0, hx.min(hy))),
                };
                Shape::Rect {
                    c,
                    hx,
                    hy,
                    rot_deg: r.range(0, 359) as f64,
                    corner,
                }
            }
            _ => Shape::Octagon {
                c,
                hx,
                hy,
                rot_deg: (r.range(0, 7) * 45) as f64,
            },
        };
        let hc = Pt::new(
            c.x + r.range(-300 * UM, 300 * UM),
            c.y + r.range(-300 * UM, 300 * UM),
        );
        let hr = r.range(50 * UM, hx.min(hy).max(60 * UM));
        let hole = if r.chance(0.5) {
            Shape::Circle { c: hc, r: hr / 2 }
        } else {
            let (dx, dy) = (r.range(-400 * UM, 400 * UM), r.range(-400 * UM, 400 * UM));
            Shape::Capsule {
                a: Pt::new(hc.x - dx, hc.y - dy),
                b: Pt::new(hc.x + dx, hc.y + dy),
                hw: hr / 2,
            }
        };
        let got = annular_ring(
            &core_of(&land, DEFAULT_CHORD_TOL),
            &core_of(&hole, DEFAULT_CHORD_TOL),
        );
        let lr = rings(&land);
        let le = ring_edges(&lr);
        let depth = |p: Pt| {
            let d = le
                .iter()
                .map(|&(a, b)| pt_seg_dist2(p, a, b))
                .fold(f64::INFINITY, f64::min)
                .sqrt();
            if point_in_rings(p, &lr) {
                d
            } else {
                -d
            }
        };
        let want = rings(&hole)
            .iter()
            .flatten()
            .map(|p| depth(*p))
            .fold(f64::INFINITY, f64::min);
        let bound = (ORACLE_TOL + 3 * NM) as f64;
        assert!(
            (got - want).abs() <= bound,
            "ring {got} vs oracle {want}: land {land:?} hole {hole:?}"
        );
        if want > 0.0 {
            checked += 1;
        }
    }
    assert!(checked > 300, "{checked}");
}
