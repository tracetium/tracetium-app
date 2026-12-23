//! UX baseline gap 5 (RUNBOOK §4g "F2 or double-click edits text IN PLACE … labels, designators"): power port, port,
//! designator and parameter (comment) texts are edited in place – F2 on the selected object, the text starts
//! highlighted, typing replaces it, Enter accepts (one undo step), Esc discards; saved. Synthetic sample.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-inplace-labels-{}", std::process::id()));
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
    (h, prj)
}

fn editor<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_edit::SheetEditor {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
}

fn find(h: &Harness<'static, TracetiumApp>, k: SchKind) -> tr_model::sch::SchObject {
    editor(h).sheet.of_kind(k).next().unwrap().clone()
}

/// Select `k`'s first object, hover it, F2, type `text`, then Enter (accept) or Esc (discard).
fn edit(h: &mut Harness<'static, TracetiumApp>, k: SchKind, text: &str, accept: bool) {
    let o = find(h, k);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![o.id]);
    h.run();
    let at = h.state().project.as_ref().unwrap().views[DOC].to_screen(o.location);
    h.hover_at(at);
    h.run();
    h.key_press(egui::Key::F2);
    h.run();
    h.run();
    let field = h
        .query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap_or_else(|| panic!("{k:?}: in-place editor focused"));
    field.type_text(text);
    h.run();
    assert!(h.state().tool.is_none(), "keys went to the editor only");
    h.key_press(if accept {
        egui::Key::Enter
    } else {
        egui::Key::Escape
    });
    h.run();
    h.run();
}

#[test]
fn labels_designators_and_parameters_edit_in_place() {
    let (mut h, prj) = harness();
    let d0 = editor(&h).undo_depth();
    edit(&mut h, SchKind::PowerPort, "+5V", true);
    assert_eq!(find(&h, SchKind::PowerPort).text, "+5V");
    assert_eq!(editor(&h).undo_depth(), d0 + 1, "one undo step");
    edit(&mut h, SchKind::Port, "SIG_OUT", true);
    assert_eq!(find(&h, SchKind::Port).name, "SIG_OUT");
    edit(&mut h, SchKind::Designator, "R7", true);
    assert_eq!(find(&h, SchKind::Designator).text, "R7");
    edit(&mut h, SchKind::Parameter, "4k7", true);
    assert_eq!(find(&h, SchKind::Parameter).text, "4k7");
    // Esc discards
    edit(&mut h, SchKind::Designator, "R99", false);
    assert_eq!(find(&h, SchKind::Designator).text, "R7");
    assert_eq!(editor(&h).undo_depth(), d0 + 4);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        find(&h, SchKind::Parameter).text,
        "10k",
        "Ctrl+Z undoes the comment edit"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    assert_eq!(back.of_kind(SchKind::PowerPort).next().unwrap().text, "+5V");
    assert_eq!(back.of_kind(SchKind::Port).next().unwrap().name, "SIG_OUT");
    assert_eq!(back.of_kind(SchKind::Designator).next().unwrap().text, "R7");
    assert_eq!(back.of_kind(SchKind::Parameter).next().unwrap().text, "4k7");
}
