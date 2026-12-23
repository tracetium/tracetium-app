//! `boolean::union_minus_within` (run 46, DESIGN §6z): the single-overlay form
//! of `((a ∪ add) \ sub) ∩ clip` that `pour::remove_necks` uses, against the
//! three-overlay form it replaced, on random inputs with the orientation the
//! pour feeds it (overlay output for `a` / `clip`, CCW triangles and quads for
//! `add` / `sub`, which overlap each other and stick out of `clip`).

use tr_geom::boolean::{self, area, Shapes, IP};
use tr_geom::synth::Rng;

fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Vec<IP>> {
    vec![vec![
        IP::new(x0, y0),
        IP::new(x1, y0),
        IP::new(x1, y1),
        IP::new(x0, y1),
    ]]
}

/// Union of random rectangles minus random rectangles: valid overlay output
/// with holes (outer CCW, holes CW).
fn blob(r: &mut Rng, n: usize, span: i32) -> Shapes {
    let mut pos: Shapes = Vec::new();
    let mut neg: Shapes = Vec::new();
    for i in 0..n {
        let x = (r.next_u64() % span as u64) as i32;
        let y = (r.next_u64() % span as u64) as i32;
        let w = 1 + (r.next_u64() % (span as u64 / 3)) as i32;
        let h = 1 + (r.next_u64() % (span as u64 / 3)) as i32;
        if i % 4 == 3 {
            neg.push(rect(x, y, x + w / 2 + 1, y + h / 2 + 1));
        } else {
            pos.push(rect(x, y, x + w, y + h));
        }
    }
    boolean::difference(&boolean::union_all(std::iter::once(&pos)), &neg)
}

/// Random small CCW triangles / quads (convex, possibly overlapping).
fn bits(r: &mut Rng, n: usize, span: i32, size: i32) -> Shapes {
    (0..n)
        .filter_map(|i| {
            let cx = (r.next_u64() % span as u64) as i32;
            let cy = (r.next_u64() % span as u64) as i32;
            let k = if i % 2 == 0 { 3 } else { 4 };
            let mut ring: Vec<IP> = (0..k)
                .map(|j| {
                    let a = std::f64::consts::TAU
                        * (j as f64 + 0.3 * (r.next_u64() % 100) as f64 / 100.0)
                        / k as f64;
                    let s = size as f64 * (0.5 + (r.next_u64() % 100) as f64 / 100.0);
                    IP::new(cx + (s * a.cos()) as i32, cy + (s * a.sin()) as i32)
                })
                .collect();
            let a2: i64 = (0..k)
                .map(|j| {
                    let (p, q) = (ring[j], ring[(j + 1) % k]);
                    p.x as i64 * q.y as i64 - q.x as i64 * p.y as i64
                })
                .sum();
            if a2 == 0 {
                return None;
            }
            if a2 < 0 {
                ring.reverse();
            }
            Some(vec![ring])
        })
        .collect()
}

fn three_step(a: &Shapes, add: &Shapes, sub: &Shapes, clip: &Shapes) -> Shapes {
    let mut k = if add.is_empty() {
        a.clone()
    } else {
        boolean::union(a, add)
    };
    if !sub.is_empty() {
        k = boolean::difference(&k, sub);
    }
    boolean::intersection(&k, clip)
}

#[test]
fn fused_neck_tail_equals_three_overlays() {
    let mut r = Rng::new(0x4e45_434b);
    let span = 1_000_000;
    for case in 0..300 {
        let clip = blob(&mut r, 12, span);
        // `a` ⊆-ish of clip: an eroded-and-regrown copy plus noise
        let a = boolean::union(
            &boolean::offset(&clip, -20_000, boolean::Join::Miter(0.5)),
            &blob(&mut r, 3, span),
        );
        let add = bits(&mut r, (case % 7) * 3, span, 60_000);
        let sub = bits(&mut r, (case % 5) * 3, span, 60_000);
        let fused = boolean::union_minus_within(&a, &add, &sub, &clip);
        let old = three_step(&a, &add, &sub, &clip);
        let x = area(&boolean::xor(&fused, &old)).abs();
        // vertex rounding of the intermediate results only (1 nm grid): an
        // area of perimeter × a few nm
        let tol = 1e-6 * area(&clip).abs().max(1.0) + 1e4;
        assert!(
            x <= tol,
            "case {case}: |fused ⊕ three-step| = {x} > {tol} (fused {}, old {})",
            area(&fused),
            area(&old)
        );
        // the result is valid overlay output: never larger than clip
        assert!(
            area(&fused) <= area(&clip) + 1.0,
            "case {case}: result outside clip"
        );
    }
}

