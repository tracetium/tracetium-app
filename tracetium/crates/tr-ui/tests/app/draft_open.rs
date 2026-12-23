//! QUEUE Q-245 (Q-212-r1-1, data loss): a project file dropped onto the window while a Properties value is typed
//! but not confirmed (the field still has the keyboard, no Enter, no Tab) must not be lost silently – the drop
//! (and the keyboard open route) never moves egui focus, so the unconfirmed value has to be committed first and the
//! open command asked two frames later. A valid draft (Comment 10k → 47k) is committed and asked: Save writes it
//! and switches to the dropped project, Don't Save keeps the file, Cancel keeps the draft; a half-typed invalid
//! Location X (12.5m) is refused and the other project opens without a question. Synthetic sample.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

thread_local! {
    /// The path the test's `file_picker` returns (the `FilePicker` type is a bare fn pointer).
    static PICK: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn pick_prj2(_start: Option<&std::path::Path>) -> Result<Option<std::path::PathBuf>, String> {
    Ok(PICK.with(|p| p.borrow().clone()))
}

/// Open the sample project (prj1) and a second sample project in a sibling folder (prj2); select R1 on Child.SchDoc.
fn harness(
    tag: &str,
) -> (
    Harness<'static, TracetiumApp>,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let dir = std::env::temp_dir().join(format!("tr-ui-draftopen-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj1 = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj2 = tr_io_refeda::sample::write_sample_project(&dir.join("other")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj1).unwrap();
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
    (h, dir, prj1, prj2)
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

fn note_on_disk(dir: &std::path::Path) -> tr_model::units::Point {
    disk(dir)
        .of_kind(SchKind::TextFrame)
        .next()
        .unwrap()
        .location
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

/// Move the note of Child.SchDoc 100 mil right (the document is modified).
fn edit_child(h: &mut Harness<'static, TracetiumApp>) -> tr_model::units::Point {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
    ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    h.run();
    f.location + tr_model::units::Point::new(mil(100.0), 0)
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

fn tab_open(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().open_tabs().iter().any(|t| t.title() == DOC)
}

#[derive(Debug)]
struct TestDrop(std::path::PathBuf);
impl egui::DroppedFile for TestDrop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Drop `path` onto the window (drag & drop from the system file manager).
fn drop(h: &mut Harness<'static, TracetiumApp>, path: &std::path::Path) {
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(TestDrop(path.to_path_buf())));
}

/// Run the two-frame draft commit + ask (the same wait the drop handler's deferral needs).
fn settle(h: &mut Harness<'static, TracetiumApp>) {
    h.run();
    h.run();
    h.run();
}

#[test]
fn drop_of_another_project_with_a_half_typed_comment_asks_and_save_writes_and_switches() {
    let (mut h, dir, prj1, prj2) = harness("save");
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "the project is not replaced before the answer"
    );
    assert_eq!(mem_comment(&h), "47k", "the typed value is committed first");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "Save switches to the dropped project"
    );
    assert_eq!(
        comment(&disk(&dir)),
        "47k",
        "Save wrote the committed draft"
    );
}

#[test]
fn drop_of_another_project_with_a_half_typed_comment_dont_save_keeps_the_file() {
    let (mut h, dir, _prj1, prj2) = harness("dontsave");
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "Don't Save still switches to the dropped project"
    );
    assert_eq!(
        comment(&disk(&dir)),
        "10k",
        "Don't Save keeps the file untouched"
    );
}

#[test]
fn drop_of_another_project_with_a_half_typed_comment_cancel_keeps_the_project_and_the_draft() {
    let (mut h, _dir, prj1, prj2) = harness("cancel");
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(h.state().close_prompt.is_none(), "the question is gone");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "Cancel keeps the project"
    );
    assert_eq!(
        mem_comment(&h),
        "47k",
        "Cancel keeps the committed draft in memory"
    );
    assert!(dirty(&h), "the document is still modified");
}

#[test]
fn drop_of_another_project_with_a_half_typed_invalid_location_opens_without_asking() {
    let (mut h, dir, _prj1, prj2) = harness("invalid");
    let before = comp(&h).location;
    assert_eq!(before.x, mil(3000.0));
    half_type(&mut h, "3000mil", "12.5m");
    drop(&mut h, &prj2);
    settle(&mut h);
    assert!(
        h.state().close_prompt.is_none(),
        "an invalid number changes nothing, so there is nothing to ask about"
    );
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "the other project opens without asking"
    );
    let sheet = disk(&dir);
    let dc = sheet.of_kind(SchKind::Component).next().unwrap();
    assert_eq!(dc.location, before, "the file keeps the old location");
}

