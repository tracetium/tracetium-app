//! QUEUE Q-354 D1 (P1 #47, P-env-0102): Add New to Project › Schematic Library / PCB Library in a PrjPcb project. The
//! new library is held in memory with one bare component (`Component_1` / `PCBComponent_1`); its tab is a notice with a
//! Save button until the first save, which asks for the name (Save As) and writes exactly that library (never over an
//! existing file) and adds it to the project file. A saved library keeps refusing Save As; Don't Save leaves no state.
//! Synthetic sample, no private data.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::adddoc::NewDocKind;
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("tr-ui-q354-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base.join("prj")).unwrap();
    (base, prj)
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .with_max_steps(32)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn prj_text(prj: &std::path::Path) -> String {
    String::from_utf8_lossy(&std::fs::read(prj).unwrap()).to_string()
}

/// Add New › Schematic Library: notice tab, nothing on disk, listed as modified; the notice's Save opens Save As, the
/// saved file holds exactly Component_1, the project file lists it, reopening loads it; Save As of the saved library
/// is refused again.
#[test]
fn new_schematic_library_is_a_notice_until_saved_then_holds_component_1() {
    let (base, prj) = sample("schlib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::SchLib).unwrap();
    assert_eq!(doc, "Schlib1.SchLib");
    let file = prj.parent().unwrap().join(&doc);
    let mut h = harness(app);
    h.run();
    assert!(h.state().open_tabs().iter().any(|t| t.title() == doc));
    assert!(
        h.query_by_label_contains("Schlib1.SchLib (not saved) – it holds Component_1.")
            .is_some(),
        "the never-saved library tab is the notice"
    );
    assert!(!file.exists(), "nothing written before the save");
    assert!(!prj_text(&prj).contains(&doc));
    assert_eq!(h.state().dirty_documents(), vec![doc.clone()]);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert_eq!(p.load_lib(&doc).as_ref().unwrap_err(), "not saved yet");
        assert!(
            !p.libs.contains_key(&doc),
            "nothing cached for a new library"
        );
    }
    h.get_by_label("Save…").click();
    h.run();
    let w = h
        .state()
        .save_as
        .as_ref()
        .expect("the first save asks for the name");
    assert_eq!(w.problem(h.state().project.as_ref().unwrap()), None);
    let m = h.state_mut().confirm_save_as().unwrap();
    assert!(m.contains("Saved") && m.contains("Schlib1.SchLib"), "{m}");
    h.run();
    let comps = tr_io_refeda::schlib::read_schlib(&file).unwrap();
    assert_eq!(comps.len(), 1);
    assert_eq!(comps[0].name, "Component_1");
    assert_eq!(comps[0].records.len(), 1, "component record only");
    assert!(prj_text(&prj).contains("DocumentPath=Schlib1.SchLib"));
    {
        let app = h.state_mut();
        assert!(app.dirty_documents().is_empty());
        let p = app.project.as_mut().unwrap();
        assert!(!p.is_new(&doc));
        assert_eq!(p.load_lib(&doc).as_ref().unwrap().len(), 1);
        app.messages.clear();
        app.open_save_as(&doc, tr_ui::saveas::SaveMode::SaveAs);
        assert!(
            app.save_as.is_none(),
            "a saved library keeps refusing Save As"
        );
        assert!(app
            .messages
            .iter()
            .any(|m| m.contains("cannot be saved under another name")));
    }
    drop(h);
    let mut again = TracetiumApp::new();
    again.open_project(&prj).unwrap();
    let p = again.project.as_mut().unwrap();
    assert!(p.project.documents.iter().any(|d| d.path == doc));
    assert_eq!(p.load_lib(&doc).as_ref().unwrap()[0].name, "Component_1");
    let _ = std::fs::remove_dir_all(&base);
}

/// Add New › PCB Library: never written over an existing file; Save Copy As writes its bytes and leaves it new; Save As
/// under a free name holds exactly PCBComponent_1; Don't Save of a second new library leaves no state behind.
#[test]
fn new_pcb_library_saves_once_never_over_a_file_and_dont_save_drops_it() {
    let (base, prj) = sample("pcblib");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::PcbLib).unwrap();
    assert_eq!(doc, "PcbLib1.PcbLib");
    let p = app.project.as_mut().unwrap();
    assert_eq!(p.load_fplib(&doc).as_ref().unwrap_err(), "not saved yet");
    let taken = dir.join("Taken.PcbLib");
    std::fs::write(&taken, b"keep").unwrap();
    let e = p.save_as(&doc, &taken).unwrap_err();
    assert!(e.contains("already exists"), "{e}");
    assert_eq!(std::fs::read(&taken).unwrap(), b"keep");
    assert!(p.is_new(&doc), "a refused save leaves it new");
    let copy = dir.join("Copy.PcbLib");
    p.save_copy_as(&doc, &copy).unwrap();
    assert!(p.is_new(&doc), "Save Copy As does not save the document");
    assert_eq!(tr_io_refeda::pcblib::read_pcblib(&copy).unwrap().len(), 1);
    let target = dir.join("Mine.PcbLib");
    let (key, m) = p.save_as(&doc, &target).unwrap();
    assert_eq!(key, "Mine.PcbLib");
    assert!(m.contains("Saved"), "{m}");
    let fps = tr_io_refeda::pcblib::read_pcblib(&target).unwrap();
    assert_eq!(fps.len(), 1);
    assert_eq!(fps[0].name, "PCBComponent_1");
    assert_eq!(fps[0].board.pads().iter().count(), 0);
    assert!(prj_text(&prj).contains("DocumentPath=Mine.PcbLib"));
    assert!(!prj_text(&prj).contains("PcbLib1.PcbLib"));
    assert_eq!(p.load_fplib(&key).as_ref().unwrap().len(), 1);
    // a second new library, then Don't Save: gone from the project, no state, nothing on disk
    let second = p.add_new(NewDocKind::PcbLib).unwrap();
    assert_eq!(second, "PcbLib1.PcbLib");
    assert!(p.discard_new(&second));
    assert!(!p.project.documents.iter().any(|d| d.path == second));
    assert!(!p.fplibs.contains_key(&second) && !p.is_new(&second));
    assert!(!dir.join(&second).exists());
    let _ = std::fs::remove_dir_all(&base);
}
