//! Entity-type variants (TRIMMED_CURVE, COMPOSITE_CURVE,
//! RECTANGULAR_TRIMMED_SURFACE, OFFSET_SURFACE, PCURVE edges, OFFSET_CURVE_3D) and the own-only mesh path:
//! same geometry, so the mesh volume must match the plain model.

use std::f64::consts::PI;
use tr_3d::check::check_syntax;
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::p21::StepFile;
use tr_3d::synth;

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn exact_cases() -> Vec<(&'static str, StepFile, f64)> {
    vec![
        ("box", synth::box_part(3.0, 2.0, 1.0), 6.0),
        ("cylinder", synth::cylinder_part(1.0, 2.0), 2.0 * PI),
        (
            "fillet",
            synth::filleted_box(4.0, 3.0, 1.0, 0.5),
            12.0 - (4.0 - PI) * 0.25,
        ),
        (
            "chamfer",
            synth::chamfered_box(4.0, 3.0, 1.0, 0.4),
            12.0 - 2.0 * 0.16,
        ),
        (
            "bspline",
            synth::bspline_bump(3.0, 2.0, 1.0, 0.5),
            synth::bspline_bump_volume(3.0, 2.0, 1.0, 0.5),
        ),
    ]
}

type Variant = (&'static str, fn(&StepFile) -> StepFile);

fn variants() -> Vec<Variant> {
    vec![
        ("trimmed", |f| synth::with_trimmed_curves(f, false)),
        ("composite", |f| synth::with_trimmed_curves(f, true)),
        ("rect_trimmed", synth::with_rect_trimmed_surfaces),
        ("offset", |f| synth::with_offset_surfaces(f, 0.1)),
        ("pcurve", synth::with_pcurve_edges),
        ("surface_curve", |f| synth::with_pcurve_edges_as(f, true)),
        ("offset_curve", |f| synth::with_offset_curves(f, 0.25)),
        ("all", |f| {
            synth::with_offset_surfaces(
                &synth::with_rect_trimmed_surfaces(&synth::with_trimmed_curves(f, true)),
                0.1,
            )
        }),
    ]
}

#[test]
fn own_only_volumes_match_exact_geometry() {
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::with_tolerance(0.0005, 0.01)
    };
    for (name, f, exact) in exact_cases() {
        let (mesh, cov) = tessellate(&f.to_string(), &o).unwrap();
        assert_eq!(cov.faces_failed, 0, "{name}: {}", cov.report());
        assert_eq!(cov.faces_own, cov.faces, "{name}");
        let v = mesh.volume();
        assert!(
            rel(v, exact) < 0.01,
            "{name}: own-only mesh volume {v} vs exact {exact}"
        );
    }
}

#[test]
fn own_only_meshes_whole_catalog() {
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::default()
    };
    for (name, f) in synth::catalog() {
        let (mesh, cov) = tessellate(&f.to_string(), &o).unwrap();
        assert_eq!(cov.faces_failed, 0, "{name}: {}", cov.report());
        assert_eq!(cov.bodies, cov.bodies_meshed, "{name}");
        let (truck, _) = tessellate(&f.to_string(), &MeshOptions::default()).unwrap();
        assert!(
            rel(mesh.volume(), truck.volume()) < 0.02,
            "{name}: own {} vs truck {}",
            mesh.volume(),
            truck.volume()
        );
    }
}

#[test]
fn entity_variants_mesh_to_the_same_volume() {
    let o = MeshOptions::with_tolerance(0.0005, 0.01);
    for (name, f, exact) in exact_cases() {
        for (vn, make) in variants() {
            let g = make(&f);
            let text = g.to_string();
            let r = check_syntax(&text);
            assert!(r.ok(), "{name}/{vn}: {:?}", r.errors);
            assert_ne!(g, f, "{name}/{vn}: variant changed nothing");
            let (mesh, cov) = tessellate(&text, &o).unwrap();
            assert!(
                cov.errors.is_empty() || cov.faces_failed == 0,
                "{name}/{vn}: {:?}",
                cov.errors
            );
            assert_eq!(cov.faces_failed, 0, "{name}/{vn}: {}", cov.report());
            assert_eq!(cov.bodies_boxed, 0, "{name}/{vn}");
            let v = mesh.volume();
            assert!(
                rel(v, exact) < 0.01,
                "{name}/{vn}: mesh volume {v} vs exact {exact}"
            );
        }
    }
}

