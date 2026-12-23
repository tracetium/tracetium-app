//! QUEUE Q-343 step 1/2: File › Recent Documents – opened documents are recorded (a library as its library file),
//! listed newest first, kept across a restart (own config folder) and opened again from the menu: in the open
//! project directly, in another project after that project is opened (also after the save question of a deferred
//! Properties draft, FINDINGS Q-343-p2-1), a vanished file gets one Messages line. Synthetic sample projects.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::SchKind;
use tr_ui::recent;
use tr_ui::TracetiumApp;

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-recentdocs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// File › Recent Documents › <path of `file`>.
fn pick_recent(h: &mut Harness<'static, TracetiumApp>, file: &Path) {
    h.get_by_label("File").click();
    h.run_steps(10);
    // the submenu comes before File › All Recent Documents and Projects… (which contains the same words)
    h.query_all_by_label_contains("Recent Documents")
        .next()
        .unwrap()
        .click();
    h.run_steps(10);
    h.get_by_label(&recent::canonical(file).display().to_string())
        .click();
    for _ in 0..6 {
        h.run();
    }
}

fn tab_open(h: &Harness<'static, TracetiumApp>, title: &str) -> bool {
    h.state().open_tabs().iter().any(|t| t.title() == title)
}

fn project_file(h: &Harness<'static, TracetiumApp>) -> PathBuf {
    h.state().project.as_ref().unwrap().file.clone()
}

