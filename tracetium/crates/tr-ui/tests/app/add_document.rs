//! QUEUE Q-012 (P-env-0007, P-schematic-0280, P-pcb-0033): Projects panel › project › Add New to Project › Schematic /
//! PCB and Add Existing to Project…. A new document stays in memory (modified, "(not saved)") until its first save,
//! which writes the file and adds it to the project file; Don't Save drops it again. Synthetic sample, no private data.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::adddoc::NewDocKind;
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("tr-ui-adddoc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base.join("prj")).unwrap();
    (base, prj)
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        // the sheet fonts load on a worker and repaint when they land; on a busy build PC that comes late, next to
        // the hover tooltip and the autosave wake-up, and the default 4 settle steps ran out (desktop run
        // 48707174082, linux-wsl) – more steps to settle, the checks are unchanged
        .with_max_steps(32)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn prj_text(prj: &std::path::Path) -> String {
    String::from_utf8_lossy(&std::fs::read(prj).unwrap()).to_string()
}

fn right_click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// The Projects panel's project entry: right-click › Add New to Project › Schematic – Sheet1.SchDoc opens, is listed as
/// "(not saved)", nothing is on disk; a wire + File › Save (Ctrl+S) writes the file and the project file's
/// [Document8]; reopened, the project lists and loads it with the wire.
#[test]
fn add_new_schematic_from_the_projects_panel_saves_into_the_project() {
    let (base, prj) = sample("sch");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = harness(app);
    right_click(&mut h, "Demo.PrjPcb project");
    let sub = h
        .query_all_by_label_contains("Add New to Project")
        .last()
        .expect("context submenu");
    sub.click();
    h.run();
    h.query_all_by_label("Schematic").last().unwrap().click();
    h.run();
    h.run();
    let doc = "Sheet1.SchDoc";
    assert!(h.state().open_tabs().iter().any(|t| t.title() == doc));
    assert!(h.query_by_label("Sheet1.SchDoc (not saved)").is_some());
    let file = prj.parent().unwrap().join(doc);
    assert!(!file.exists(), "nothing written before the save");
    assert!(!prj_text(&prj).contains(doc));
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.is_dirty(doc) && p.is_new(doc));
        let ed = p.editor(doc).unwrap();
        ed.add(
            tr_io_refeda::schdoc::new::wire(&[
                Point::new(mil(1000.0), mil(1000.0)),
                Point::new(mil(2000.0), mil(1000.0)),
            ]),
            "Place Wire",
        );
    }
    let m = h.state_mut().project.as_mut().unwrap().save(doc).unwrap();
    assert!(m.contains("added to"), "{m}");
    h.run();
    assert!(file.is_file());
    let t = prj_text(&prj);
    assert!(
        t.contains("[Document8]\r\nDocumentPath=Sheet1.SchDoc\r\n[Parameter1]"),
        "{t}"
    );
    assert!(h.query_by_label("Sheet1.SchDoc (not saved)").is_none());
    assert!(!h.state().project.as_ref().unwrap().is_dirty(doc));
    // reopened: listed, loads with its wire
    let mut p2 = tr_ui::project::OpenProject::open(&prj).unwrap();
    assert!(p2.project.documents.iter().any(|d| d.path == doc));
    assert_eq!(p2.load(doc).unwrap().of_kind(SchKind::Wire).count(), 1);
    // the next new sheet gets the next free name
    assert_eq!(p2.next_new_name(NewDocKind::Schematic), "Sheet2.SchDoc");
    let _ = std::fs::remove_dir_all(&base);
}

/// Project › Add New to Project › PCB: PCB1.PcbDoc (blank 2-layer board) opens; a track + save writes it and the
/// project file entry; the saved board reads back with the track.
#[test]
fn add_new_pcb_saves_a_board_with_a_track() {
    let (base, prj) = sample("pcb");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::Pcb).unwrap();
    assert_eq!(doc, "PCB1.PcbDoc");
    let mut h = harness(app);
    h.run();
    assert!(h.query_by_label("PCB1.PcbDoc (not saved)").is_some());
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(&doc).unwrap();
        ed.add_tracks(
            &[(
                tr_model::Layer::Copper(0),
                tr_model::Point::mil(1000.0, 1000.0),
                tr_model::Point::mil(2500.0, 1000.0),
                tr_model::mil(10.0),
                None,
            )],
            "Route",
        );
        p.save(&doc).unwrap();
    }
    let file = prj.parent().unwrap().join(&doc);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(b.tracks().len(), 1);
    assert!(prj_text(&prj).contains("DocumentPath=PCB1.PcbDoc"));
    let _ = std::fs::remove_dir_all(&base);
}

/// QUEUE Q-029: Add New to Project › PCB, a via (Place › Via) and a string (Place › String) – the blank board has
/// no via / text record to copy; the save writes both and the board read back after the save holds them.
#[test]
fn add_new_pcb_saves_a_board_with_a_via_and_a_string() {
    let (base, prj) = sample("pcb_via");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::Pcb).unwrap();
    let mut h = harness(app);
    h.run();
    let msg = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(&doc).unwrap();
        ed.add_via(
            tr_model::Point::mil(1000.0, 1000.0),
            tr_model::mil(24.0),
            tr_model::mil(12.0),
            None,
            "Place Via",
        );
        ed.add_text(
            tr_model::Layer::Overlay(tr_model::Side::Top),
            tr_model::Point::mil(2000.0, 1000.0),
            tr_model::mil(60.0),
            tr_model::mil(6.0),
            "String",
            "Place String",
        );
        p.save(&doc).unwrap()
    };
    assert!(
        msg.contains("(0 objects changed, 2 added, 0 deleted"),
        "{msg}"
    );
    let file = prj.parent().unwrap().join(&doc);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(b.vias().len(), 1);
    assert_eq!(b.texts().len(), 1);
    assert_eq!(b.texts().iter().next().unwrap().text, "String");
    // the editor holds the re-read board with both objects
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(&doc).unwrap();
    assert_eq!(ed.board.vias().len(), 1);
    assert_eq!(ed.board.texts().len(), 1);
    let _ = std::fs::remove_dir_all(&base);
}

