//! Q-300 step 1: a new footprint library for a project without one – written with its first wizard footprint (the
//! empty library is only a template in memory), joined to the project file; refusals leave no file behind.
use std::path::{Path, PathBuf};
use tr_ui::fpwizard::{Family, FpWizard};
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "tr-ui-newfplib-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base).unwrap();
    (base, prj)
}

fn wizard(f: Family) -> FpWizard {
    let mut w = FpWizard::new("New.PcbLib");
    w.set_family(f);
    w
}

fn pads(lib: &Path, name: &str) -> String {
    let fps = tr_io_refeda::pcblib::read_pcblib(lib).unwrap();
    let f = fps.iter().find(|f| f.name == name).unwrap();
    let mut v: Vec<_> = f
        .board
        .pads()
        .iter()
        .map(|p| (p.name.clone(), p.position, p.rotation, p.stack.clone()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    format!("{v:?}")
}

fn tmp_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".tmp"))
        .collect()
}

#[test]
fn new_library_holds_the_footprint_and_joins_the_project() {
    let (base, prj) = sample("ok");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let g = wizard(Family::Soic).generate().unwrap();
    let (doc, msg) = p.new_footprint_library("New.PcbLib", &g).unwrap();
    assert_eq!(doc, "New.PcbLib");
    assert!(
        msg.starts_with("Created New.PcbLib with SOIC127P600X175-8N – 8 pads"),
        "{msg}"
    );
    let lib = dir.join("New.PcbLib");
    let names: Vec<String> = tr_io_refeda::pcblib::read_pcblib(&lib)
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(names, ["SOIC127P600X175-8N"]);
    assert!(p.project.documents.iter().any(|d| d.path == "New.PcbLib"));
    let text = std::fs::read_to_string(&prj).unwrap();
    assert!(text.contains("DocumentPath=New.PcbLib\r\n"), "{text}");
    assert_eq!(
        p.load_fplib("New.PcbLib").as_ref().map(|l| l.len()).ok(),
        Some(1)
    );
    // the same footprint through the window's Finish path into the sample library: equal pads
    p.add_generated_footprint("Sample.PcbLib", &g).unwrap();
    assert_eq!(
        pads(&lib, "SOIC127P600X175-8N"),
        pads(&dir.join("Sample.PcbLib"), "SOIC127P600X175-8N")
    );
    // a second footprint goes into the new library like into any other
    let chip = wizard(Family::Chip).generate().unwrap();
    p.add_generated_footprint("New.PcbLib", &chip).unwrap();
    assert_eq!(tr_io_refeda::pcblib::read_pcblib(&lib).unwrap().len(), 2);
    assert!(tmp_files(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn refused_names_and_existing_files_write_nothing() {
    let (base, prj) = sample("refuse");
    let dir = prj.parent().unwrap().to_path_buf();
    let before = std::fs::read(dir.join("Sample.PcbLib")).unwrap();
    let prj_before = std::fs::read(&prj).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let g = wizard(Family::Chip).generate().unwrap();
    let e = p.new_footprint_library("Sample.PcbLib", &g).unwrap_err();
    assert!(e.contains("already exists – not overwritten"), "{e}");
    for bad in [
        "Sub\\X.PcbLib",
        "Sub/X.PcbLib",
        "X.txt",
        ".PcbLib",
        "",
        "C:X.PcbLib",
    ] {
        let e = p.new_footprint_library(bad, &g).unwrap_err();
        assert!(
            e.contains("a plain file name ending in .PcbLib"),
            "{bad}: {e}"
        );
    }
    // the footprint itself refused by the library writer (name over 31 characters): no new library either
    let mut w = wizard(Family::Chip);
    w.name = "A_FOOTPRINT_NAME_LONGER_THAN_31_CHARACTERS".into();
    let long = w.generate().unwrap();
    let e = p.new_footprint_library("Long.PcbLib", &long).unwrap_err();
    assert!(e.starts_with("Not created – "), "{e}");
    assert!(e.contains("1–31 characters"), "{e}");
    assert!(!dir.join("Long.PcbLib").exists());
    assert!(tmp_files(&dir).is_empty());
    assert_eq!(std::fs::read(dir.join("Sample.PcbLib")).unwrap(), before);
    assert_eq!(std::fs::read(&prj).unwrap(), prj_before);
    assert!(!dir.join("X.PcbLib").exists() && !dir.join("Sub").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn project_file_that_cannot_take_it_leaves_no_library() {
    let (base, prj) = sample("join");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    std::fs::remove_file(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let g = wizard(Family::Qfn).generate().unwrap();
    let e = p.new_footprint_library("New.PcbLib", &g).unwrap_err();
    assert!(
        e.starts_with("Not created – the project file did not take New.PcbLib"),
        "{e}"
    );
    assert!(!dir.join("New.PcbLib").exists());
    assert!(!p.project.documents.iter().any(|d| d.path == "New.PcbLib"));
    assert!(tmp_files(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn kicad_project_is_refused_before_writing() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-newfplib-kicad-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        let t = std::fs::read_to_string(src.join(f)).unwrap();
        std::fs::write(dir.join(f), t.replace("\r\n", "\n")).unwrap();
    }
    let prj = dir.join("demo.kicad_pro");
    std::fs::write(
        &prj,
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let g = wizard(Family::Sot23).generate().unwrap();
    let e = p.new_footprint_library("demo.PcbLib", &g).unwrap_err();
    assert!(e.starts_with("This project format has no PcbLib"), "{e}");
    assert!(!dir.join("demo.PcbLib").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