#[test]
fn an_opened_sheet_is_listed_and_reopens_from_the_menu_in_the_open_project() {
    let dir = temp("same");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    app.open_document("Top.SchDoc");
    let docs = app.recent_docs.clone();
    assert_eq!(docs.len(), 2, "{docs:?}");
    assert_eq!(
        docs[0].doc,
        recent::canonical(&dir.join("Top.SchDoc")),
        "newest first"
    );
    assert_eq!(docs[1].doc, recent::canonical(&dir.join("Child.SchDoc")));
    assert_eq!(docs[0].project, Some(recent::canonical(&prj)));
    let mut h = harness(app);
    h.state_mut().close_documents(
        vec!["Child.SchDoc".into()],
        tr_ui::closecmd::CloseThen::Nothing,
    );
    h.run();
    assert!(!tab_open(&h, "Child.SchDoc"), "the tab closed");
    pick_recent(&mut h, &dir.join("Child.SchDoc"));
    assert!(
        tab_open(&h, "Child.SchDoc"),
        "messages: {:?}",
        h.state().messages
    );
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    assert!(
        h.state().close_prompt.is_none(),
        "no question, the project was not reopened"
    );
    assert_eq!(
        h.state().recent_docs[0].doc,
        recent::canonical(&dir.join("Child.SchDoc"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_component_is_listed_as_its_library_file_and_a_failed_load_is_not_listed() {
    let dir = temp("lib");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Sample.SchLib");
    assert_eq!(
        app.recent_docs[0].doc,
        recent::canonical(&dir.join("Sample.SchLib"))
    );
    app.open_document("Sample.PcbLib|R0603");
    assert_eq!(
        app.recent_docs[0].doc,
        recent::canonical(&dir.join("Sample.PcbLib"))
    );
    assert!(app
        .recent_docs
        .iter()
        .all(|e| !e.doc.to_string_lossy().contains('|')));
    std::fs::write(dir.join("Demo.PcbDoc"), b"not a board").unwrap();
    let before = app.recent_docs.len();
    app.open_document("Demo.PcbDoc");
    assert_eq!(
        app.recent_docs.len(),
        before,
        "a board that did not load is not recorded"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of the sample whose Child.SchDoc lies two folders below the project file (`a/b/Child.SchDoc`).
fn deep_project(dir: &Path) -> PathBuf {
    let prj = tr_io_refeda::sample::write_sample_project(dir).unwrap();
    std::fs::create_dir_all(dir.join("a").join("b")).unwrap();
    std::fs::rename(
        dir.join("Child.SchDoc"),
        dir.join("a").join("b").join("Child.SchDoc"),
    )
    .unwrap();
    let text = std::fs::read_to_string(&prj).unwrap();
    std::fs::write(
        &prj,
        text.replace(
            "DocumentPath=Child.SchDoc",
            "DocumentPath=a\\b\\Child.SchDoc",
        ),
    )
    .unwrap();
    prj
}

#[test]
fn a_sheet_of_another_project_two_folders_down_reopens_that_project_with_the_sheet() {
    let dir = temp("deep");
    let prj1 = deep_project(&dir.join("one"));
    let prj2 = tr_io_refeda::sample::write_sample_project(&dir.join("two")).unwrap();
    let sheet = dir.join("one").join("a").join("b").join("Child.SchDoc");
    let mut app = TracetiumApp::new();
    app.open_project(&prj1).unwrap();
    app.open_document("a\\b\\Child.SchDoc");
    assert_eq!(app.recent_docs[0].doc, recent::canonical(&sheet));
    app.open_project(&prj2).unwrap();
    let mut h = harness(app);
    pick_recent(&mut h, &sheet);
    assert_eq!(project_file(&h), prj1, "messages: {:?}", h.state().messages);
    assert!(
        tab_open(&h, "Child.SchDoc"),
        "messages: {:?}",
        h.state().messages
    );
    assert_eq!(h.state().active_doc.as_deref(), Some("a\\b\\Child.SchDoc"));
    assert!(h.state().recent_pending_is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_list_survives_a_restart_and_a_vanished_file_says_so_and_stays_listed() {
    let dir = temp("persist");
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("p")).unwrap();
    let cfg = dir.join("cfg");
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    app.open_document("Demo.PcbDoc");
    let kept = app.recent_docs.clone();
    assert!(std::fs::read_to_string(cfg.join("recent_documents.txt"))
        .unwrap()
        .contains("Demo.PcbDoc"));
    // a new app on the same config folder (what with_user_config loads)
    assert_eq!(recent::load_docs(Some(&cfg)), kept);
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    app.recent_docs = recent::load_docs(Some(&cfg));
    std::fs::remove_file(dir.join("p").join("Demo.PcbDoc")).unwrap();
    let mut h = harness(app);
    pick_recent(&mut h, &dir.join("p").join("Demo.PcbDoc"));
    let gone = recent::doc_not_found(&kept[0].doc);
    assert!(
        h.state().messages.contains(&gone),
        "{:?}",
        h.state().messages
    );
    assert!(h.state().project.is_none(), "nothing opened");
    assert_eq!(h.state().recent_docs, kept, "the entry stays");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Open prj1 with Child.SchDoc selected R1, record Child.SchDoc of prj2, back in prj1 with a half-typed Comment.
fn draft_setup(tag: &str) -> (Harness<'static, TracetiumApp>, PathBuf, PathBuf, PathBuf) {
    let dir = temp(tag);
    let prj1 = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj2 = tr_io_refeda::sample::write_sample_project(&dir.join("other")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj2).unwrap();
    app.open_document("Top.SchDoc");
    app.open_project(&prj1).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = harness(app);
    let id = h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::Component)
        .next()
        .unwrap()
        .id;
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert("Child.SchDoc".into(), vec![id]);
    h.run();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some("10k"))
        .expect("the Comment field shows 10k")
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..3 {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text("47k");
    h.run();
    let top2 = dir.join("other").join("Top.SchDoc");
    (h, dir, prj1, top2)
}

#[test]
fn a_recent_sheet_of_another_project_with_a_half_typed_value_asks_then_opens_exactly_that_sheet() {
    let (mut h, dir, prj1, top2) = draft_setup("draftsave");
    // the keyboard route of the menu: the Properties field keeps focus, so the switch is deferred (Q-245)
    let e = h
        .state()
        .recent_docs
        .iter()
        .find(|e| e.doc == recent::canonical(&top2))
        .cloned()
        .unwrap();
    h.state_mut().open_recent_document(&e);
    for _ in 0..4 {
        h.run();
    }
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(project_file(&h), prj1, "not replaced before the answer");
    h.get_by_label("Save").click();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(project_file(&h), dir.join("other").join("Demo.PrjPcb"));
    assert_eq!(
        h.state().active_doc.as_deref(),
        Some("Top.SchDoc"),
        "{:?}",
        h.state().messages
    );
    assert!(h.state().recent_pending_is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancelling_the_question_keeps_the_project_and_the_sheet_never_opens_later() {
    let (mut h, dir, prj1, top2) = draft_setup("draftcancel");
    let e = h
        .state()
        .recent_docs
        .iter()
        .find(|e| e.doc == recent::canonical(&top2))
        .cloned()
        .unwrap();
    h.state_mut().open_recent_document(&e);
    for _ in 0..4 {
        h.run();
    }
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Cancel").click();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(project_file(&h), prj1, "Cancel keeps the project");
    assert!(h.state().recent_pending_is_empty(), "the target is dropped");
    // opening the other project later by hand does not bring the old target along
    let prj2 = dir.join("other").join("Demo.PrjPcb");
    h.state_mut().open_project(&prj2).unwrap();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(project_file(&h), prj2);
    assert!(!tab_open(&h, "Top.SchDoc"), "the old target did not open");
    let _ = std::fs::remove_dir_all(&dir);
}