/// Closing a never-saved document with Don't Save drops it from the project (no file, no project entry); an existing
/// file of the default name is never overwritten (the name skips it).
#[test]
fn dont_save_drops_a_new_document_and_names_skip_existing_files() {
    let (base, prj) = sample("discard");
    let dir = prj.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("Sheet1.SchDoc"), b"not ours").unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::Schematic).unwrap();
    assert_eq!(doc, "Sheet2.SchDoc", "Sheet1.SchDoc exists on disk");
    let mut h = harness(app);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run();
    h.run();
    h.get_by_label("Save changes to Sheet2.SchDoc?");
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.project.documents.iter().any(|d| d.path == doc));
    assert!(!dir.join(&doc).exists());
    assert!(!prj_text(&prj).contains("Sheet2"));
    assert_eq!(
        std::fs::read(dir.join("Sheet1.SchDoc")).unwrap(),
        b"not ours"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// Add Existing to Project…: a document outside the project folder joins the project file with a relative path
/// (`..\ext\Top.SchDoc`), opens from the tree; the same file again is refused with a message in the window.
#[test]
fn add_existing_outside_the_folder_is_relative_and_once_only() {
    let (base, prj) = sample("existing");
    let ext = tr_io_refeda::sample::write_sample_project(&base.join("ext")).unwrap();
    let ext_top = ext.parent().unwrap().join("Top.SchDoc");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = harness(app);
    right_click(&mut h, "Demo.PrjPcb project");
    h.query_all_by_label("Add Existing to Project…")
        .last()
        .unwrap()
        .click();
    h.run();
    assert!(h.state().add_existing.is_some());
    h.state_mut().add_existing.as_mut().unwrap().path = ext_top.to_string_lossy().to_string();
    h.run();
    h.get_by_label("Add").click();
    h.run();
    assert!(h.state().add_existing.is_none(), "window closed");
    let t = prj_text(&prj);
    assert!(
        t.contains("[Document8]\r\nDocumentPath=..\\ext\\Top.SchDoc\r\n"),
        "{t}"
    );
    let p = h.state_mut().project.as_mut().unwrap();
    assert_eq!(
        p.resolve("..\\ext\\Top.SchDoc").canonicalize().unwrap(),
        ext_top.canonicalize().unwrap()
    );
    assert!(p.load("..\\ext\\Top.SchDoc").is_ok());
    // again: refused, the window stays with the reason
    h.state_mut().open_add_existing();
    h.state_mut().add_existing.as_mut().unwrap().path = ext_top.to_string_lossy().to_string();
    h.run();
    h.get_by_label("Add").click();
    h.run();
    let ae = h.state().add_existing.as_ref().expect("window stays");
    assert!(ae
        .error
        .as_deref()
        .unwrap()
        .contains("already in the project"));
    assert_eq!(prj_text(&prj).matches("ext\\Top.SchDoc").count(), 1);
    let _ = std::fs::remove_dir_all(&base);
}

/// Q-114 (M1 steps 9 / 13 need it): a board of Add New to Project › PCB starts with six design rules and a Design
/// Rule Checker options record – Design › Rules… lists the rules, a rule type can be unticked for the batch check
/// (one undo step), and the first save writes rules and options; read back equal.
#[test]
fn add_new_pcb_has_rules_and_checker_options() {
    use tr_model::{DrcList, RuleType};
    let (base, prj) = sample("pcbrules");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let doc = app.add_new_document(NewDocKind::Pcb).unwrap();
    let mut h = harness(app);
    h.run();
    let mut o = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards.get(&doc).unwrap().as_ref().unwrap().board();
        let names: Vec<&str> = b
            .rules()
            .iter()
            .filter(|r| !r.is_derived())
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Clearance",
                "Width",
                "RoutingVias",
                "HoleSize",
                "ShortCircuit",
                "UnRoutedNet"
            ]
        );
        b.drc_options().clone()
    };
    assert!(o.in_file());
    // the rules editor lists them
    h.state_mut().open_rules_editor(&doc);
    h.run();
    for row in ["Row Clearance", "Row Width", "Row UnRoutedNet"] {
        assert!(h.query_by_label(row).is_some(), "{row}");
    }
    // a tick of the Design Rule Checker is an edit of the board and is saved with it
    assert_eq!(o.ticked(DrcList::Batch, &RuleType::UnRoutedNet), Some(true));
    assert!(o.set_ticked(DrcList::Batch, &RuleType::UnRoutedNet, false));
    assert!(h.state_mut().set_drc_options(&doc, o.clone()));
    h.state_mut().project.as_mut().unwrap().save(&doc).unwrap();
    let file = prj.parent().unwrap().join(&doc);
    let (b, st) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert!(!st.drc_options_default);
    assert_eq!(b.drc_options(), &o);
    assert_eq!(b.rules().iter().filter(|r| !r.is_derived()).count(), 6);
    let _ = std::fs::remove_dir_all(&base);
}