#[test]
fn dirty_document_and_a_half_typed_comment_save_writes_both() {
    let (mut h, dir, _prj1, prj2) = harness("both");
    let note_after = edit_child(&mut h);
    assert!(dirty(&h));
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "Save switches to the dropped project"
    );
    assert_eq!(comment(&disk(&dir)), "47k", "the draft is written");
    assert_eq!(
        note_on_disk(&dir),
        note_after,
        "the earlier edit is written too"
    );
}

#[test]
fn open_project_enter_route_opens_once_without_asking() {
    use egui_kittest::kittest::NodeT;
    let (mut h, _dir, _prj1, prj2) = harness("enter");
    // nothing dirty: File › Open Project… reached by keyboard (Ctrl+O), the path field, Enter
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::O);
    h.run();
    assert!(
        h.query_all_by_label("Open Project").next().is_some(),
        "the Open Project window is shown"
    );
    // focus the path field inside the dialog window (the Properties panel shows fields too)
    let field = h
        .query_all(by().role(Role::TextInput))
        .find(|n| {
            let mut p = n.accesskit_node().parent();
            while let Some(x) = p {
                if x.role() == Role::Window && x.parent().is_some() {
                    return true;
                }
                p = x.parent();
            }
            false
        })
        .expect("Open Project path field");
    field.focus();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("the path field has the keyboard")
        .type_text(&prj2.to_string_lossy());
    h.run();
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "Enter opens the other project exactly once"
    );
    assert!(
        h.state().close_prompt.is_none(),
        "nothing was dirty, so no question"
    );
    assert!(
        h.query_all_by_label("Open Project").next().is_none(),
        "the Open Project window is gone"
    );
}

#[test]
fn drop_of_the_open_projects_own_document_asks_cancel_keeps_the_draft() {
    let (mut h, dir, prj1, _prj2) = harness("owncancel");
    let child = dir.join(DOC);
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &child);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "the project is not replaced before the answer"
    );
    assert_eq!(mem_comment(&h), "47k", "the draft is committed");
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(h.state().close_prompt.is_none(), "the question is gone");
    assert_eq!(h.state().project.as_ref().unwrap().file, prj1);
    assert_eq!(mem_comment(&h), "47k", "Cancel keeps the committed draft");
    assert!(dirty(&h), "the document is still modified");
}

#[test]
fn drop_of_the_open_projects_own_document_dont_save_rereads_from_disk() {
    let (mut h, dir, prj1, _prj2) = harness("owndontsave");
    let child = dir.join(DOC);
    half_type(&mut h, "10k", "47k");
    drop(&mut h, &child);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "dropping the project's own document keeps the same project"
    );
    assert!(
        tab_open(&h),
        "the re-read project opens with its Child.SchDoc tab"
    );
    assert_eq!(
        mem_comment(&h),
        "10k",
        "Don't Save dropped the committed draft (re-read from disk)"
    );
    assert!(!dirty(&h), "the re-read document is not modified");
}

#[test]
fn keyboard_open_route_with_a_half_typed_comment_asks_and_save_switches() {
    let (mut h, dir, prj1, prj2) = harness("keyboard");
    PICK.with(|p| *p.borrow_mut() = Some(prj2.clone()));
    half_type(&mut h, "10k", "47k");
    // tracetium#14-r1-2: Ctrl+O while the Properties field holds the keyboard is left to the field (keyboard_shortcuts:
    // a focused text field keeps its keys) – nothing opens, so nothing can be lost on that route
    h.state_mut().file_picker = Some(pick_prj2);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::O);
    h.run();
    assert_ne!(
        h.state().last_shortcut.as_deref(),
        Some("Ctrl+O"),
        "Ctrl+O typed into a field is not the Open shortcut"
    );
    assert_eq!(h.state().project.as_ref().unwrap().file, prj1);
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.is_focused() && n.value().as_deref() == Some("47k")),
        "the field still has the keyboard and the typed text"
    );
    // the route that does reach the native dialog with the field still focused: File › Open Project… by keyboard /
    // accessibility (no pointer click moves focus) – `pick_pending`, the next frame `browse_open` (stub picks prj2)
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project…").click();
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "the project is not replaced before the answer"
    );
    assert_eq!(mem_comment(&h), "47k", "the typed value is committed first");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj2,
        "Save switches to the picked project"
    );
    assert_eq!(
        comment(&disk(&dir)),
        "47k",
        "Save wrote the committed draft"
    );
}