#[test]
fn variants_of_component_models_mesh_fully() {
    for (name, f) in synth::catalog() {
        for (vn, make) in variants() {
            let g = make(&f);
            let (mesh, cov) = tessellate(&g.to_string(), &MeshOptions::default()).unwrap();
            assert_eq!(cov.faces_failed, 0, "{name}/{vn}: {}", cov.report());
            assert_eq!(cov.bodies_boxed, 0, "{name}/{vn}");
            assert!(mesh.volume() > 0.0, "{name}/{vn}");
        }
    }
}

#[test]
fn own_meshes_are_watertight() {
    // neighbouring faces share their edge samples (constraint edges are never
    // split, interior refinement only), so welded meshes have no open edges
    for (name, f) in synth::catalog() {
        for (vn, make) in std::iter::once::<Variant>(("plain", |f| f.clone())).chain(variants()) {
            let g = make(&f);
            let (m, _) = tessellate(&g.to_string(), &MeshOptions::default()).unwrap();
            assert_eq!(m.open_edges(), 0, "{name}/{vn}");
        }
    }
}

#[test]
fn degenerate_tori_mesh_to_exact_volume() {
    for outer in [false, true] {
        let f = synth::degenerate_torus(0.5, 1.5, outer);
        let text = f.to_string();
        assert!(check_syntax(&text).ok());
        let exact = synth::degenerate_torus_volume(0.5, 1.5, outer);
        let (m, cov) = tessellate(&text, &MeshOptions::with_tolerance(0.0005, 0.01)).unwrap();
        assert_eq!(cov.faces_failed, 0, "outer={outer}: {}", cov.report());
        assert_eq!(cov.bodies_boxed, 0, "outer={outer}");
        assert!(cov.unsupported().is_empty(), "{:?}", cov.unsupported());
        let v = m.volume();
        assert!(
            rel(v, exact) < 0.01,
            "outer={outer}: mesh {v} vs exact {exact}"
        );
        assert_eq!(m.open_edges(), 0, "outer={outer}");
    }
}

#[test]
fn shells_truck_cannot_read_go_own_first() {
    use tr_3d::mesh::truck_risky;
    use tr_3d::scene::bodies;
    let plain = synth::cylinder_part(1.0, 2.0);
    let b = bodies(&plain);
    assert!(truck_risky(&plain, b[0].shell).is_none());
    let oc = synth::with_offset_curves(&plain, 0.25);
    let b = bodies(&oc);
    assert!(truck_risky(&oc, b[0].shell).is_some_and(|r| r.contains("OFFSET_CURVE_3D")));
    // the default route meshes it watertight with the exact volume (truck
    // first lost 2.4 % and left 248 open edges without reporting failure)
    let (m, cov) = tessellate(&oc.to_string(), &MeshOptions::with_tolerance(0.0005, 0.01)).unwrap();
    assert_eq!(m.open_edges(), 0);
    assert_eq!(cov.faces_own, cov.faces);
    assert!(rel(m.volume(), 2.0 * PI) < 0.01);
}

