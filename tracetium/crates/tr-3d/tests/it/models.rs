use std::collections::BTreeMap;
use std::f64::consts::PI;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::brep::{self, extrusion_volume};
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::geom::{v3, Transform};
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::p21;
use tr_3d::scene::bodies;
use tr_3d::synth;

fn assert_valid(name: &str, text: &str) -> p21::StepFile {
    let r = check_syntax(text);
    assert!(r.ok(), "{name}: {:?}", r.errors);
    assert!(r.warnings.is_empty(), "{name}: {:?}", r.warnings);
    let f = p21::parse(text).unwrap();
    for s in check_solids(&f) {
        assert!(
            s.errors.is_empty(),
            "{name}: solid #{}: {:?}",
            s.solid,
            s.errors
        );
    }
    f
}

#[test]
fn synthetic_models_are_valid_and_mesh_fully() {
    for (name, f) in synth::catalog() {
        let text = f.to_string();
        let parsed = assert_valid(name, &text);
        assert_eq!(parsed, f, "{name}: round trip");
        let (mesh, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
        assert!(cov.errors.is_empty(), "{name}: {:?}", cov.errors);
        assert_eq!(cov.faces_failed, 0, "{name}: {}", cov.report());
        assert_eq!(cov.bodies, cov.bodies_meshed, "{name}");
        assert!(cov.unsupported().is_empty(), "{name}");
        assert!(mesh.triangles() > 0, "{name}");
        assert!(
            mesh.volume() > 0.0,
            "{name}: inward-facing mesh (volume {})",
            mesh.volume()
        );
    }
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

#[test]
fn mesh_volumes_match_exact_geometry() {
    let o = MeshOptions::with_tolerance(0.0005, 0.01);
    let cases: Vec<(&str, p21::StepFile, f64)> = vec![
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
    ];
    for (name, f, exact) in cases {
        let (mesh, _) = tessellate(&f.to_string(), &o).unwrap();
        let v = mesh.volume();
        assert!(
            rel(v, exact) < 0.01,
            "{name}: mesh volume {v} vs exact {exact}"
        );
    }
}

fn test_board() -> BoardSpec {
    BoardSpec {
        name: "BOARD".into(),
        outline: brep::rounded_rect(0.0, 0.0, 50.0, 40.0, 3.0),
        cutouts: vec![
            brep::rounded_rect(20.0, 15.0, 30.0, 18.0, 1.5),
            brep::polygon(&[[40.0, 30.0], [45.0, 30.0], [42.5, 35.0]]),
        ],
        holes: vec![
            (4.0, 4.0, 3.2),
            (46.0, 4.0, 3.2),
            (46.0, 36.0, 3.2),
            (4.0, 36.0, 3.2),
            (10.0, 20.0, 0.8),
        ],
        slots: vec![(30.0, 8.0, 36.0, 8.0, 1.2), (12.0, 33.0, 15.0, 37.0, 1.0)],
        thickness: 1.6,
        color: Some([0.05, 0.35, 0.1]),
    }
}

#[test]
fn board_solid_topology_and_volume() {
    let b = test_board();
    let (text, rep) = export_assembly(
        &b,
        &BTreeMap::new(),
        &[],
        "board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    assert_eq!(rep.instances, 0);
    let f = assert_valid("board", &text);
    let solids = check_solids(&f);
    assert_eq!(solids.len(), 1);
    assert_eq!(solids[0].genus, Some(9), "{:?}", solids[0]); // 5 holes + 2 slots + 2 cutouts
    let (mesh, cov) = tessellate(&text, &MeshOptions::with_tolerance(0.0002, 0.01)).unwrap();
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    let mut loops = vec![b.outline.clone()];
    loops.extend(b.cutouts.iter().cloned());
    for &(x, y, d) in &b.holes {
        loops.push(brep::circle([x, y], d / 2.0));
    }
    for &(x1, y1, x2, y2, w) in &b.slots {
        loops.push(brep::slot([x1, y1], [x2, y2], w));
    }
    let exact = extrusion_volume(&loops, b.thickness);
    assert!(
        rel(mesh.volume(), exact) < 0.002,
        "board volume {} vs {exact}",
        mesh.volume()
    );
    let (lo, hi) = mesh.bbox().unwrap();
    assert!((lo[2] - 0.0).abs() < 1e-4 && (hi[2] - 1.6).abs() < 1e-4);
    assert!((hi[0] - 50.0).abs() < 1e-3 && (hi[1] - 40.0).abs() < 1e-3);
}

fn placements() -> Vec<Placement> {
    let mut v = vec![];
    let mk = |r: &str, m: &str, x, y, rot, side| Placement {
        refdes: r.into(),
        model: m.into(),
        x,
        y,
        rotation_deg: rot,
        side,
        model_offset: Transform::IDENTITY,
    };
    v.push(mk("U1", "qfn16", 15.0, 10.0, 0.0, Side::Top));
    v.push(mk("U2", "soic8", 35.0, 10.0, 90.0, Side::Top));
    v.push(mk("U3", "soic8", 35.0, 25.0, 45.0, Side::Bottom));
    for i in 0..6 {
        v.push(mk(
            &format!("C{}", i + 1),
            "c0603",
            10.0 + 3.0 * i as f64,
            30.0,
            0.0,
            if i % 2 == 0 { Side::Top } else { Side::Bottom },
        ));
    }
    v.push(mk("J1", "conn4", 25.0, 5.0, 180.0, Side::Top));
    v.push(mk("X1", "bspline", 5.0, 12.0, 0.0, Side::Top));
    v.push(mk("M1", "nested", 40.0, 33.0, 30.0, Side::Bottom));
    v
}

fn models() -> BTreeMap<String, p21::StepFile> {
    // round-trip through text so the exporter sees what a file reader would
    synth::catalog()
        .into_iter()
        .map(|(n, f)| (n.to_string(), p21::parse(&f.to_string()).unwrap()))
        .collect()
}

#[test]
fn assembly_export_valid_and_placed() {
    let b = test_board();
    let pls = placements();
    let (text, rep) =
        export_assembly(&b, &models(), &pls, "asm.step", "2026-10-30T00:00:00").unwrap();
    assert_eq!(rep.instances, pls.len());
    assert_eq!(rep.models_merged, 6); // qfn16, soic8, c0603, conn4, bspline, nested
    assert!(rep.skipped.is_empty());
    let f = assert_valid("assembly", &text);

    // every body of each component instance must sit at the placement transform
    let bs = bodies(&f);
    let expected_bodies = 1 + 18 + 2 * 9 + 6 * 3 + 5 + 1 + 2; // board, qfn, 2×soic, 6×chip, conn, bump, nested
    assert_eq!(bs.len(), expected_bodies);
    let u3 = &pls[2];
    let t = u3.transform(b.thickness);
    assert!(
        bs.iter().any(|x| x.transform.approx_eq(&t, 1e-9)),
        "U3 placement not found"
    );
    // nested model: inner instance transform composed with the placement
    let m1 = pls.last().unwrap().transform(b.thickness);
    let inner = m1.then_after(&synth::nested_second_transform());
    assert!(
        bs.iter().any(|x| x.transform.approx_eq(&inner, 1e-9)),
        "nested placement not found"
    );

    // the whole assembly meshes and bottom-side parts end up below the board
    let (mesh, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    assert_eq!(cov.bodies_meshed, expected_bodies);
    let (lo, hi) = mesh.bbox().unwrap();
    assert!(lo[2] < -1.0, "bottom parts below board: {lo:?}");
    assert!(hi[2] > 8.0, "connector above board: {hi:?}");
}

#[test]
fn placement_transform_conventions() {
    let p = Placement {
        refdes: "R".into(),
        model: "m".into(),
        x: 10.0,
        y: 20.0,
        rotation_deg: 90.0,
        side: Side::Top,
        model_offset: Transform::IDENTITY,
    };
    let t = p.transform(1.6);
    let q = t.apply(v3(1.0, 0.0, 0.5));
    assert!((q - v3(10.0, 21.0, 2.1)).len() < 1e-12);
    let pb = Placement {
        side: Side::Bottom,
        rotation_deg: 0.0,
        ..p
    };
    let tb = pb.transform(1.6);
    // bottom: model +Z goes to board -Z, footprint X mirrored, origin on the bottom face
    let q = tb.apply(v3(1.0, 2.0, 0.5));
    assert!((q - v3(9.0, 22.0, -0.5)).len() < 1e-12, "{q:?}");
}

#[test]
fn missing_model_is_reported_not_fatal() {
    let b = test_board();
    let pl = vec![Placement {
        refdes: "U9".into(),
        model: "nope".into(),
        x: 1.0,
        y: 1.0,
        rotation_deg: 0.0,
        side: Side::Top,
        model_offset: Transform::IDENTITY,
    }];
    let (text, rep) = export_assembly(&b, &BTreeMap::new(), &pl, "a.step", "t").unwrap();
    assert_eq!(rep.skipped, vec!["U9".to_string()]);
    assert!(check_syntax(&text).ok());
}

#[test]
fn nested_assembly_bodies() {
    let f = synth::nested_assembly();
    let bs = bodies(&f);
    assert_eq!(bs.len(), 2);
    assert!(bs
        .iter()
        .any(|b| b.transform.approx_eq(&Transform::IDENTITY, 1e-12)));
    assert!(bs.iter().any(|b| b
        .transform
        .approx_eq(&synth::nested_second_transform(), 1e-12)));
    let (mesh, _) = tessellate(&f.to_string(), &MeshOptions::default()).unwrap();
    assert!(rel(mesh.volume(), 2.0) < 1e-6);
}

#[test]
fn validator_catches_broken_topology() {
    let f = synth::box_part(1.0, 1.0, 1.0);
    let mut text = f.to_string();
    // flip one oriented edge
    let pos = text
        .find(",.T.);\n")
        .and_then(|_| text.find("ORIENTED_EDGE"))
        .unwrap();
    let end = pos + text[pos..].find(";").unwrap();
    let seg = text[pos..end].replace(".T.)", ".F.)");
    text.replace_range(pos..end, &seg);
    let g = p21::parse(&text).unwrap();
    assert!(check_solids(&g).iter().any(|s| !s.errors.is_empty()));
    // dangling reference
    let bad = f.to_string().replacen("#1=", "#999999=", 1);
    assert!(!check_syntax(&bad).ok());
}

/// A solid written as a simple `BREP_WITH_VOIDS(name, outer, (voids))`
/// instance (as several CAD exporters write it) is a body: its outer shell is
/// meshed like the same solid written as `MANIFOLD_SOLID_BREP`, the cavity is
/// not drawn. Before, such a model failed with "no solid or shell bodies".
#[test]
fn solid_with_voids_in_simple_form_is_meshed_by_its_outer_shell() {
    let mut ids = (0u64, 0u64);
    let f = tr_3d::assembly::part_file(
        "HOLLOW",
        |wr| {
            let outer = brep::extrude(
                wr,
                Transform::IDENTITY,
                &[brep::rect(-2.0, -1.5, 2.0, 1.5)],
                0.0,
                2.0,
                "hollow",
            );
            // the cavity's solid is written but listed by no representation
            let inner = brep::extrude(
                wr,
                Transform::IDENTITY,
                &[brep::rect(-1.0, -0.5, 1.0, 0.5)],
                0.5,
                1.5,
                "cavity",
            );
            ids = (outer, inner);
            vec![outer]
        },
        None,
    );
    let (outer, inner) = ids;
    let shell = |id: u64| {
        f.get(id)
            .and_then(|r| r.part("MANIFOLD_SOLID_BREP"))
            .and_then(|p| p.params.get(1))
            .and_then(|x| x.as_ref_id())
            .expect("shell of the solid")
    };
    let (so, si) = (shell(outer), shell(inner));
    let plain = f.to_string();
    let void = f.max_id() + 1;
    let line = plain
        .lines()
        .find(|l| l.starts_with(&format!("#{outer}=")))
        .expect("solid record")
        .to_string();
    let text = plain.replacen(
        &line,
        &format!(
            "#{outer}=BREP_WITH_VOIDS('hollow',#{so},(#{void}));\n#{void}=ORIENTED_CLOSED_SHELL('',*,#{si},.F.);"
        ),
        1,
    );
    assert!(!text.contains(&line), "solid record replaced");
    let g = p21::parse(&text).expect("parse");
    let b = bodies(&g);
    assert_eq!(b.len(), 1, "one body");
    assert_eq!(b[0].shell, so, "the outer shell is the body");
    let o = MeshOptions::default();
    let (m0, _) = tessellate(&plain, &o).expect("plain solid meshes");
    let (m1, c1) = tessellate(&text, &o).expect("solid with voids meshes");
    assert_eq!(c1.bodies, 1);
    assert_eq!(c1.bodies_meshed, 1);
    assert_eq!(c1.faces_failed, 0);
    assert_eq!(
        m1.indices.len(),
        m0.indices.len(),
        "same mesh as the plain solid"
    );
    let bb = |m: &tr_3d::mesh::Mesh| {
        m.positions
            .iter()
            .fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |a, p| {
                [
                    a[0].min(p[0]),
                    a[1].max(p[0]),
                    a[2].min(p[2]),
                    a[3].max(p[2]),
                ]
            })
    };
    let r = bb(&m1);
    assert!(
        (r[0] + 2.0).abs() < 1e-4 && (r[1] - 2.0).abs() < 1e-4,
        "x extent {r:?}"
    );
    assert!(
        r[2].abs() < 1e-4 && (r[3] - 2.0).abs() < 1e-4,
        "z extent {r:?}"
    );
}

/// A capsule whose hemispherical caps have no seam edge: each cap is bounded
/// by one circle only and reaches to its pole (south for the bottom cap, north
/// for the top). Before, the circle was a zero-area line in the face's
/// parameters and the cap came out with no triangles: an open hole on each
/// end (Q-226 phase 6).
#[test]
fn seamless_sphere_caps_are_meshed_up_to_their_pole() {
    for (r, h) in [(0.5, 2.0), (1.25, 0.6), (2.0, 5.0)] {
        let f = synth::seamless_capsule(r, h);
        let want = synth::capsule_volume(r, h);
        for own_only in [true, false] {
            let o = MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.001, 0.002)
            };
            let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
            let tag = format!("r {r} h {h} own_only {own_only}");
            assert_eq!(
                (cov.faces, cov.faces_failed, m.open_edges()),
                (3, 0, 0),
                "{tag}: {}",
                cov.report()
            );
            // polygons inscribed with a sagitta of at most the chord tolerance (0.002 mm)
            assert!(
                ((m.volume() - want) / want).abs() < 4.0 / 3.0 * 0.002 / r,
                "{tag}: volume {} vs {want}",
                m.volume()
            );
        }
        // each cap alone: the triangulation path, the area of a hemisphere
        let caps: Vec<u64> = f
            .ids_of("ADVANCED_FACE")
            .filter(|&id| {
                f.get(id)
                    .and_then(|r| r.params().get(2).and_then(|x| x.as_ref_id()))
                    .and_then(|s| f.get(s))
                    .is_some_and(|s| s.is("SPHERICAL_SURFACE"))
            })
            .collect();
        assert_eq!(caps.len(), 2);
        for cap in caps {
            let (fm, path) = tr_3d::facemesh::mesh_face_with(&f, cap, 0.002, false).expect("cap");
            assert_eq!(path, tr_3d::facemesh::FacePath::Cdt, "r {r} cap #{cap}");
            let want_a = 2.0 * PI * r * r;
            let a: f64 = fm
                .indices
                .chunks(3)
                .map(|t| {
                    let p = |i: u32| fm.positions[i as usize].map(|x| x as f64);
                    let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                    let (u, v) = (
                        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                    );
                    let n = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
                })
                .sum();
            assert!(
                ((a - want_a) / want_a).abs() < 4.0 / 3.0 * 0.002 / r,
                "r {r} cap #{cap}: area {a} vs {want_a}"
            );
        }
    }
}

/// A bent tube (torus part closed by two discs) whose torus face has no seam
/// edge: its two boundaries are tube cross-sections, each winding once around
/// the tube (the torus's second parameter). The face is the band between them
/// in that parameter. Before, both boundaries were zero-area lines in the
/// face's parameters and the face came out with no triangles at all: the tube
/// was drawn as two lone discs, every circle edge open (Q-226 phase 6).
#[test]
fn seamless_tube_bends_are_meshed_as_the_band_around_the_tube() {
    for (big, small, angle) in [(1.71, 0.7, PI / 2.0), (3.0, 0.5, PI), (2.0, 1.0, 1.0)] {
        let f = synth::bent_tube(big, small, angle);
        let want = synth::bent_tube_volume(big, small, angle);
        for own_only in [true, false] {
            let o = MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.001, 0.002)
            };
            let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
            let tag = format!("big {big} small {small} angle {angle} own_only {own_only}");
            assert_eq!(
                (cov.faces, cov.faces_failed, m.open_edges()),
                (3, 0, 0),
                "{tag}: {}",
                cov.report()
            );
            // the tube's cross-section is a polygon inscribed with a sagitta of at most the
            // chord tolerance (0.002 mm here): its area falls short by at most 4/3·tol/small
            assert!(
                ((m.volume() - want) / want).abs() < 4.0 / 3.0 * 0.002 / small,
                "{tag}: volume {} vs {want}",
                m.volume()
            );
        }
        let torus = f
            .ids_of("ADVANCED_FACE")
            .find(|&id| {
                f.get(id)
                    .and_then(|r| r.params().get(2).and_then(|x| x.as_ref_id()))
                    .and_then(|s| f.get(s))
                    .is_some_and(|s| s.is("TOROIDAL_SURFACE"))
            })
            .expect("torus face");
        let (fm, path) = tr_3d::facemesh::mesh_face_with(&f, torus, 0.002, false).expect("torus");
        assert_eq!(
            path,
            tr_3d::facemesh::FacePath::Cdt,
            "big {big} angle {angle}"
        );
        // area of the swept tube surface (Pappus): 2π·small · big·angle
        let want_a = 2.0 * PI * small * big * angle;
        let a: f64 = fm
            .indices
            .chunks(3)
            .map(|t| {
                let p = |i: u32| fm.positions[i as usize].map(|x| x as f64);
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum();
        assert!(
            ((a - want_a) / want_a).abs() < 4.0 / 3.0 * 0.002 / small,
            "big {big} angle {angle}: torus area {a} vs {want_a}"
        );
    }
}

/// Q-226: a turned part whose side face has no seam edge – a cylinder or cone
/// ring bounded only by the two full cap circles – is the parameter band
/// between both circles. Before, each circle was a separate zero-area loop in
/// the face's parameters, the triangulation refused the face and the
/// fallback drew it folded (bad winding, normals against the triangles).
#[test]
fn a_seamless_torus_half_between_its_equators_is_the_half_its_boundaries_bound() {
    // both equator circles lie half a tube period apart, so the band between them could be
    // either half; the face is the half on the side its boundaries' orientation gives
    for (big, small) in [(6.5, 0.5), (3.0, 1.0), (1.2, 0.4)] {
        for upper in [true, false] {
            let f = synth::half_torus(big, small, upper);
            let want = synth::half_torus_volume(big, small);
            let tag = format!("big {big} small {small} upper {upper}");
            for own_only in [true, false] {
                let o = MeshOptions {
                    own_only,
                    ..MeshOptions::with_tolerance(0.001, 0.002)
                };
                let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
                assert_eq!(
                    (cov.faces, cov.faces_failed, m.open_edges()),
                    (2, 0, 0),
                    "{tag} own_only {own_only}: {}",
                    cov.report()
                );
                // the tube's cross-section is a polygon inscribed with a sagitta of at most the
                // chord tolerance (0.002 mm): its area falls short by at most 4/3·tol/small
                assert!(
                    ((m.volume() - want) / want).abs() < 4.0 / 3.0 * 0.002 / small,
                    "{tag} own_only {own_only}: volume {} vs {want}",
                    m.volume()
                );
                // every edge used once in each direction (consistent winding)
                let mut id: BTreeMap<[u32; 3], u32> = BTreeMap::new();
                let w: Vec<u32> = m
                    .positions
                    .iter()
                    .map(|p| {
                        let n = id.len() as u32;
                        *id.entry(p.map(f32::to_bits)).or_insert(n)
                    })
                    .collect();
                let mut dir: BTreeMap<(u32, u32), i32> = BTreeMap::new();
                for t in m.indices.chunks(3) {
                    for k in 0..3 {
                        let (a, b) = (w[t[k] as usize], w[t[(k + 1) % 3] as usize]);
                        if a != b {
                            *dir.entry((a, b)).or_insert(0) += 1;
                        }
                    }
                }
                let bad = dir.values().filter(|&&c| c > 1).count();
                assert_eq!(
                    bad, 0,
                    "{tag} own_only {own_only}: edges used twice in one direction"
                );
            }
            // the torus face alone: triangulated, every point on the kept side of z = 0
            let torus = f
                .ids_of("ADVANCED_FACE")
                .find(|&id| {
                    f.get(id)
                        .and_then(|r| r.params().get(2).and_then(|x| x.as_ref_id()))
                        .and_then(|s| f.get(s))
                        .is_some_and(|s| s.is("TOROIDAL_SURFACE"))
                })
                .expect("torus face");
            let (fm, path) =
                tr_3d::facemesh::mesh_face_with(&f, torus, 0.002, false).expect("torus");
            assert_eq!(path, tr_3d::facemesh::FacePath::Cdt, "{tag}");
            let side = if upper { 1.0f32 } else { -1.0 };
            let worst = fm
                .positions
                .iter()
                .map(|p| p[2] * side)
                .fold(f32::MAX, f32::min);
            assert!(
                worst > -1e-5,
                "{tag}: torus face reaches z {} on the wrong side",
                worst * side
            );
            // area of half a torus surface: 2π²·big·small
            let a: f64 = fm
                .indices
                .chunks(3)
                .map(|t| {
                    let p = |i: u32| fm.positions[i as usize].map(|x| x as f64);
                    let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                    let (u, v) = (
                        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                    );
                    let n = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
                })
                .sum();
            let want_a = 2.0 * PI * PI * big * small;
            assert!(
                ((a - want_a) / want_a).abs() < 0.01,
                "{tag}: area {a} vs {want_a}"
            );
        }
    }
}

#[test]
fn seamless_ring_faces_are_meshed_as_the_band_between_their_circles() {
    for (r0, r1, h) in [(1.5, 1.5, 2.0), (1.0, 2.0, 2.0), (2.5, 0.75, 1.2)] {
        let f = synth::seamless_frustum(r0, r1, h);
        let want = synth::cone_frustum_volume(r0, r1, h);
        for own_only in [true, false] {
            let o = MeshOptions {
                own_only,
                ..MeshOptions::with_tolerance(0.001, 0.002)
            };
            let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
            let tag = format!("r0 {r0} r1 {r1} h {h} own_only {own_only}");
            assert_eq!(
                (cov.faces, cov.faces_failed, m.open_edges()),
                (3, 0, 0),
                "{tag}: {}",
                cov.report()
            );
            assert!(
                ((m.volume() - want) / want).abs() < 2e-3,
                "{tag}: volume {} vs {want}",
                m.volume()
            );
            // every edge used once in each direction (consistent winding)
            let mut id: BTreeMap<[u32; 3], u32> = BTreeMap::new();
            let w: Vec<u32> = m
                .positions
                .iter()
                .map(|p| {
                    let n = id.len() as u32;
                    *id.entry(p.map(f32::to_bits)).or_insert(n)
                })
                .collect();
            let mut dir: BTreeMap<(u32, u32), i32> = BTreeMap::new();
            for t in m.indices.chunks(3) {
                for k in 0..3 {
                    let (a, b) = (w[t[k] as usize], w[t[(k + 1) % 3] as usize]);
                    if a != b {
                        *dir.entry((a, b)).or_insert(0) += 1;
                    }
                }
            }
            let bad = dir.values().filter(|&&c| c > 1).count();
            assert_eq!(bad, 0, "{tag}: edges used twice in one direction");
        }
        // the side face itself takes the triangulation path, not the fallback
        let side = f
            .ids_of("ADVANCED_FACE")
            .find(|&id| {
                let s = f
                    .get(id)
                    .and_then(|r| r.params().get(2).and_then(|x| x.as_ref_id()))
                    .and_then(|s| f.get(s));
                s.is_some_and(|s| s.is("CYLINDRICAL_SURFACE") || s.is("CONICAL_SURFACE"))
            })
            .expect("side face");
        let (fm, path) = tr_3d::facemesh::mesh_face_with(&f, side, 0.002, false).expect("side");
        assert_eq!(path, tr_3d::facemesh::FacePath::Cdt, "r0 {r0} r1 {r1}");
        let lateral = PI * (r0 + r1) * ((r1 - r0) * (r1 - r0) + h * h).sqrt();
        let a: f64 = fm
            .indices
            .chunks(3)
            .map(|t| {
                let p = |i: u32| fm.positions[i as usize].map(|x| x as f64);
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum();
        assert!(
            ((a - lateral) / lateral).abs() < 2e-3,
            "r0 {r0} r1 {r1}: side area {a} vs {lateral}"
        );
    }
}

/// Edges used twice in the same direction after welding coincident positions (0 = the winding
/// is consistent across faces).
fn same_direction_edges(m: &tr_3d::mesh::Mesh) -> usize {
    let mut id: BTreeMap<[u32; 3], u32> = BTreeMap::new();
    let w: Vec<u32> = m
        .positions
        .iter()
        .map(|p| {
            let n = id.len() as u32;
            *id.entry(p.map(f32::to_bits)).or_insert(n)
        })
        .collect();
    let mut dir: BTreeMap<(u32, u32), i32> = BTreeMap::new();
    for t in m.indices.chunks(3) {
        for k in 0..3 {
            let (a, b) = (w[t[k] as usize], w[t[(k + 1) % 3] as usize]);
            if a != b {
                *dir.entry((a, b)).or_insert(0) += 1;
            }
        }
    }
    dir.values().filter(|&&c| c > 1).count()
}

#[test]
fn a_free_form_face_whose_sense_flag_contradicts_its_loop_follows_its_loop() {
    // Q-226 phase 8: a kernel wrote a B-spline face with the wrong same_sense flag – its loop
    // (and every neighbour's use of the shared edges) says the face normal points out, the flag
    // says in. The face was meshed reversed against all its neighbours.
    let (l, w, h, bump) = (3.0, 2.0, 1.0, 0.5);
    let good = synth::bspline_bump(l, w, h, bump);
    let face = good
        .ids_of("ADVANCED_FACE")
        .find(|&id| {
            good.get(id)
                .and_then(|r| r.params().get(2).and_then(|x| x.as_ref_id()))
                .and_then(|s| good.get(s))
                .is_some_and(|s| {
                    s.type_names()
                        .iter()
                        .any(|t| t.contains("B_SPLINE_SURFACE"))
                })
        })
        .expect("B-spline face");
    let text = good.to_string();
    let line = text
        .lines()
        .find(|ln| ln.starts_with(&format!("#{face}=")) || ln.starts_with(&format!("#{face} =")))
        .expect("face line")
        .to_string();
    assert!(line.ends_with(".T.);"), "{line}");
    let bad = text.replacen(&line, &format!("{}.F.);", &line[..line.len() - 5]), 1);
    assert_ne!(bad, text);
    let want = synth::bspline_bump_volume(l, w, h, bump);
    for own_only in [true, false] {
        let o = MeshOptions {
            own_only,
            ..MeshOptions::with_tolerance(0.001, 0.002)
        };
        let (m, cov) = tessellate(&bad, &o).unwrap();
        let tag = format!("own_only {own_only}");
        assert_eq!(
            (cov.faces, cov.faces_failed, m.open_edges()),
            (6, 0, 0),
            "{tag}: {}",
            cov.report()
        );
        assert_eq!(
            same_direction_edges(&m),
            0,
            "{tag}: edges used twice in one direction"
        );
        assert!(
            ((m.volume() - want) / want).abs() < 2e-3,
            "{tag}: volume {} vs {want}",
            m.volume()
        );
    }
}

/// Q-226 phase 9: a cylinder patch far from the origin whose top-left corner ends in a tiny,
/// nearly straight edge (a fillet run-out a few µm wide): its samples and the left line form
/// slivers narrower than the f32 grid of the positions.
fn cylinder_patch_with_runout(same_sense: bool, wiggle: f64) -> p21::StepFile {
    use tr_3d::brep::{Curve, SolidBuilder, Surface};
    use tr_3d::geom::V3;
    let (cx, r, h) = (8.0, 0.7, 10.7);
    let (ul, ur, run) = (0.481594_f64, 5.801591_f64, 0.0027);
    let at = |u: f64, z: f64| v3(cx + r * u.cos(), r * u.sin(), z);
    tr_3d::assembly::part_file(
        "RUNOUT",
        |wr| {
            let mut sb = SolidBuilder::new(wr, Transform::IDENTITY);
            let bl = sb.vertex(at(ul, 0.0));
            let br = sb.vertex(at(ur, 0.0));
            let tr = sb.vertex(at(ur, h));
            let tl = sb.vertex(at(ul + wiggle, h));
            let c = sb.vertex(at(ul, h - run));
            let circ = |z: f64| Curve::Circle {
                center: v3(cx, 0.0, z),
                axis: V3::Z,
                xdir: V3::X,
                radius: r,
            };
            let bottom = sb.edge(bl, br, &circ(0.0));
            let right = sb.edge(br, tr, &Curve::Line);
            let top = sb.edge(tl, tr, &circ(h));
            let n = 8;
            let ctrl: Vec<V3> = (0..n)
                .map(|i| {
                    let t = i as f64 / (n - 1) as f64;
                    at(ul + wiggle * (1.0 - t) * (1.0 - t), h - run * t)
                })
                .collect();
            let mut knots = vec![0.0];
            let mut mults = vec![4];
            for k in 1..(n - 3) {
                knots.push(k as f64 / (n - 3) as f64);
                mults.push(1);
            }
            knots.push(1.0);
            mults.push(4);
            let runout = sb.edge(
                tl,
                c,
                &Curve::BSpline {
                    degree: 3,
                    ctrl,
                    knots,
                    mults,
                },
            );
            let left = sb.edge(c, bl, &Curve::Line);
            let lp = vec![
                (bottom, true),
                (right, true),
                (top, false),
                (runout, true),
                (left, true),
            ];
            let lp = if same_sense {
                lp
            } else {
                lp.into_iter().rev().map(|(e, f)| (e, !f)).collect()
            };
            sb.face(
                &Surface::Cylinder {
                    origin: v3(cx, 0.0, 0.0),
                    axis: V3::Z,
                    xdir: V3::X,
                    radius: r,
                },
                same_sense,
                &[lp],
            );
            vec![sb.finish("runout")]
        },
        None,
    )
}

#[test]
fn slivers_of_a_tiny_corner_runout_keep_the_winding_of_their_face() {
    // Q-226 phase 9: the run-out samples and the straight side
    // form slivers a few µm wide at 8 mm from the origin; their own normals are f32 rounding
    // noise and the per-triangle winding fix flipped some of them against their neighbours
    // (1 to 3 edges used twice in one direction before the fix, for each of these wiggles).
    for same_sense in [true, false] {
        for wiggle in [2e-6, 4e-6, 8e-6, 1e-5] {
            let f = cylinder_patch_with_runout(same_sense, wiggle);
            for own_only in [true, false] {
                let o = MeshOptions {
                    own_only,
                    ..MeshOptions::with_tolerance(0.05, 0.1)
                };
                let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
                let tag = format!("same_sense {same_sense} wiggle {wiggle} own_only {own_only}");
                assert_eq!(
                    (cov.faces, cov.faces_failed),
                    (1, 0),
                    "{tag}: {}",
                    cov.report()
                );
                assert_eq!(
                    same_direction_edges(&m),
                    0,
                    "{tag}: edges used twice in one direction"
                );
            }
        }
    }
}

/// One free-form face whose u = 1 side collapses to a single point (all its control points
/// coincide): a rounded box corner written as a B-spline patch over three edges – the rim
/// curve at v = 0, the rim curve at v = 1 and the u = 0 side; the two rim edges meet at
/// the pole.
fn corner_patch_with_collapsed_side(same_sense: bool, r: f64, lift: f64) -> p21::StepFile {
    use tr_3d::brep::{Curve, SolidBuilder, Surface};
    let row = |z: f64, k: f64| vec![v3(r * k, 0.0, z), v3(r * k, r * k, z), v3(0.0, r * k, z)];
    let pole = v3(0.0, 0.0, r);
    // the collapsed row as a kernel writes it: equal within rounding, so the derivative along
    // the side is not exactly zero and the evaluated normal there points anywhere
    let eps = 1e-9 * r;
    let ctrl = vec![
        row(0.0, 1.0),
        row(r * lift, 1.0),
        vec![
            pole,
            pole + v3(0.0, -eps, 0.0),
            pole + v3(0.0, -2.0 * eps, 0.0),
        ],
    ];
    tr_3d::assembly::part_file(
        "CORNER",
        |wr| {
            let mut sb = SolidBuilder::new(wr, Transform::IDENTITY);
            let a = sb.vertex(ctrl[0][0]);
            let b = sb.vertex(ctrl[0][2]);
            let p = sb.vertex(pole);
            let bez = |c: Vec<tr_3d::geom::V3>| Curve::BSpline {
                degree: 2,
                ctrl: c,
                knots: vec![0.0, 1.0],
                mults: vec![3, 3],
            };
            let e_v0 = sb.edge(a, p, &bez(vec![ctrl[0][0], ctrl[1][0], pole]));
            let e_v1 = sb.edge(b, p, &bez(vec![ctrl[0][2], ctrl[1][2], ctrl[2][2]]));
            let e_u0 = sb.edge(a, b, &bez(ctrl[0].clone()));
            // counter-clockwise in (u, v): along v = 0 to the pole, back along v = 1, down u = 0
            let lp = vec![(e_v0, true), (e_v1, false), (e_u0, false)];
            let lp = if same_sense {
                lp
            } else {
                lp.into_iter().rev().map(|(e, f)| (e, !f)).collect()
            };
            sb.face(
                &Surface::BSpline {
                    du: 2,
                    dv: 2,
                    ctrl: ctrl.clone(),
                    uknots: vec![0.0, 1.0],
                    umults: vec![3, 3],
                    vknots: vec![0.0, 1.0],
                    vmults: vec![3, 3],
                },
                same_sense,
                &[lp],
            );
            vec![sb.finish("corner")]
        },
        None,
    )
}

#[test]
fn a_free_form_corner_patch_with_a_collapsed_side_keeps_its_winding_at_the_pole() {
    // Q-226 phase 9: the pole of such a patch projected to one end of the collapsed side,
    // so its (u, v) loop cut the corner with a straight chord between the two rim edges; the
    // evaluated normal at the pole (cross product with a zero derivative) is noise, and the
    // per-triangle winding fix took it from a pole vertex: triangles at the pole were folded
    // against their neighbours (board corpus: 4 + 1 edges per such face).
    for same_sense in [true, false] {
        for (r, lift) in [(0.1525, 1.0), (1.0, 1.0), (0.5, 0.6), (2.0, 1.4)] {
            let f = corner_patch_with_collapsed_side(same_sense, r, lift);
            for own_only in [true, false] {
                let o = MeshOptions {
                    own_only,
                    ..MeshOptions::with_tolerance(r * 0.06, 0.1)
                };
                let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
                let tag = format!("same_sense {same_sense} r {r} lift {lift} own_only {own_only}");
                assert_eq!(
                    (cov.faces, cov.faces_failed),
                    (1, 0),
                    "{tag}: {}",
                    cov.report()
                );
                assert_eq!(
                    same_direction_edges(&m),
                    0,
                    "{tag}: edges used twice in one direction"
                );
                // every triangle faces the same side as the surface normal of the face
                let mut against = 0;
                for t in m.indices.chunks(3) {
                    let p = |i: u32| {
                        let q = m.positions[i as usize];
                        v3(q[0] as f64, q[1] as f64, q[2] as f64)
                    };
                    let g = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                    let c = (p(t[0]) + p(t[1]) + p(t[2])) * (1.0 / 3.0);
                    // the patch bulges away from the box centre (0, 0, 0): σu × σv points
                    // inwards, the face normal outwards when same_sense is false
                    let out = g.dot(c) > 0.0;
                    if g.len() > 1e-9 * r * r && out == same_sense {
                        against += 1;
                    }
                }
                assert_eq!(against, 0, "{tag}: triangles against the face normal");
            }
        }
    }
}

/// One free-form face: a narrow band along a quarter arc (radius 1, width `w`), slightly
/// bowed out of its plane by `bow` – a B-spline strip that bends within its own plane. Its
/// rim edges are sampled to a chord tolerance larger than the band's width, so a chord of
/// one rim passes beyond the other rim.
fn band_bent_in_its_plane(same_sense: bool, w: f64, bow: f64) -> p21::StepFile {
    use tr_3d::brep::{Curve, SolidBuilder, Surface};
    // ctrl[i][j]: u (along the arc, degree 2) row i, v (across the band, degree 1) column j
    let arc = |r: f64| vec![v3(r, 0.0, 0.0), v3(r, r, bow), v3(0.0, r, 0.0)];
    let (inner, outer) = (arc(1.0), arc(1.0 + w));
    let ctrl: Vec<Vec<tr_3d::geom::V3>> = (0..3).map(|i| vec![inner[i], outer[i]]).collect();
    tr_3d::assembly::part_file(
        "BAND",
        |wr| {
            let mut sb = SolidBuilder::new(wr, Transform::IDENTITY);
            let (a0, a1) = (sb.vertex(inner[0]), sb.vertex(inner[2]));
            let (b0, b1) = (sb.vertex(outer[0]), sb.vertex(outer[2]));
            let bez = |c: Vec<tr_3d::geom::V3>| Curve::BSpline {
                degree: 2,
                ctrl: c,
                knots: vec![0.0, 1.0],
                mults: vec![3, 3],
            };
            let e_v0 = sb.edge(a0, a1, &bez(inner.clone()));
            let e_u1 = sb.edge(a1, b1, &Curve::Line);
            let e_v1 = sb.edge(b0, b1, &bez(outer.clone()));
            let e_u0 = sb.edge(a0, b0, &Curve::Line);
            // counter-clockwise in (u, v): inner rim, u = 1 side, outer rim back, u = 0 side
            let lp = vec![(e_v0, true), (e_u1, true), (e_v1, false), (e_u0, false)];
            let lp = if same_sense {
                lp
            } else {
                lp.into_iter().rev().map(|(e, f)| (e, !f)).collect()
            };
            sb.face(
                &Surface::BSpline {
                    du: 2,
                    dv: 1,
                    ctrl: ctrl.clone(),
                    uknots: vec![0.0, 1.0],
                    umults: vec![3, 3],
                    vknots: vec![0.0, 1.0],
                    vmults: vec![2, 2],
                },
                same_sense,
                &[lp],
            );
            vec![sb.finish("band")]
        },
        None,
    )
}

#[test]
fn a_narrow_band_bent_in_its_own_plane_has_no_folded_triangles() {
    // Q-226 phase 9: a long triangle across such a band (two corners on one rim, one on the
    // other) has its image turned over when the rim's chord passes beyond the other rim; no
    // refinement unfolds it (the rim edges are never split), and the per-triangle winding fix
    // turned it against its neighbours (board corpus: a face on a uv strip 1 x 0.001 of its
    // B-spline, 4 + 1 edges used twice in one direction; here 4–26 without the fix).
    for same_sense in [true, false] {
        for (w, bow) in [
            (0.01, 0.1),
            (0.005, 0.2),
            (0.02, 0.2),
            (0.05, 0.1),
            (0.02, 0.05),
        ] {
            let f = band_bent_in_its_plane(same_sense, w, bow);
            for own_only in [true, false] {
                let o = MeshOptions {
                    own_only,
                    ..MeshOptions::with_tolerance(0.1, 0.05)
                };
                let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
                let tag = format!("same_sense {same_sense} w {w} bow {bow} own_only {own_only}");
                assert_eq!(
                    (cov.faces, cov.faces_failed),
                    (1, 0),
                    "{tag}: {}",
                    cov.report()
                );
                assert_eq!(
                    same_direction_edges(&m),
                    0,
                    "{tag}: edges used twice in one direction"
                );
            }
        }
    }
}

/// One free-form face like a kernel's corner patch over a thin, twisted wedge: a biquadratic
/// B-spline whose u = 1 side collapses to one point (the pole), bounded by the v = 0 rim to the
/// pole, a trim curve from the pole back to the u = 0 side (a polyline of `n` segments through
/// surface points at v = 1 − `dip`·sin²(πu)·(1 − u)) and the u = 0 side. `sx` is the width of
/// the wedge, `twist` lifts the middle column of the patch out of its rows.
fn twisted_wedge_patch(same_sense: bool, sx: f64, dip: f64, n: usize, twist: f64) -> p21::StepFile {
    use tr_3d::brep::{Curve, SolidBuilder, Surface};
    use tr_3d::geom::V3;
    let row = |z: f64| vec![v3(sx, 0.0, z), v3(sx, 1.0, z + twist), v3(0.0, 1.0, z)];
    let pole = v3(0.0, 0.0, 1.0);
    let eps = 1e-9;
    let ctrl = vec![
        row(0.0),
        row(0.6),
        vec![
            pole,
            pole + v3(0.0, -eps, 0.0),
            pole + v3(0.0, -2.0 * eps, 0.0),
        ],
    ];
    let bez2 = |c: [V3; 3], t: f64| {
        c[0] * ((1.0 - t) * (1.0 - t)) + c[1] * (2.0 * t * (1.0 - t)) + c[2] * (t * t)
    };
    let at = |u: f64, v: f64| {
        let col = |j: usize| bez2([ctrl[0][j], ctrl[1][j], ctrl[2][j]], u);
        bez2([col(0), col(1), col(2)], v)
    };
    let mut trim: Vec<V3> = (0..=n)
        .map(|i| {
            let u = 1.0 - i as f64 / n as f64;
            at(u, 1.0 - dip * (PI * u).sin().powi(2) * (1.0 - u))
        })
        .collect();
    trim[0] = pole;
    trim[n] = ctrl[0][2];
    tr_3d::assembly::part_file(
        "WEDGE",
        |wr| {
            let mut sb = SolidBuilder::new(wr, Transform::IDENTITY);
            let a = sb.vertex(ctrl[0][0]);
            let c = sb.vertex(ctrl[0][2]);
            let p = sb.vertex(pole);
            let bez = |c: Vec<V3>| Curve::BSpline {
                degree: 2,
                ctrl: c,
                knots: vec![0.0, 1.0],
                mults: vec![3, 3],
            };
            let e_rim = sb.edge(a, p, &bez(vec![ctrl[0][0], ctrl[1][0], pole]));
            let mut mults = vec![1; n + 1];
            (mults[0], mults[n]) = (2, 2);
            let e_trim = sb.edge(
                p,
                c,
                &Curve::BSpline {
                    degree: 1,
                    ctrl: trim.clone(),
                    knots: (0..=n).map(|i| i as f64).collect(),
                    mults,
                },
            );
            let e_side = sb.edge(a, c, &bez(ctrl[0].clone()));
            // counter-clockwise in (u, v): along v = 0 to the pole, the trim back, down u = 0
            let lp = vec![(e_rim, true), (e_trim, true), (e_side, false)];
            let lp = if same_sense {
                lp
            } else {
                lp.into_iter().rev().map(|(e, f)| (e, !f)).collect()
            };
            sb.face(
                &Surface::BSpline {
                    du: 2,
                    dv: 2,
                    ctrl: ctrl.clone(),
                    uknots: vec![0.0, 1.0],
                    umults: vec![3, 3],
                    vknots: vec![0.0, 1.0],
                    vmults: vec![3, 3],
                },
                same_sense,
                &[lp],
            );
            vec![sb.finish("wedge")]
        },
        None,
    )
}

#[test]
fn a_fan_of_thin_triangles_towards_a_collapsed_side_keeps_the_winding_of_its_face() {
    // Q-226 phase 9: next to the pole of a twisted wedge patch the CDT fans one inner point out
    // to the densely sampled trim curve. Each fan triangle is long and thin in (u, v) and its
    // image is turned nearly edge-on, so its stored winding was noise; the minority fix judged
    // the triangle's own (u, v) shape (a sliver) as no firm orientation and left it turned
    // against its neighbours (board corpus: a face of four identical connector models, 4 + 10
    // edges used twice in one direction each; here 2–5 without the fix).
    for same_sense in [true, false] {
        for (sx, dip, n) in [
            (0.1, 0.03, 16),
            (0.15, 0.0, 48),
            (0.15, 0.1, 48),
            (0.3, 0.03, 48),
        ] {
            let f = twisted_wedge_patch(same_sense, sx, dip, n, 0.3);
            for own_only in [true, false] {
                let o = MeshOptions {
                    own_only,
                    ..MeshOptions::with_tolerance(0.06, 0.1)
                };
                let (m, cov) = tessellate(&f.to_string(), &o).unwrap();
                let tag =
                    format!("same_sense {same_sense} sx {sx} dip {dip} n {n} own_only {own_only}");
                assert_eq!(
                    (cov.faces, cov.faces_failed),
                    (1, 0),
                    "{tag}: {}",
                    cov.report()
                );
                assert_eq!(
                    same_direction_edges(&m),
                    0,
                    "{tag}: edges used twice in one direction"
                );
            }
        }
    }
}
