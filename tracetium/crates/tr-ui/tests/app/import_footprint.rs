//! Q-301 step 3: a `.kicad_mod` footprint file imported into a project footprint library – written at once, read back
//! from the file; a taken name and a library footprint modified in the window are refused without touching the file;
//! an unmodified open footprint of the library is read again after the write; what the library cannot take is named.
use std::path::{Path, PathBuf};
use tr_ui::libimport::ImportError;
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "tr-ui-fpimport-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base).unwrap();
    (base, prj)
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/libfp")
        .join(name)
}

fn names(lib: &Path) -> Vec<String> {
    tr_io_refeda::pcblib::read_pcblib(lib)
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect()
}

#[test]
fn a_footprint_file_lands_in_the_library_and_reads_back() {
    let (base, prj) = sample("ok");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let before = names(&lib).len();
    let src = fixture("SOIC-8_v9.kicad_mod");
    let r = p.import_footprint(&src, "sample.pcblib", None).unwrap();
    assert_eq!(r.library, "Sample.PcbLib");
    assert_eq!(r.name, "SOIC-8_v9");
    assert_eq!(r.pads, 8);
    assert!(r.lines > 0, "{r:?}");
    assert!(
        r.message
            .starts_with("Imported SOIC-8_v9 from SOIC-8_v9.kicad_mod into Sample.PcbLib – 8 pads"),
        "{}",
        r.message
    );
    assert!(r
        .message
        .contains("saved at once, undo does not take it back"));
    assert!(
        r.losses.iter().any(|l| l.contains("texts not imported")),
        "{:?}",
        r.losses
    );
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    assert_eq!(fps.len(), before + 1);
    let f = fps.iter().find(|f| f.name == "SOIC-8_v9").unwrap();
    // the pads as the file holds them (model frame: the asymmetric pin 1 stays where the reader put it)
    let read = tr_io_kicad::libfile::read_footprint_file(&src).unwrap();
    for q in read.board.pads().iter() {
        let w = f.board.pads().iter().find(|w| w.name == q.name).unwrap();
        assert!((w.position.x - q.position.x).abs() <= 254, "{}", q.name);
        assert!((w.position.y - q.position.y).abs() <= 254, "{}", q.name);
    }
    // the library list of the window sees it and selects it
    let l = p.load_fplib("Sample.PcbLib").as_ref().unwrap();
    let i = l.iter().position(|f| f.name == "SOIC-8_v9").unwrap();
    assert_eq!(p.lib_pick.get("Sample.PcbLib"), Some(&i));
    // a second import under another name is a second footprint
    let r2 = p
        .import_footprint(&src, "Sample.PcbLib", Some("SOIC8_COPY"))
        .unwrap();
    assert_eq!(r2.name, "SOIC8_COPY");
    assert_eq!(names(&lib).len(), before + 2);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_taken_name_is_refused_and_the_library_stays_as_it_was() {
    let (base, prj) = sample("taken");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let bytes = std::fs::read(&lib).unwrap();
    let e = p
        .import_footprint(
            &fixture("C_0603_v7.kicad_mod"),
            "Sample.PcbLib",
            Some("r0603"),
        )
        .unwrap_err();
    match e {
        ImportError::Invalid(m) => assert!(
            m.contains("already has a footprint r0603") && m.contains("never overwritten"),
            "{m}"
        ),
        e => panic!("{e:?}"),
    }
    assert_eq!(std::fs::read(&lib).unwrap(), bytes);
    // not a footprint library, not a project document, a file that is no footprint
    let e = p
        .import_footprint(&fixture("C_0603_v7.kicad_mod"), "Sample.SchLib", None)
        .unwrap_err();
    assert!(
        matches!(&e, ImportError::Invalid(m) if m.contains("not a footprint library")),
        "{e:?}"
    );
    let e = p
        .import_footprint(&fixture("C_0603_v7.kicad_mod"), "Other.PcbLib", None)
        .unwrap_err();
    assert!(
        matches!(&e, ImportError::Invalid(m) if m.contains("not a document of the project")),
        "{e:?}"
    );
    let e = p.import_footprint(&prj, "Sample.PcbLib", None).unwrap_err();
    assert!(matches!(e, ImportError::Failed(_)), "{e:?}");
    assert_eq!(std::fs::read(&lib).unwrap(), bytes);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_modified_open_library_footprint_is_refused_an_unmodified_one_is_read_again() {
    let (base, prj) = sample("dirty");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let key = "Sample.PcbLib|R0603";
    let p = app.project.as_mut().unwrap();
    assert!(p.load_board(key).is_ok());
    {
        let lb = p.boards.get_mut(key).unwrap().as_mut().unwrap();
        let pad = lb.ed.board.pads().iter().next().unwrap().id;
        lb.ed.move_by(
            &[tr_model::ObjectId::from(pad)],
            tr_model::Point::new(tr_model::units::mil(10.0), 0),
            "Move",
        );
        assert!(lb.ed.is_dirty());
    }
    let bytes = std::fs::read(&lib).unwrap();
    let e = p
        .import_footprint(&fixture("C_0603_v7.kicad_mod"), "Sample.PcbLib", None)
        .unwrap_err();
    assert!(
        matches!(&e, ImportError::Invalid(m) if m.contains("save or close Sample.PcbLib first")),
        "{e:?}"
    );
    assert_eq!(std::fs::read(&lib).unwrap(), bytes);
    // back to the saved state: the import goes through and the open footprint is read again from the file
    {
        let lb = p.boards.get_mut(key).unwrap().as_mut().unwrap();
        assert!(lb.ed.undo());
        assert!(!lb.ed.is_dirty());
    }
    let r = p
        .import_footprint(&fixture("C_0603_v7.kicad_mod"), "Sample.PcbLib", None)
        .unwrap();
    assert_eq!(r.pads, 2);
    assert!(!p.boards.contains_key(key));
    assert!(p.load_board(key).is_ok());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn what_the_library_cannot_take_is_named_never_dropped() {
    let (base, prj) = sample("losses");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    // the footprint of the fixture and one more pad, whose hole is beside the middle of its copper
    let text = std::fs::read_to_string(fixture("Conn_THT_v10.kicad_mod")).unwrap();
    let beside = "(pad \"3\" thru_hole circle (at 0 5) (size 2 2) (drill 0.8 (offset 0.3 0)) (layers \"*.Cu\" \"*.Mask\"))";
    let src = base.join("Conn_THT_v10.kicad_mod");
    let end = "(embedded_fonts no)";
    std::fs::write(&src, text.replace(end, &format!("{beside}\n\t{end}"))).unwrap();
    let read = tr_io_kicad::libfile::read_footprint_file(&src).unwrap();
    let r = p.import_footprint(&src, "Sample.PcbLib", None).unwrap();
    let in_file = read.board.pads().iter().count();
    // every pad of the file is written or named as a loss
    let lost_pads = r
        .losses
        .iter()
        .filter(|l| l.ends_with("pad not imported"))
        .count();
    assert_eq!(r.pads + lost_pads, in_file, "{r:?}");
    assert_eq!(
        (in_file, lost_pads),
        (4, 1),
        "the hole beside the middle: {r:?}"
    );
    // the 3D model line of the file is said (reader warning)
    assert!(r.warnings.iter().any(|w| w.contains("3D model")), "{r:?}");
    let f = tr_io_refeda::pcblib::read_pcblib(&lib)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "Conn_THT_v10")
        .unwrap();
    assert_eq!(f.board.pads().iter().count(), r.pads);
    // the slot of pad 2 (1 x 1.6 mm, upright) is in the library
    let slot = f.board.pads().iter().find(|p| p.name == "2").unwrap();
    let kind = slot.hole.unwrap().kind;
    assert!(
        matches!(kind, tr_model::HoleKind::Slot { length, rotation }
            if (length - tr_model::mm(1.6)).abs() <= 254 && rotation == 90.0),
        "{kind:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}
