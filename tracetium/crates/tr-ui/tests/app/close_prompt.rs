//! RUNBOOK §4g (data loss): closing a MODIFIED document (Ctrl+F4 / tab ×), File › Exit or the window's close button
//! asks Save / Don't Save / Cancel – before, the tab closed silently and an exit dropped the edits. Synthetic sample.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_ui::{AppRequest, TracetiumApp};

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-close-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// Move the note 100 mil right through the editor (one undo step → the document is modified).
fn edit(h: &mut Harness<'static, TracetiumApp>) -> tr_model::units::Point {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
    ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    h.run();
    f.location + tr_model::units::Point::new(mil(100.0), 0)
}

fn tab_open(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().open_tabs().iter().any(|t| t.title() == DOC)
}

fn ctrl_f4(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run();
    h.run();
}

#[test]
fn ctrl_f4_on_a_modified_sheet_asks_cancel_keeps_dont_save_drops() {
    let (mut h, dir) = harness("tab");
    let moved = edit(&mut h);
    ctrl_f4(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert!(tab_open(&h), "nothing closes before the answer");
    // Cancel: still open, still modified
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(tab_open(&h));
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
    assert!(h.state().close_prompt.is_none());
    // Esc = Cancel too
    ctrl_f4(&mut h);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(tab_open(&h) && h.state().close_prompt.is_none());
    // Don't Save: the tab closes, the edit is dropped – opened again, the sheet is the file on disk
    ctrl_f4(&mut h);
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert!(!tab_open(&h));
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
    h.state_mut().open_document(DOC);
    h.run();
    let f = h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::TextFrame)
        .next()
        .unwrap()
        .clone();
    assert_ne!(f.location, moved, "the dropped edit is gone");
    let disk = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        disk.of_kind(SchKind::TextFrame).next().unwrap().location,
        f.location
    );
}

#[test]
fn file_exit_and_window_close_ask_save_writes_the_file_then_exit() {
    let (mut h, dir) = harness("exit");
    let moved = edit(&mut h);
    // the window's close button: cancelled, the question shows
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    h.run();
    h.run();
    h.get_by_label("Save changes to Child.SchDoc?");
    assert!(h.state().requests.is_empty(), "no exit before the answer");
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().requests.is_empty(), "Cancel: no exit");
    // File › Exit → Save: written, then the exit request
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Exit").click();
    h.run();
    h.run();
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(h.state().requests.contains(&AppRequest::Exit));
    let disk = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        disk.of_kind(SchKind::TextFrame).next().unwrap().location,
        moved
    );
}

#[test]
fn unmodified_documents_close_and_exit_without_a_question() {
    let (mut h, _dir) = harness("clean");
    ctrl_f4(&mut h);
    assert!(!tab_open(&h));
    assert!(h.state().close_prompt.is_none());
    h.state_mut().request_exit();
    assert!(h.state().requests.contains(&AppRequest::Exit));
}
