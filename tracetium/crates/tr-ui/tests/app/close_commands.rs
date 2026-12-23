//! QUEUE Q-014 (P-env-0149): close commands – tab right-click › Close <name> / Close All <kind> Documents / Close All
//! Documents, Project › Close Project Documents / Close Project (also on the project's right-click menu), Window ›
//! Close Documents / Close All, File › Close; opening another project replaces the open one. Every modified document
//! is asked about first (Save / Don't Save / Cancel; Cancel stops the whole command). Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_ui::{Tab, TracetiumApp};

const CHILD: &str = "Child.SchDoc";
const TOP: &str = "Top.SchDoc";
const BOARD: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-closecmd-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    for d in [TOP, BOARD, CHILD] {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn run(h: &mut Harness<'static, TracetiumApp>) {
    h.run();
    h.run();
}

/// Move the note of Child.SchDoc 100 mil right (the document is modified).
fn edit_child(h: &mut Harness<'static, TracetiumApp>) -> tr_model::units::Point {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(CHILD).unwrap().as_mut().unwrap();
    let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
    ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    h.run();
    f.location + tr_model::units::Point::new(mil(100.0), 0)
}

fn tabs(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state().open_document_tabs()
}

fn note_on_disk(dir: &std::path::Path) -> tr_model::units::Point {
    tr_io_refeda::schdoc::read_schdoc(&dir.join(CHILD))
        .unwrap()
        .of_kind(SchKind::TextFrame)
        .next()
        .unwrap()
        .location
}

fn tab_menu(h: &mut Harness<'static, TracetiumApp>, tab: &str, item: &str) {
    h.get_by_label(&format!("{tab} tab")).click_secondary();
    run(h);
    h.get_by_label(item).click();
    run(h);
}

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    run(h);
}

#[test]
fn tab_menu_close_all_of_the_same_kind_asks_for_the_modified_sheet() {
    let (mut h, dir) = harness("kind");
    let before = note_on_disk(&dir);
    edit_child(&mut h);
    assert_eq!(tabs(&h).len(), 3);
    tab_menu(&mut h, TOP, "Close All Schematic Documents");
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(tabs(&h).len(), 3, "nothing closes before the answer");
    // Cancel stops the whole command: the unmodified Top.SchDoc stays too
    h.get_by_label("Cancel").click();
    run(&mut h);
    assert_eq!(tabs(&h).len(), 3);
    assert!(h.state().close_prompt.is_none());
    // again – Don't Save: both sheets close, the board stays, the file is unchanged
    tab_menu(&mut h, TOP, "Close All Schematic Documents");
    h.get_by_label("Don't Save").click();
    run(&mut h);
    assert_eq!(tabs(&h), vec![BOARD.to_string()]);
    assert_eq!(note_on_disk(&dir), before);
    assert!(h.state().project.is_some(), "the project stays open");
}

#[test]
fn tab_menu_close_one_and_close_all_documents() {
    let (mut h, _dir) = harness("all");
    tab_menu(&mut h, BOARD, "Close Demo.PcbDoc");
    assert_eq!(tabs(&h), vec![TOP.to_string(), CHILD.to_string()]);
    tab_menu(&mut h, TOP, "Close All Documents");
    assert!(tabs(&h).is_empty());
    assert!(h.state().close_prompt.is_none(), "unmodified: no question");
    assert!(h.state().project.is_some());
}

#[test]
fn project_close_project_asks_cancel_keeps_save_writes_and_closes() {
    let (mut h, dir) = harness("prj");
    let moved = edit_child(&mut h);
    menu(&mut h, "Project", "Close Project");
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Cancel").click();
    run(&mut h);
    assert!(h.state().project.is_some(), "Cancel: the project stays");
    assert_eq!(tabs(&h).len(), 3);
    // the modified document need not be open as a tab: Close Project still asks for it
    let loc = h
        .state()
        .dock()
        .find_tab(&Tab::Document(CHILD.into()))
        .unwrap();
    h.state_mut().dock_mut().remove_tab(loc);
    run(&mut h);
    menu(&mut h, "Project", "Close Project");
    h.get_by_label("Save").click();
    run(&mut h);
    assert!(h.state().project.is_none(), "the project is closed");
    assert!(tabs(&h).is_empty());
    assert_eq!(note_on_disk(&dir), moved, "saved before closing");
    h.get_by_label("No project in the workspace");
}

#[test]
fn project_right_click_close_project_documents_keeps_the_project() {
    let (mut h, _dir) = harness("rc");
    h.get_by_label("Demo.PrjPcb project").click_secondary();
    run(&mut h);
    h.get_by_label("Close Project Documents").click();
    run(&mut h);
    assert!(tabs(&h).is_empty());
    assert!(h.state().project.is_some());
    // and Close Project from the same menu, nothing modified: no question
    h.get_by_label("Demo.PrjPcb project").click_secondary();
    run(&mut h);
    h.get_by_label("Close Project").click();
    run(&mut h);
    assert!(h.state().project.is_none());
    assert!(h.state().close_prompt.is_none());
}

#[test]
fn window_close_documents_and_close_all() {
    let (mut h, dir) = harness("win");
    let before = note_on_disk(&dir);
    edit_child(&mut h);
    menu(&mut h, "Window", "Close Documents");
    h.get_by_label("Don't Save").click();
    run(&mut h);
    assert!(tabs(&h).is_empty());
    assert!(h.state().project.is_some());
    assert_eq!(note_on_disk(&dir), before);
    h.state_mut().open_document(TOP);
    run(&mut h);
    menu(&mut h, "Window", "Close All");
    assert!(tabs(&h).is_empty());
    assert!(h.state().project.is_none());
}

#[test]
fn file_close_closes_the_active_document() {
    let (mut h, _dir) = harness("file");
    let n = tabs(&h).len();
    menu(&mut h, "File", "Close  Ctrl+F4");
    assert_eq!(tabs(&h).len(), n - 1);
}

#[test]
fn opening_another_project_asks_for_modified_documents_first() {
    let (mut h, dir) = harness("open");
    let other = dir.join("other");
    let prj2 = tr_io_refeda::sample::write_sample_project(&other).unwrap();
    let first = h.state().project.as_ref().unwrap().file.clone();
    edit_child(&mut h);
    h.state_mut().open_input(&prj2.to_string_lossy()).unwrap();
    run(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        first,
        "not replaced before the answer"
    );
    h.get_by_label("Cancel").click();
    run(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        first,
        "Cancel keeps the project"
    );
    h.state_mut().open_input(&prj2.to_string_lossy()).unwrap();
    run(&mut h);
    h.get_by_label("Don't Save").click();
    run(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "the other project is open"
    );
}
