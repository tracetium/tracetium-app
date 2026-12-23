//! QUEUE Q-308: a value typed into a Properties field that the field cannot take (Location X "12.5m": unknown unit)
//! used to vanish without a word when it was committed by Ctrl+S, Enter or Tab. Now the old value stays, the field
//! says why under it (and on hover) and Messages gets one line naming the field, the part and the document. A valid
//! value clears the note; so does showing another object. Synthetic sample (R1 on Child.SchDoc at X 3000mil).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-refused-{tag}-{}", std::process::id()));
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
    let c = comp(&h).id;
    select(&mut h, c);
    h
}

fn select(h: &mut Harness<'static, TracetiumApp>, id: SchId) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![id]);
    h.run();
    h.run();
}

fn comp(h: &Harness<'static, TracetiumApp>) -> SchObject {
    sheet_obj(h, SchKind::Component)
}

fn sheet_obj(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> SchObject {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(kind)
        .next()
        .unwrap()
        .clone()
}

/// Replace the text of the field showing `old` by `new` and leave the field focused (no Enter, no Tab).
pub(super) fn half_type(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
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
}

pub(super) fn settle(h: &mut Harness<'static, TracetiumApp>) {
    for _ in 0..4 {
        h.run();
    }
}

pub(super) fn refusal_lines(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .messages
        .iter()
        .filter(|l| l.contains("refused"))
        .cloned()
        .collect()
}

/// The note under the field (the exact text – a Messages row holds it after the field, part and document).
const NOTE: &str = "\"12.5m\" refused – unknown unit \"m\" – use mm, mil, in or um; kept 3000mil";

fn note_shown(h: &Harness<'static, TracetiumApp>) -> bool {
    h.query_all(by().label(NOTE)).next().is_some()
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

/// The common check after a refused "12.5m" in Location X: old value kept, nothing modified, the note under the
/// field and exactly one Messages line that names field, part, document, the typed text, why and the kept value.
fn assert_refused(h: &Harness<'static, TracetiumApp>) {
    assert_eq!(comp(h).location.x, mil(3000.0), "the old location stays");
    assert!(!dirty(h), "nothing changed, nothing to save");
    assert!(note_shown(h), "the field says why under it");
    let lines = refusal_lines(h);
    assert_eq!(lines.len(), 1, "one Messages line: {lines:?}");
    let l = &lines[0];
    for part in [
        "[Warning] Location X of R1 (Child.SchDoc)",
        "\"12.5m\" refused",
        "unknown unit \"m\"",
        "kept 3000mil",
    ] {
        assert!(l.contains(part), "{part:?} in {l:?}");
    }
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some("3000mil")),
        "the field shows the kept value again"
    );
}

#[test]
fn ctrl_s_with_a_half_typed_unknown_unit_says_why_in_the_field_and_in_messages() {
    let mut h = harness("ctrls");
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    settle(&mut h);
    assert_refused(&h);
    // more frames do not repeat the line
    settle(&mut h);
    assert_eq!(refusal_lines(&h).len(), 1);
}

#[test]
fn enter_with_an_unknown_unit_says_why_in_the_field_and_in_messages() {
    let mut h = harness("enter");
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_refused(&h);
}

#[test]
fn tab_with_an_unknown_unit_says_why_in_the_field_and_in_messages() {
    let mut h = harness("tab");
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press(egui::Key::Tab);
    settle(&mut h);
    assert_refused(&h);
}

#[test]
fn a_negative_location_is_applied_without_a_note() {
    let mut h = harness("neg");
    half_type(&mut h, "3000mil", "-100mil");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(comp(&h).location.x, mil(-100.0));
    assert!(refusal_lines(&h).is_empty());
}

#[test]
fn a_valid_value_after_a_refusal_clears_the_note_and_applies() {
    let mut h = harness("valid");
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert!(note_shown(&h));
    half_type(&mut h, "3000mil", "12.5mm");
    assert!(!note_shown(&h), "typing again clears the note");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert!(!note_shown(&h));
    assert_eq!(comp(&h).location.x, tr_model::units::mm(12.5));
    assert_eq!(refusal_lines(&h).len(), 1, "no new Messages line");
}

#[test]
fn selecting_another_object_and_back_drops_the_note() {
    let mut h = harness("reselect");
    half_type(&mut h, "3000mil", "12.5m");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert!(note_shown(&h));
    let other = sheet_obj(&h, SchKind::TextFrame).id;
    let part = comp(&h).id;
    select(&mut h, other);
    select(&mut h, part);
    assert!(!note_shown(&h), "the note belongs to the earlier selection");
    assert_eq!(refusal_lines(&h).len(), 1, "the Messages line stays");
}
