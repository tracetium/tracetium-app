//! Plane angle units: models written in degrees mesh like their radian originals.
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

fn opts(own_only: bool) -> MeshOptions {
    MeshOptions {
        own_only,
        ..MeshOptions::with_tolerance(0.001, 0.002)
    }
}

#[test]
fn frustum_is_exact() {
    let f = synth::cone_frustum(1.0, 2.0, 2.0);
    let want = synth::cone_frustum_volume(1.0, 2.0, 2.0);
    for own in [false, true] {
        let (m, cov) = tessellate(&f.to_string(), &opts(own)).unwrap();
        assert_eq!(
            (cov.faces, cov.faces_failed, m.open_edges()),
            (4, 0, 0),
            "{}",
            cov.report()
        );
        assert!(
            ((m.volume() - want) / want).abs() < 2e-3,
            "own {own}: {} vs {want}",
            m.volume()
        );
        assert_eq!(cov.angles, Default::default());
    }
}

#[test]
fn degree_files_mesh_like_radian_files() {
    let cyl = synth::cylinder_part(1.0, 2.0);
    let cases: Vec<(&str, tr_3d::p21::StepFile, usize)> = vec![
        ("frustum", synth::cone_frustum(1.0, 2.0, 2.0), 2),
        (
            "trimmed circles",
            synth::with_trimmed_curves(&cyl, false),
            4 * 2,
        ),
        (
            "rect trimmed cylinder",
            synth::with_rect_trimmed_surfaces(&cyl),
            2 * 2,
        ),
        (
            "frustum trimmed",
            synth::with_trimmed_curves(&synth::cone_frustum(1.0, 2.0, 2.0), false),
            2 + 4 * 2,
        ),
        (
            "curve bounded (pcurves on a cylinder)",
            synth::curve_bounded_surfaces(false).0,
            4,
        ),
    ];
    for (name, rad, conv) in cases {
        let deg = synth::to_degrees(&rad);
        let (dt, rt) = (deg.to_string(), rad.to_string());
        assert!(dt.contains("'DEGREE'") && dt != rt);
        if name == "frustum" {
            // semi-angle atan(0.5) = 26.565° is stored in degrees
            assert!(dt.contains("26.56505"), "{dt}");
        }
        if let Ok(d) = std::env::var("ES3D_OUT") {
            std::fs::write(
                format!(
                    "{d}/deg_{}.step",
                    name.replace(' ', "_").replace(['(', ')'], "")
                ),
                &dt,
            )
            .unwrap();
        }
        for own in [false, true] {
            let (mr, cr) = tessellate(&rt, &opts(own)).unwrap();
            let (md, cd) = tessellate(&dt, &opts(own)).unwrap();
            assert_eq!(cr.angles.converted, 0);
            assert!(
                cd.angles.contexts >= 1 && cd.angles.converted == conv,
                "{name}: {:?}",
                cd.angles
            );
            assert_eq!(
                (cd.faces_failed, cd.bodies_boxed),
                (0, 0),
                "{name}: {}",
                cd.report()
            );
            let (vr, vd) = (mr.volume(), md.volume());
            let (ar, ad) = (area(&mr), area(&md));
            assert!(
                (vr - vd).abs() <= 1e-6 * vr.abs().max(1.0) && (ar - ad).abs() <= 1e-6 * ar,
                "{name} own {own}: volume {vr} / {vd}, area {ar} / {ad}"
            );
        }
    }
}

#[test]
fn angle_units_are_read() {
    let deg = synth::to_degrees(&synth::cylinder_part(1.0, 1.0));
    let u = deg
        .ids_of("PLANE_ANGLE_UNIT")
        .map(|id| tr_3d::units::angle_unit_rad(&deg, id).unwrap())
        .collect::<Vec<_>>();
    assert!(
        u.iter()
            .any(|k| (k - std::f64::consts::PI / 180.0).abs() < 1e-15)
            && u.contains(&1.0),
        "{u:?}"
    );
    let (back, rep) = tr_3d::units::normalise_angles(&deg).unwrap();
    assert_eq!(rep.contexts, 1);
    assert!(
        tr_3d::units::normalise_angles(&back).is_none(),
        "normalised file is all radians"
    );
}

#[test]
fn parameter_space_conics_stay_exact() {
    // PCURVE conics in the (u, v) space of a cylinder: u is an angle, so a
    // degree file stretches them in u only. Axis-parallel conics stay
    // ellipses / circles with scaled axes; a turned ellipse is re-fitted
    // (new axes, parameter phase – trims of TRIMMED_CURVEs follow).
    for split in [false, true] {
        for conic in 0..3u8 {
            let (rad, want) = synth::pcurve_conic_patch(conic, split);
            let deg = synth::to_degrees(&rad);
            let dt = deg.to_string();
            let (mr, cr) = tessellate(&rad.to_string(), &opts(true)).unwrap();
            let (md, cd) = tessellate(&dt, &opts(true)).unwrap();
            assert_eq!(
                (cr.faces_failed, cd.faces_failed),
                (0, 0),
                "{}",
                cd.report()
            );
            let (ar, ad) = (area(&mr), area(&md));
            println!("conic {conic} split {split}: exact {want:.6}, radians {ar:.6}, degrees {ad:.6}, {:?}", cd.angles);
            assert!(
                (ar - want).abs() < 2e-3 * want,
                "conic {conic}: radian file {ar} vs {want}"
            );
            if conic == 0 {
                // circle → ellipse in degrees (stretched u)
                assert!(dt.contains("ELLIPSE("), "{dt}");
            }
            assert_eq!(cd.angles.approximate, 0, "{:?}", cd.angles);
            assert!(
                (ar - ad).abs() <= 1e-6 * ar,
                "conic {conic} split {split}: area {ar} / {ad}"
            );
        }
    }
}