// ---- Q-308 step 3: a value the open refused is still explained in Messages of the project that opened ----

/// The Messages lines that tell about the refused Location X "12.5m".
fn refusal_lines(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .messages
        .iter()
        .filter(|m| m.contains("Location X") && m.contains("\"12.5m\" refused"))
        .cloned()
        .collect()
}

/// File › Recent Projects › `path` by keyboard / accessibility (no pointer click moves the focus off the field).
fn open_recent(h: &mut Harness<'static, TracetiumApp>, path: &std::path::Path) {
    h.state_mut().recent.push(path.to_path_buf());
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Recent Projects").click();
    h.run();
    h.get_by_label(&path.display().to_string()).click();
    settle(h);
}

#[test]
fn drop_of_another_project_with_a_half_typed_invalid_location_says_why_in_its_messages() {
    let (mut h, _dir, _prj1, prj2) = harness("invalid-says");
    half_type(&mut h, "3000mil", "12.5m");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    let lines = refusal_lines(&h);
    assert_eq!(
        lines.len(),
        1,
        "one line survives the project change: {:?}",
        h.state().messages
    );
    assert!(
        lines[0].contains("R1")
            && lines[0].contains(DOC)
            && lines[0].contains("kept 3000mil")
            && lines[0].ends_with("in the project that was open before this one"),
        "the line names the part, the document, the kept value and that it is about the replaced project: {}",
        lines[0]
    );
}

#[test]
fn recent_project_with_a_half_typed_invalid_location_opens_and_says_why_in_its_messages() {
    let (mut h, dir, _prj1, prj2) = harness("recent-invalid");
    let before = comp(&h).location;
    half_type(&mut h, "3000mil", "12.5m");
    open_recent(&mut h, &prj2);
    h.run();
    assert!(
        h.state().close_prompt.is_none(),
        "nothing changed, nothing to ask"
    );
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    assert_eq!(
        refusal_lines(&h).len(),
        1,
        "one line survives the project change: {:?}",
        h.state().messages
    );
    let sheet = disk(&dir);
    assert_eq!(
        sheet.of_kind(SchKind::Component).next().unwrap().location,
        before,
        "the file keeps the old location"
    );
}

#[test]
fn recent_project_with_a_half_typed_comment_asks_and_save_writes_and_switches() {
    let (mut h, dir, prj1, prj2) = harness("recent-valid");
    half_type(&mut h, "10k", "47k");
    open_recent(&mut h, &prj2);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        h.state().project.as_ref().unwrap().file,
        prj1,
        "the project is not replaced before the answer"
    );
    assert_eq!(mem_comment(&h), "47k", "the typed value is committed first");
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    assert_eq!(
        comment(&disk(&dir)),
        "47k",
        "Save wrote the committed draft"
    );
    assert!(refusal_lines(&h).is_empty(), "nothing was refused");
}

#[test]
fn dirty_document_and_a_refused_location_dont_save_still_says_why_in_the_opened_project() {
    let (mut h, dir, _prj1, prj2) = harness("dirty-refused");
    let on_disk = note_on_disk(&dir);
    edit_child(&mut h);
    half_type(&mut h, "3000mil", "12.5m");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert_eq!(
        refusal_lines(&h).len(),
        1,
        "while the question is open the line is in Messages of the old project: {:?}",
        h.state().messages
    );
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    assert_eq!(
        refusal_lines(&h).len(),
        1,
        "the line survives the question and the project change: {:?}",
        h.state().messages
    );
    assert_eq!(note_on_disk(&dir), on_disk, "Don't Save keeps the file");
}

#[test]
fn dirty_document_and_a_refused_location_cancel_keeps_the_project_and_one_line() {
    let (mut h, _dir, prj1, prj2) = harness("dirty-refused-cancel");
    edit_child(&mut h);
    half_type(&mut h, "3000mil", "12.5m");
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().file, prj1);
    assert!(dirty(&h), "the modified document stays modified");
    assert_eq!(
        refusal_lines(&h).len(),
        1,
        "the line is not repeated: {:?}",
        h.state().messages
    );
    // a later open without a field being typed carries nothing over
    h.state_mut().project.as_mut().unwrap().selection.clear();
    h.run();
    drop(&mut h, &prj2);
    settle(&mut h);
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    assert!(
        refusal_lines(&h).is_empty(),
        "an old refusal does not follow into a project opened later: {:?}",
        h.state().messages
    );
}
