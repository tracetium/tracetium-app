//! Optional black-box checks (opt-in, tools are not build dependencies; the
//! test process may spawn them – library code never does):
//! * OpenCascade (FreeCAD's kernel) via the `cadquery-ocp` Python wheel, ES3D_OCC_CHECK=1;
//! * Khronos glTF-Validator via node, ES3D_GLTF_CHECK=1.
use std::process::Command;

#[test]
fn occ_reads_all_exports() {
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("es3d-occ-{}", std::process::id()));
    let st = Command::new(env!("CARGO"))
        .args([
            "run",
            "--quiet",
            "--release",
            "--example",
            "export_samples",
            "--",
        ])
        .arg(&dir)
        .status()
        .unwrap();
    assert!(st.success());
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/occ_check.py");
    let files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    let out = Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(&files)
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout);
    eprintln!("{txt}");
    assert!(out.status.success(), "OCC check failed:\n{txt}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// OpenCascade-written synthetic models (fillets, chamfers, spheres, tori,
/// cones, lofts, booleans, an XCAF assembly with colours): every face must be
/// meshed and the mesh volume must match the kernel's volume within the chord
/// tolerance; all models merged into one board assembly must read back in OCC.
#[test]
fn occ_models_mesh_and_merge() {
    use std::collections::BTreeMap;
    use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
    use tr_3d::geom::Transform;
    use tr_3d::mesh::{tessellate, MeshOptions};
    use tr_3d::{brep, p21};
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    let dir = std::env::temp_dir().join(format!("es3d-occgen-{}", std::process::id()));
    let st = Command::new("python3")
        .arg("-I")
        .arg(tools.join("gen_occ_models.py"))
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    files.sort();
    let out = Command::new("python3")
        .arg("-I")
        .arg(tools.join("occ_check.py"))
        .args(&files)
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    let mut models = BTreeMap::new();
    for p in &files {
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let line = txt
            .lines()
            .find(|l| l.contains(&format!("{name}.step")))
            .unwrap();
        let occ_vol: f64 = line
            .split("volume=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let text = std::fs::read_to_string(p).unwrap();
        let (m, cov) = tessellate(&text, &MeshOptions::with_tolerance(0.001, 0.01)).unwrap();
        let rel = (m.volume() - occ_vol).abs() / occ_vol;
        eprintln!(
            "{name}: occ {occ_vol:.4} mesh {:.4} ({:.2} %) | {}",
            m.volume(),
            rel * 100.0,
            cov.report().lines().next().unwrap()
        );
        assert_eq!(cov.faces_failed, 0, "{name}");
        assert_eq!(
            cov.vet,
            tr_3d::vet::VetStatus::Clean,
            "{name}: OCC-written models vet clean in the view too"
        );
        assert!(rel < 0.02, "{name}: volume off by {:.2} %", rel * 100.0);
        models.insert(name, p21::parse(&text).unwrap());
    }
    let board = BoardSpec {
        name: "BOARD".into(),
        outline: brep::rect(0.0, 0.0, 80.0, 60.0),
        cutouts: vec![],
        holes: vec![(3.0, 3.0, 3.0)],
        slots: vec![(60.0, 50.0, 70.0, 52.0, 2.0)],
        thickness: 1.6,
        color: None,
    };
    let pls: Vec<Placement> = models
        .keys()
        .enumerate()
        .map(|(i, k)| Placement {
            refdes: format!("P{i}"),
            model: k.clone(),
            x: 10.0 + 15.0 * (i % 5) as f64,
            y: 12.0 + 20.0 * (i / 5) as f64,
            rotation_deg: 30.0 * i as f64,
            side: if i % 2 == 0 { Side::Top } else { Side::Bottom },
            model_offset: Transform::IDENTITY,
        })
        .collect();
    let (asm, rep) =
        export_assembly(&board, &models, &pls, "occ_mix.step", "2026-10-30T00:00:00").unwrap();
    assert!(
        rep.warnings
            .iter()
            .all(|w| w.contains("length unit is 25.4 mm")),
        "{:?}",
        rep.warnings
    );
    let path = dir.join("mix_assembly.step.out");
    std::fs::write(&path, &asm).unwrap();
    let out = Command::new("python3")
        .arg("-I")
        .arg(tools.join("occ_check.py"))
        .arg(&path)
        .output()
        .unwrap();
    let t = String::from_utf8_lossy(&out.stdout);
    eprintln!("{t}");
    assert!(out.status.success(), "{t}");
    // the merged file (AP203 / AP242 / inch models inside an AP214 mm assembly) meshes to the kernel's volume
    let occ_vol: f64 = t
        .split("volume=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let (m, cov) = tessellate(&asm, &MeshOptions::with_tolerance(0.001, 0.01)).unwrap();
    assert_eq!(cov.faces_failed, 0);
    assert!(
        (m.volume() - occ_vol).abs() / occ_vol < 0.01,
        "mix volume occ {occ_vol} vs tr-3d {}",
        m.volume()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Optional black-box check of every .glb output with the Khronos
/// glTF-Validator (npm package `gltf-validator`, Apache-2.0). Runs only when
/// ES3D_GLTF_CHECK=1 and NODE_PATH points at a node_modules containing it.
#[test]
fn gltf_validator_accepts_exports() {
    if std::env::var("ES3D_GLTF_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_GLTF_CHECK=1 and NODE_PATH=<dir>/node_modules (npm i gltf-validator)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("es3d-gltf-{}", std::process::id()));
    let st = Command::new(env!("CARGO"))
        .args([
            "run",
            "--quiet",
            "--release",
            "--example",
            "export_samples",
            "--",
        ])
        .arg(&dir)
        .status()
        .unwrap();
    assert!(st.success());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "glb"))
        .collect();
    files.sort();
    assert!(files.iter().any(|p| p.ends_with("scene.glb")));
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/gltf_check.mjs");
    let out = Command::new("node")
        .arg(script)
        .args(&files)
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout);
    eprintln!("{txt}{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "glTF validation failed:\n{txt}");
    assert!(!txt.contains("WARN"), "glTF warnings:\n{txt}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Mixed units: inch models (single part and nested assembly) merged into a
/// millimetre board assembly. OpenCascade's bounding box of the exported file
/// must match the bounding box of tr-3d's own tessellation.
#[test]
fn occ_mixed_units_bbox() {
    use std::collections::BTreeMap;
    use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
    use tr_3d::geom::Transform;
    use tr_3d::mesh::{tessellate, MeshOptions};
    use tr_3d::{brep, synth};
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let board = BoardSpec {
        name: "B".into(),
        outline: brep::rect(0.0, 0.0, 100.0, 80.0),
        cutouts: vec![],
        holes: vec![(5.0, 5.0, 3.0)],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let mut models = BTreeMap::new();
    models.insert(
        "inch_box".to_string(),
        synth::to_inch(&synth::box_part(1.0, 0.5, 0.25)),
    );
    models.insert(
        "inch_pair".to_string(),
        synth::to_inch(&synth::nested_assembly()),
    );
    models.insert("mm_soic".to_string(), synth::soic(8));
    let pls = vec![
        Placement {
            refdes: "A".into(),
            model: "inch_box".into(),
            x: 50.0,
            y: 40.0,
            rotation_deg: 30.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "B".into(),
            model: "inch_pair".into(),
            x: 70.0,
            y: 10.0,
            rotation_deg: 0.0,
            side: Side::Bottom,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "C".into(),
            model: "mm_soic".into(),
            x: 95.0,
            y: 75.0,
            rotation_deg: 45.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
    ];
    let (text, _) = export_assembly(
        &board,
        &models,
        &pls,
        "mixed_units.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    let (m, _) = tessellate(&text, &MeshOptions::with_tolerance(0.0005, 0.005)).unwrap();
    let (lo, hi) = m.bbox().unwrap();
    let dir = std::env::temp_dir().join(format!("es3d-units-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mixed_units.step");
    std::fs::write(&path, &text).unwrap();
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    let out = Command::new("python3")
        .arg("-I")
        .arg(tools.join("occ_check.py"))
        .arg(&path)
        .output()
        .unwrap();
    let t = String::from_utf8_lossy(&out.stdout).to_string();
    eprintln!("{t}tr-3d bbox {lo:?}..{hi:?}");
    assert!(out.status.success(), "{t}");
    let b = t.split("bbox=").nth(1).unwrap().trim();
    let nums: Vec<f64> = b
        .replace(['(', ')'], "")
        .replace("..", ",")
        .split(',')
        .map(|x| x.trim().parse().unwrap())
        .collect();
    for k in 0..3 {
        assert!(
            (nums[k] - lo[k] as f64).abs() < 0.05 && (nums[k + 3] - hi[k] as f64).abs() < 0.05,
            "axis {k}: occ {nums:?} vs tr-3d {lo:?}..{hi:?}"
        );
    }
    let occ_vol: f64 = t
        .split("volume=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (m.volume() - occ_vol).abs() / occ_vol < 2e-3,
        "volume occ {occ_vol} vs tr-3d {}",
        m.volume()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Entity variants (TRIMMED_CURVE, COMPOSITE_CURVE, RECTANGULAR_TRIMMED_SURFACE,
/// OFFSET_SURFACE) written by `synth`: OpenCascade must read them as valid
/// solids with the exact volume – checks that the synthetic files mean what
/// tr-3d assumes.
#[test]
fn occ_reads_entity_variants() {
    use std::f64::consts::PI;
    use tr_3d::synth;
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    let dir = std::env::temp_dir().join(format!("es3d-occvar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let base = [
        ("box", synth::box_part(3.0, 2.0, 1.0), 6.0),
        ("cylinder", synth::cylinder_part(1.0, 2.0), 2.0 * PI),
        (
            "fillet",
            synth::filleted_box(4.0, 3.0, 1.0, 0.5),
            12.0 - (4.0 - PI) * 0.25,
        ),
        (
            "bspline",
            synth::bspline_bump(3.0, 2.0, 1.0, 0.5),
            synth::bspline_bump_volume(3.0, 2.0, 1.0, 0.5),
        ),
    ];
    let mut files = vec![];
    for (name, f, exact) in &base {
        let vars = [
            ("trimmed", synth::with_trimmed_curves(f, false)),
            // COMPOSITE_CURVE as edge geometry is not accepted by the OCC 8.0
            // reader (faces without edges, no solid) – black-box finding, so
            // composite variants are covered by the tr-3d volume tests only
            ("recttrim", synth::with_rect_trimmed_surfaces(f)),
            ("offset", synth::with_offset_surfaces(f, 0.1)),
            // a bare PCURVE as edge geometry gives no valid OCC solid (and is
            // outside the advanced_face rules) – tr-3d volume tests only
            ("surfcurve", synth::with_pcurve_edges_as(f, true)),
            ("offsetcurve", synth::with_offset_curves(f, 0.25)),
        ];
        for (vn, g) in vars {
            let p = dir.join(format!("{name}_{vn}.step"));
            std::fs::write(&p, g.to_string()).unwrap();
            files.push((p, *exact));
        }
    }
    // torus as SURFACE_OF_REVOLUTION of a circle (periodic in u and v):
    // seam-bounded face and whole-domain VERTEX_LOOP face
    for (vn, seams) in [("seams", true), ("vertexloop", false)] {
        let p = dir.join(format!("revtorus_{vn}.step"));
        std::fs::write(&p, synth::revolved_torus(3.0, 1.0, seams).to_string()).unwrap();
        files.push((p, 2.0 * PI * PI * 3.0));
    }
    // DEGENERATE_TOROIDAL_SURFACE: the OCC 8.0 reader ignores select_outer
    // and builds the whole self-intersecting torus (volume 2π²·R·r² both
    // ways) – black-box finding; tr-3d follows ISO 10303-42 (lemon / apple,
    // exact volumes in tests/variants.rs, and the OCC-written lemon / apple
    // models in occ_models_own_only)
    let out = Command::new("python3")
        .arg("-I")
        .arg(tools.join("occ_check.py"))
        .args(files.iter().map(|f| &f.0))
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    eprintln!("{txt}");
    assert!(out.status.success(), "{txt}");
    for (p, exact) in &files {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let line = txt.lines().find(|l| l.contains(&name)).unwrap();
        let v: f64 = line
            .split("volume=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (v - exact).abs() / exact < 1e-3,
            "{name}: OCC volume {v} vs exact {exact}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The own mesher alone (no truck) on the OpenCascade-written models: seam
/// faces, spheres, tori, cones, B-spline lofts, surfaces of revolution and
/// extrusion – volume must match the kernel.
#[test]
fn occ_models_own_only() {
    use tr_3d::mesh::{tessellate, MeshOptions};
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    let dir = std::env::temp_dir().join(format!("es3d-occown-{}", std::process::id()));
    let st = Command::new("python3")
        .arg("-I")
        .arg(tools.join("gen_occ_models.py"))
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    files.sort();
    let out = Command::new("python3")
        .arg("-I")
        .arg(tools.join("occ_check.py"))
        .args(&files)
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::with_tolerance(0.001, 0.01)
    };
    let mut worst = (String::new(), 0.0f64);
    for p in &files {
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let line = txt
            .lines()
            .find(|l| l.contains(&format!("{name}.step")))
            .unwrap();
        let occ_vol: f64 = line
            .split("volume=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let text = std::fs::read_to_string(p).unwrap();
        let (m, cov) = tessellate(&text, &o).unwrap();
        let rel = (m.volume() - occ_vol).abs() / occ_vol;
        eprintln!(
            "own-only {name}: occ {occ_vol:.4} mesh {:.4} ({:.2} %) faces {}/{}",
            m.volume(),
            rel * 100.0,
            cov.faces - cov.faces_failed,
            cov.faces
        );
        if rel > worst.1 {
            worst = (name.clone(), rel);
        }
        assert_eq!(cov.faces_failed, 0, "{name}: {}", cov.report());
        assert!(
            rel < 0.02,
            "{name}: own-only volume off by {:.2} %",
            rel * 100.0
        );
        assert_eq!(m.open_edges(), 0, "{name}: own mesh not watertight");
        // the ear-clip fallback on kernel-written faces: watertight, same accuracy class
        let of = MeshOptions {
            force_fallback: true,
            ..o
        };
        let (mf, covf) = tessellate(&text, &of).unwrap();
        let relf = (mf.volume() - occ_vol).abs() / occ_vol;
        eprintln!(
            "fallback {name}: mesh {:.4} ({:.2} %) faces {}/{}",
            mf.volume(),
            relf * 100.0,
            covf.faces - covf.faces_failed,
            covf.faces
        );
        assert_eq!(covf.faces_failed, 0, "{name} fallback: {}", covf.report());
        assert!(
            relf < 0.02,
            "{name}: fallback volume off by {:.2} %",
            relf * 100.0
        );
        assert_eq!(mf.open_edges(), 0, "{name}: fallback mesh not watertight");
    }
    eprintln!("worst own-only: {} {:.2} %", worst.0, worst.1 * 100.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Degree-unit files written by `synth::to_degrees` (cone semi-angle, circle
/// trims, rectangular trims) read by OpenCascade give the exact radian volumes,
/// and tr-3d meshes them to the same volumes.
#[test]
fn occ_reads_degree_files() {
    use tr_3d::mesh::{tessellate, MeshOptions};
    use tr_3d::synth;
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("es3d-deg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cyl = synth::cylinder_part(1.0, 2.0);
    let fr = synth::cone_frustum(1.0, 2.0, 2.0);
    let (vc, vf) = (
        2.0 * std::f64::consts::PI,
        synth::cone_frustum_volume(1.0, 2.0, 2.0),
    );
    let cases = [
        ("frustum", synth::to_degrees(&fr), vf),
        (
            "frustum_trimmed",
            synth::to_degrees(&synth::with_trimmed_curves(&fr, false)),
            vf,
        ),
        (
            "cyl_trimmed",
            synth::to_degrees(&synth::with_trimmed_curves(&cyl, false)),
            vc,
        ),
        (
            "cyl_recttrim",
            synth::to_degrees(&synth::with_rect_trimmed_surfaces(&cyl)),
            vc,
        ),
    ];
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    for (n, f, want) in cases {
        let path = dir.join(format!("{n}.step"));
        std::fs::write(&path, f.to_string()).unwrap();
        let out = Command::new("python3")
            .arg("-I")
            .arg(tools.join("occ_check.py"))
            .arg(&path)
            .output()
            .unwrap();
        let t = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success(), "{t}");
        let v: f64 = t
            .split("volume=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!((v - want).abs() < 1e-3, "{n}: OCC volume {v} vs {want}");
        let (m, _) =
            tessellate(&f.to_string(), &MeshOptions::with_tolerance(0.0005, 0.002)).unwrap();
        assert!(
            ((m.volume() - want) / want).abs() < 2e-3,
            "{n}: tr-3d {} vs {want}",
            m.volume()
        );
    }
}

/// Robustness samples (run 10): an assembly with a dangling presentation
/// reference, a board whose invalid openings were dropped (exact volume) and
/// 40 assemblies with mutated component models (defective models left out).
/// OpenCascade crashed (segmentation fault) or aborted on such files before
/// the models were vetted.
#[test]
fn occ_reads_robustness_samples() {
    if std::env::var("ES3D_OCC_CHECK").ok().as_deref() != Some("1") {
        eprintln!("skipped: set ES3D_OCC_CHECK=1 to run (needs python3 + cadquery-ocp)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("es3d-occrob-{}", std::process::id()));
    let st = Command::new(env!("CARGO"))
        .args([
            "run",
            "--quiet",
            "--release",
            "--example",
            "robust_samples",
            "--",
        ])
        .arg(&dir)
        .status()
        .unwrap();
    assert!(st.success());
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/occ_check.py");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    files.sort();
    assert!(files.len() >= 40);
    // one process per file: a crash must name its file
    for f in &files {
        let out = Command::new("python3")
            .arg("-I")
            .arg(&script)
            .arg(f)
            .output()
            .unwrap();
        let txt = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{}: OCC failed ({:?}):\n{txt}{}",
            f.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        if f.ends_with("openings.step") {
            let v: f64 = txt
                .split("volume=")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            // 40 × 30 − cut-outs (100 + 6) − 3 drills r 1 − slot 10 × 1 + π/4, × 1.6
            let exact =
                (1200.0 - 106.0 - 3.0 * std::f64::consts::PI - 10.0 - std::f64::consts::PI * 0.25)
                    * 1.6;
            assert!((v - exact).abs() < 1e-3, "openings volume {v} vs {exact}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