#[test]
fn fused_neck_tail_edge_cases() {
    let sq: Shapes = vec![rect(0, 0, 100, 100)];
    let empty: Shapes = Vec::new();
    // `area` is in model units² (grid = 1 nm); compare in units of 1 grid²
    let u = area(&vec![rect(0, 0, 1, 1)]);
    let a = |s: &Shapes| area(s) / u;
    // nothing to add or remove: a ∩ clip
    assert_eq!(
        a(&boolean::union_minus_within(&sq, &empty, &empty, &sq)),
        10_000.0
    );
    // empty a and add: empty
    assert!(boolean::union_minus_within(&empty, &empty, &sq, &sq).is_empty());
    // sub entirely outside clip must not add area (winding −1 is not filled)
    let far: Shapes = vec![rect(200, 200, 300, 300)];
    assert_eq!(
        a(&boolean::union_minus_within(&sq, &empty, &far, &sq)),
        10_000.0
    );
    // two overlapping subs (winding −2 inside clip) remove their union once
    let s1: Shapes = vec![rect(0, 0, 50, 50)];
    let s2: Shapes = vec![rect(25, 25, 75, 75)];
    let r = boolean::union_minus_within(&sq, &empty, &[s1, s2].concat(), &sq);
    assert_eq!(a(&r), 10_000.0 - (2500.0 + 2500.0 - 625.0));
    // add outside clip is clipped away; add inside a hole of `a` fills it
    let holed = boolean::difference(&sq, &vec![rect(40, 40, 60, 60)]);
    let plug: Shapes = vec![rect(30, 30, 70, 70)];
    assert_eq!(
        a(&boolean::union_minus_within(
            &holed,
            &[plug, far.clone()].concat(),
            &empty,
            &sq
        )),
        10_000.0
    );
}

/// `drop_collinear` (run 46): two vertices 1 nm apart at a corner each lie
/// within 1 nm of their neighbours' line; dropping both cut the corner off
/// (a flat-cut pour tip, budget board, `timing_budget_width_and_neck_check`: a false
/// 150 µm neck in a fill poured with that minimum neck). A run of candidates
/// goes only when all of it is within `eps` of the segment replacing it.
#[test]
fn drop_collinear_keeps_a_corner_made_of_two_near_vertices() {
    // the fill's tip corner (grid nm): 107 → [108, 109 one nm apart] → [110, 111] → 112
    let ring = vec![
        IP::new(18_813_668, 39_147_100),
        IP::new(16_045_015, 39_147_100),
        IP::new(15_967_255, 38_959_369),
        IP::new(15_967_255, 38_959_368),
        IP::new(15_982_724, 38_943_899),
        IP::new(15_982_724, 38_943_900),
        IP::new(17_022_657, 37_903_968),
        IP::new(19_000_000, 37_000_000),
    ];
    let s: Shapes = vec![vec![ring.clone()]];
    let before = area(&s);
    let d = boolean::drop_collinear(s, tr_geom::boolean::GRID);
    let after = area(&d);
    let u = area(&vec![rect(0, 0, 1, 1)]);
    assert!(
        (before - after).abs() / u < 50.0,
        "corner cut: {} nm² lost",
        (before - after) / u
    );
    // isolated on-edge vertices (a grid cut) still go, also two in a row on one edge
    let edge = vec![
        IP::new(0, 0),
        IP::new(500, 0),
        IP::new(700, 1),
        IP::new(1000, 0),
        IP::new(1000, 1000),
        IP::new(0, 1000),
    ];
    let d = boolean::drop_collinear(vec![vec![edge]], tr_geom::boolean::GRID);
    assert_eq!(d[0][0].len(), 4, "{:?}", d[0][0]);
}