/// Start / end points (2D, radians in u) of the trimmed parameter-space
/// conics of every PCURVE, evaluated by hand with the file's angle unit `unit`
/// (radians per unit) – independent of the readers.
fn trim_points(f: &tr_3d::p21::StepFile, unit: f64) -> Vec<(u64, [f64; 2], [f64; 2])> {
    let refs = |id: u64, i: usize| {
        f.get(id)
            .and_then(|r| r.params().get(i))
            .and_then(|p| p.as_ref_id())
    };
    let real = |id: u64, i: usize| {
        f.get(id)
            .and_then(|r| r.params().get(i))
            .and_then(|p| p.as_f64())
    };
    let xy = |id: u64| -> [f64; 2] {
        let l = f.get(id).unwrap().params()[1].as_list().unwrap();
        [l[0].as_f64().unwrap(), l[1].as_f64().unwrap()]
    };
    let mut out = vec![];
    for pc in f.ids_of("PCURVE") {
        let dr = refs(pc, 2).unwrap();
        let tc = f.get(dr).unwrap().params()[1].as_list().unwrap()[0]
            .as_ref_id()
            .unwrap();
        if !f.get(tc).unwrap().is("TRIMMED_CURVE") {
            continue;
        }
        let e = refs(tc, 1).unwrap();
        let pl = refs(e, 1).unwrap();
        let (c, x) = (xy(refs(pl, 1).unwrap()), xy(refs(pl, 2).unwrap()));
        let (a, b) = if f.get(e).unwrap().is("CIRCLE") {
            (real(e, 2).unwrap(), real(e, 2).unwrap())
        } else {
            (real(e, 2).unwrap(), real(e, 3).unwrap())
        };
        let l = x[0].hypot(x[1]);
        let (x, y) = ([x[0] / l, x[1] / l], [-x[1] / l, x[0] / l]);
        let trim = |i: usize| -> f64 {
            let p = &f.get(tc).unwrap().params()[i].as_list().unwrap()[0];
            let tr_3d::p21::Param::Typed(_, v) = p else {
                panic!()
            };
            v.as_f64().unwrap() * unit
        };
        let at = |t: f64| {
            [
                (c[0] + a * t.cos() * x[0] + b * t.sin() * y[0]) * unit,
                c[1] + a * t.cos() * x[1] + b * t.sin() * y[1],
            ]
        };
        out.push((pc, at(trim(2)), at(trim(3))));
    }
    out.sort_by_key(|x| x.0);
    out
}

#[test]
fn trims_of_refitted_conics_keep_their_points() {
    // the degree file evaluated in degrees gives the radian file's trim points
    for conic in 0..3u8 {
        let (rad, _) = synth::pcurve_conic_patch(conic, true);
        let deg = synth::to_degrees(&rad);
        let (pr, pd) = (
            trim_points(&rad, 1.0),
            trim_points(&deg, std::f64::consts::PI / 180.0),
        );
        assert_eq!(pr.len(), 2);
        assert_eq!(pr.len(), pd.len());
        for ((i, a0, a1), (j, b0, b1)) in pr.iter().zip(&pd) {
            assert_eq!(i, j);
            for (p, q) in [(a0, b0), (a1, b1)] {
                assert!(
                    (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-9,
                    "conic {conic} pcurve {i}: {p:?} vs {q:?}"
                );
            }
        }
    }
}

/// Q-226: the records the angle normalisation adds get their ids in a fixed order, so the same degree file gives
/// the same normalised file every time (a hash order of the converted records made the ids – and so the order of
/// a model's mesh – differ from run to run on the corpus). Each hash map in the process gets its own keys, so
/// repeated calls see different orders. (These synthetic files add at most one record each; the corpus probe
/// shows the multi-record case, tests-local/q226/README.md phase 9 step 6.)
#[test]
fn angle_normalisation_is_repeatable() {
    let mut files = vec![
        synth::with_trimmed_curves(&synth::cone_frustum(1.0, 2.0, 2.0), false),
        synth::curve_bounded_surfaces(false).0,
    ];
    for conic in 0..3u8 {
        files.push(synth::pcurve_conic_patch(conic, true).0);
    }
    for rad in files {
        let deg = synth::to_degrees(&rad);
        let (first, rep) = tr_3d::units::normalise_angles(&deg).unwrap();
        assert!(rep.converted >= 1, "{rep:?}");
        let first = first.to_string();
        for k in 0..20 {
            let (again, _) = tr_3d::units::normalise_angles(&deg).unwrap();
            assert!(again.to_string() == first, "normalisation {k} differs");
        }
    }
}
