//! Optional FreeCAD black-box checks (opt-in: ES3D_FREECAD=<path to the
//! `freecadcmd` binary>; FreeCAD is run as an external program by the test
//! process only, never by library code, and is not a build dependency):
//! * every STEP export of `examples/export_samples` opens in FreeCAD with
//!   valid solids (`tools/freecad_check.py`);
//! * the part-3 fallback route for real: FreeCAD meshes a model to STL
//!   (MeshPart), tr-3d reads it (`stl::read_stl`), stores it with
//!   `MeshCache::put_external(.., "freecad")`, and a later lookup of the same
//!   STEP bytes returns it with `meta.source == "freecad"`; volumes agree with
//!   tr-3d's own mesh.
use std::process::Command;

fn freecad() -> Option<String> {
    let p = std::env::var("ES3D_FREECAD").ok().filter(|p| !p.is_empty());
    if p.is_none() {
        eprintln!("skipped: set ES3D_FREECAD=<path to freecadcmd> to run");
    }
    p
}

fn run(fc: &str, files: &[std::path::PathBuf], stl_dir: Option<&std::path::Path>) -> String {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/freecad_check.py");
    let mut c = Command::new(fc);
    c.arg(script).env(
        "ES3D_FILES",
        files
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(" "),
    );
    if let Some(d) = stl_dir {
        c.env("ES3D_STL_DIR", d);
    }
    let out = c.output().unwrap();
    // FreeCAD prints progress bars with \r / \t; keep the result lines only
    String::from_utf8_lossy(&out.stdout)
        .split(['\r', '\t', '\n'])
        .filter(|l| l.contains(".step:") || l.starts_with("FREECAD_CHECK"))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn freecad_reads_all_exports() {
    let Some(fc) = freecad() else { return };
    let dir = std::env::temp_dir().join(format!("es3d-fc-{}", std::process::id()));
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
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    files.sort();
    let txt = run(&fc, &files, None);
    eprintln!("{txt}");
    assert!(
        txt.contains("FREECAD_CHECK OK"),
        "FreeCAD check failed:\n{txt}"
    );
    assert_eq!(
        txt.lines().filter(|l| l.contains(".step:")).count(),
        files.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn freecad_fallback_round_trip() {
    use tr_3d::cache::MeshCache;
    use tr_3d::mesh::{tessellate, MeshOptions};
    let Some(fc) = freecad() else { return };
    let dir = std::env::temp_dir().join(format!("es3d-fcfb-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("stl")).unwrap();
    let cache = MeshCache::new(dir.join("cache"), MeshOptions::default()).unwrap();
    for (n, f) in [
        ("fillet", tr_3d::synth::filleted_box(4.0, 3.0, 1.0, 0.5)),
        ("soic8", tr_3d::synth::soic(8)),
        ("torus", tr_3d::synth::revolved_torus(3.0, 1.0, false)),
    ] {
        let text = f.to_string();
        let path = dir.join(format!("{n}.step"));
        std::fs::write(&path, &text).unwrap();
        let txt = run(&fc, std::slice::from_ref(&path), Some(&dir.join("stl")));
        assert!(txt.contains("FREECAD_CHECK OK"), "{txt}");
        let stl = std::fs::read(dir.join("stl").join(format!("{n}.stl"))).unwrap();
        let ext = tr_3d::stl::read_stl(&stl).unwrap();
        let (own, _) = tessellate(&text, &MeshOptions::with_tolerance(0.001, 0.01)).unwrap();
        let (ve, vo) = (ext.volume(), own.volume());
        eprintln!(
            "{n}: FreeCAD mesh {} triangles, volume {ve:.4}; tr-3d {} triangles, volume {vo:.4}",
            ext.triangles(),
            own.triangles()
        );
        assert!(
            ext.triangles() > 0 && (ve - vo).abs() < 0.02 * vo,
            "{n}: {ve} vs {vo}"
        );
        let key = cache
            .put_external(text.as_bytes(), &ext, "freecad")
            .unwrap();
        let hit = cache.get_or_build(text.as_bytes()).unwrap();
        assert!(hit.hit && hit.key == key && hit.meta.source == "freecad");
        assert_eq!(hit.mesh.triangles(), ext.triangles());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The robustness samples (damaged models left out or pruned, dropped
/// board openings, degenerate boards, mutated models) all open in FreeCAD
/// with valid solids; pruned.step keeps both placements of its model.
#[test]
fn freecad_reads_robustness_samples() {
    let Some(fc) = freecad() else { return };
    let dir = std::env::temp_dir().join(format!("es3d-fcrob-{}", std::process::id()));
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
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    files.sort();
    assert!(files.len() >= 42);
    let txt = run(&fc, &files, None);
    assert!(txt.contains("FREECAD_CHECK OK"), "{txt}");
    assert_eq!(
        txt.lines()
            .filter(|l| l.contains(".step:") && l.contains("invalid=0"))
            .count(),
        files.len(),
        "{txt}"
    );
    let pruned = txt.lines().find(|l| l.contains("pruned.step:")).unwrap();
    assert!(pruned.contains("solids=7"), "{pruned}");
    let _ = std::fs::remove_dir_all(&dir);
}