/// The ear-clip fallback (taken when the CDT refuses a face's loops) must be
/// watertight and accurate as well: force it on every own-meshed face.
#[test]
fn forced_fallback_is_watertight_and_accurate() {
    let o = MeshOptions {
        own_only: true,
        force_fallback: true,
        ..MeshOptions::with_tolerance(0.0005, 0.01)
    };
    for (name, f, exact) in exact_cases() {
        for (vn, g) in std::iter::once(("plain", f.clone()))
            .chain(variants().into_iter().map(|(vn, make)| (vn, make(&f))))
        {
            let (mesh, cov) = tessellate(&g.to_string(), &o).unwrap();
            assert_eq!(cov.faces_failed, 0, "{name}/{vn}: {}", cov.report());
            assert_eq!(
                cov.faces_fallback,
                cov.faces,
                "{name}/{vn}: {}",
                cov.report()
            );
            assert_eq!(
                mesh.open_edges(),
                0,
                "{name}/{vn}: fallback mesh not watertight"
            );
            let v = mesh.volume();
            assert!(
                rel(v, exact) < 0.01,
                "{name}/{vn}: fallback volume {v} vs exact {exact}"
            );
        }
    }
    let o = MeshOptions {
        own_only: true,
        force_fallback: true,
        ..MeshOptions::default()
    };
    for (name, f) in synth::catalog() {
        let (mesh, cov) = tessellate(&f.to_string(), &o).unwrap();
        assert_eq!(cov.faces_failed, 0, "{name}: {}", cov.report());
        assert_eq!(
            mesh.open_edges(),
            0,
            "{name}: fallback mesh not watertight ({})",
            cov.report()
        );
        let (cdt, _) = tessellate(
            &f.to_string(),
            &MeshOptions {
                own_only: true,
                ..MeshOptions::default()
            },
        )
        .unwrap();
        assert!(
            rel(mesh.volume(), cdt.volume()) < 0.01,
            "{name}: fallback {} vs cdt {}",
            mesh.volume(),
            cdt.volume()
        );
    }
}

/// A cut-out touching the board edge in a vertex: the cap faces' loops touch
/// in parameter space, the CDT refuses them, untangling (parameter space
/// only) makes it accept them; the mesh stays watertight and exact.
#[test]
fn touching_cutout_is_untangled_and_watertight() {
    use tr_3d::assembly::{export_assembly, BoardSpec};
    use tr_3d::brep;
    let b = BoardSpec {
        name: "B".into(),
        outline: brep::polygon(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]),
        cutouts: vec![brep::polygon(&[
            [5.0, 0.0],
            [7.0, 2.0],
            [5.0, 4.0],
            [3.0, 2.0],
        ])],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let (text, _) = export_assembly(
        &b,
        &std::collections::BTreeMap::new(),
        &[],
        "b.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::default()
    };
    let (mesh, cov) = tessellate(&text, &o).unwrap();
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    assert_eq!(cov.faces_untangled, 2, "{}", cov.report());
    assert_eq!(cov.faces_fallback, 0, "{}", cov.report());
    assert_eq!(mesh.open_edges(), 0);
    let exact = (100.0 - 8.0) * 1.6;
    assert!(
        rel(mesh.volume(), exact) < 1e-6,
        "{} vs {exact}",
        mesh.volume()
    );
}

/// Generic surface periodic in both directions (torus as a surface of
/// revolution of a circle): seam-bounded and whole-domain faces.
#[test]
fn revolved_torus_both_periodic() {
    let (big, small) = (3.0, 1.0);
    let exact = 2.0 * PI * PI * big * small * small;
    for seams in [true, false] {
        let f = synth::revolved_torus(big, small, seams);
        let text = f.to_string();
        assert!(check_syntax(&text).ok());
        for own_only in [true, false] {
            let o = MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.0005, 0.01)
            };
            let (mesh, cov) = tessellate(&text, &o).unwrap();
            assert_eq!(
                cov.faces_failed,
                0,
                "seams={seams} own_only={own_only}: {}",
                cov.report()
            );
            assert_eq!(
                cov.bodies_boxed,
                0,
                "seams={seams} own_only={own_only}: {}",
                cov.report()
            );
            let v = mesh.volume();
            assert!(
                rel(v, exact) < 0.01,
                "seams={seams} own_only={own_only}: volume {v} vs {exact} ({})",
                cov.report()
            );
            assert_eq!(mesh.open_edges(), 0, "seams={seams} own_only={own_only}");
        }
    }
}
