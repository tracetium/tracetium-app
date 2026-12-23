//! QUEUE Q-212 (Q-177 check 7, data loss): a value typed into a Properties field but not yet confirmed (the field
//! still has the keyboard, no Enter, no Tab) must not be lost silently by File › Save (Ctrl+S), closing the tab
//! (Ctrl+F4), the window's close button or File › Exit – it is committed first (valid text: the change is saved / the
//! close asks Save / Don't Save / Cancel) or, when it is not a valid value (half-typed number), the document keeps its
//! old value and nothing broken is written. Then the file is read back. Synthetic sample.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::mil;
use tr_ui::{AppRequest, TracetiumApp};

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-draft-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let c = comp(&h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![c.id]);
    h.run();
    h.run();
    (h, dir)
}

fn comp(h: &Harness<'static, TracetiumApp>) -> SchObject {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::Component)
        .next()
        .unwrap()
        .clone()
}

fn comment(s: &tr_model::sch::Sheet) -> String {
    let c = s.of_kind(SchKind::Component).next().unwrap();
    s.children(c.id)
        .find(|o| o.kind == SchKind::Parameter && o.name == "Comment")
        .unwrap()
        .text
        .clone()
}

fn mem_comment(h: &Harness<'static, TracetiumApp>) -> String {
    comment(
        &h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet,
    )
}

fn disk(dir: &std::path::Path) -> tr_model::sch::Sheet {
    tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap()
}

/// Replace the text of the field showing `old` by `new` and leave the field focused (no Enter, no Tab).
fn half_type(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.is_focused() && n.value().as_deref() == Some(new)),
        "the field still has the keyboard and shows the typed text"
    );
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

fn tab_open(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().open_tabs().iter().any(|t| t.title() == DOC)
}

#[test]
fn ctrl_s_with_a_half_typed_comment_saves_the_typed_value() {
    let (mut h, dir) = harness("save");
    half_type(&mut h, "10k", "47k");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    h.run();
    h.run();
    assert_eq!(mem_comment(&h), "47k", "the typed value is committed");
    assert_eq!(comment(&disk(&dir)), "47k", "and saved");
    assert!(!dirty(&h), "saved: not modified any more");
}

#[test]
fn ctrl_f4_with_a_half_typed_comment_asks_and_save_writes_it() {
    let (mut h, dir) = harness("tab");
    assert!(!dirty(&h));
    half_type(&mut h, "10k", "47k");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run();
    h.run();
    h.run();
    h.get_by_label("Save changes to Child.SchDoc?");
    assert!(tab_open(&h), "nothing closes before the answer");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(!tab_open(&h));
    assert_eq!(comment(&disk(&dir)), "47k");
    // reopened: the saved value
    h.state_mut().open_document(DOC);
    h.run();
    assert_eq!(mem_comment(&h), "47k");
}

#[test]
fn window_close_with_a_half_typed_comment_asks_and_dont_save_keeps_the_file() {
    let (mut h, dir) = harness("exit");
    half_type(&mut h, "10k", "47k");
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    h.run();
    h.run();
    h.run();
    h.get_by_label("Save changes to Child.SchDoc?");
    assert!(h.state().requests.is_empty(), "no exit before the answer");
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert!(h.state().requests.contains(&AppRequest::Exit));
    assert_eq!(
        comment(&disk(&dir)),
        "10k",
        "Don't Save: the file is untouched"
    );
}

#[test]
fn file_exit_with_a_half_typed_comment_asks_and_save_writes_it() {
    let (mut h, dir) = harness("fexit");
    half_type(&mut h, "10k", "47k");
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Exit").click();
    h.run();
    h.run();
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(h.state().requests.contains(&AppRequest::Exit));
    assert_eq!(comment(&disk(&dir)), "47k");
}

#[test]
fn half_typed_invalid_number_keeps_the_old_location_on_save_and_close() {
    let (mut h, dir) = harness("bad");
    let before = comp(&h).location;
    assert_eq!(before.x, mil(3000.0));
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    h.run();
    h.run();
    assert_eq!(
        comp(&h).location,
        before,
        "an invalid number changes nothing"
    );
    let d = disk(&dir);
    let dc = d.of_kind(SchKind::Component).next().unwrap();
    assert_eq!(dc.location, before, "the file keeps the old location");
    // nothing else changed: closing does not ask, the tab closes, reopened = the old location
    half_type(&mut h, "3000mil", "-");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run();
    h.run();
    h.run();
    assert!(h.state().close_prompt.is_none(), "nothing to save");
    assert!(!tab_open(&h));
    h.state_mut().open_document(DOC);
    h.run();
    assert_eq!(comp(&h).location, before);
}

/// A close command reached without a pointer click (keyboard menu, an accessibility click – the field keeps the
/// keyboard): it waits for the field to commit and then asks.
#[test]
fn close_command_without_a_pointer_click_commits_the_half_typed_value_first() {
    let (mut h, dir) = harness("cmd");
    half_type(&mut h, "10k", "47k");
    h.state_mut().request_exit();
    assert!(
        h.state().requests.is_empty(),
        "nothing yet: the field commits first"
    );
    h.run();
    h.run();
    h.run();
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(mem_comment(&h), "47k");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(h.state().requests.contains(&AppRequest::Exit));
    assert_eq!(comment(&disk(&dir)), "47k");
}
