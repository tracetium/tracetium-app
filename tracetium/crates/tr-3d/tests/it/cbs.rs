//! CURVE_BOUNDED_SURFACE surface models (lowered to faces by `tr_3d::cbs`).
use tr_3d::mesh::{tessellate, Mesh, MeshOptions};
use tr_3d::synth;

fn area(m: &Mesh) -> f64 {
    m.indices
        .chunks(3)
        .map(|t| {
            let p = |i: u32| m.positions[i as usize].map(|x| x as f64);
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
        })
        .sum()
}

#[test]
fn curve_bounded_surfaces_are_meshed() {
    let (f, want) = synth::curve_bounded_surfaces(false);
    let text = f.to_string();
    for own_only in [false, true] {
        let (m, cov) = tessellate(
            &text,
            &MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.001, 0.002)
            },
        )
        .unwrap();
        assert_eq!(cov.curve_bounded, [3, 0]);
        assert_eq!(
            (
                cov.bodies,
                cov.bodies_meshed,
                cov.faces,
                cov.faces_failed,
                cov.bodies_boxed
            ),
            (3, 3, 3, 0, 0),
            "{}",
            cov.report()
        );
        assert!(cov.unsupported().is_empty(), "{:?}", cov.unsupported());
        let a = area(&m);
        assert!(((a - want) / want).abs() < 2e-3, "area {a} vs {want}");
        // the hole is open: no triangle centroid within 0.9 of (5, 3)
        for t in m.indices.chunks(3) {
            let c: Vec<f64> = (0..3)
                .map(|k| {
                    t.iter()
                        .map(|&i| m.positions[i as usize][k] as f64)
                        .sum::<f64>()
                        / 3.0
                })
                .collect();
            assert!(
                c[2].abs() > 1e-6 || (c[0] - 5.0).hypot(c[1] - 3.0) > 0.9,
                "triangle in the hole at {c:?}"
            );
        }
        let (lo, hi) = m.bbox().unwrap();
        assert!(
            lo[0].abs() < 1e-4 && (hi[0] - 22.0).abs() < 1e-3 && (hi[2] - 3.0).abs() < 1e-4,
            "{lo:?} {hi:?}"
        );
    }
}

#[test]
fn implicit_outer_with_holes() {
    let (f, want) = synth::curve_bounded_surfaces(true);
    let (m, cov) = tessellate(&f.to_string(), &MeshOptions::with_tolerance(0.001, 0.002)).unwrap();
    assert_eq!(cov.curve_bounded, [4, 1]);
    assert_eq!((cov.faces, cov.faces_failed), (4, 0), "{}", cov.report());
    assert!(
        cov.errors
            .iter()
            .any(|e| e.contains("CURVE_BOUNDED_SURFACE")),
        "{:?}",
        cov.errors
    );
    assert!(
        ((area(&m) - want) / want).abs() < 2e-3,
        "{} vs {want}",
        area(&m)
    );
    // the holed flap: no triangle centroid within 0.45 of (6.5, 11)
    for t in m.indices.chunks(3) {
        let c: Vec<f64> = (0..3)
            .map(|k| {
                t.iter()
                    .map(|&i| m.positions[i as usize][k] as f64)
                    .sum::<f64>()
                    / 3.0
            })
            .collect();
        assert!(
            (c[0] - 6.5).hypot(c[1] - 11.0) > 0.45,
            "triangle in the flap hole at {c:?}"
        );
    }
    // the input file is untouched by the lowering
    assert_eq!(tr_3d::p21::parse(&f.to_string()).unwrap(), f);
}
