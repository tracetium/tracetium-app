//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 1 (board Place › String): Tab during the placement pauses it –
//! Properties shows the string being placed (Text, Text Height, Stroke Width, Rotation, Mirrored, editable) and a canvas
//! click places nothing; Resume placement (or Tab again) continues and the next strings use the edited values; the
//! canvas keeps its placement keys (Space) after the pause; Esc leaves; the saved file holds the edited string.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetab-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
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
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn free_strings(b: &tr_model::Board) -> Vec<tr_model::Text> {
    b.texts()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect()
}

fn string_rot(h: &Harness<'static, TracetiumApp>) -> Option<f64> {
    match h.state().tool {
        Some(Tool::BoardString(r, _, _)) => Some(r),
        _ => None,
    }
}

#[test]
fn tab_pauses_string_placement_and_properties_set_the_next_strings() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mil(300.0), mil(300.0)));
    let at2 = view.to_screen(Point::new(mil(300.0), mil(900.0)));
    let n0 = free_strings(&board(&h)).len();
    h.hover_at(at);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    assert_eq!(string_rot(&h), Some(0.0));
    // Tab: paused, Properties shows the string being placed
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    // a click while paused places nothing
    click(&mut h, at);
    assert_eq!(free_strings(&board(&h)).len(), n0);
    assert!(string_rot(&h).is_some(), "the tool stays");
    // edit the placement values
    retype(&mut h, "String", "REV-C");
    retype(&mut h, &mm_text(mil(60.0)), "2mm");
    retype(&mut h, &mm_text(mil(10.0)), "0.3mm");
    retype(&mut h, "0", "90");
    assert_eq!(h.state().string_defaults.text, "REV-C");
    assert_eq!(string_rot(&h), Some(90.0));
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, at);
    let s = free_strings(&board(&h));
    assert_eq!(s.len(), n0 + 1);
    let t = s.iter().find(|t| t.text == "REV-C").expect("placed REV-C");
    assert!(
        (t.height - mm(2.0)).abs() <= mil(0.001),
        "height {}",
        t.height
    );
    assert!(
        (t.stroke_width - mm(0.3)).abs() <= mil(0.001),
        "width {}",
        t.stroke_width
    );
    assert_eq!(t.rotation, 90.0);
    // Tab pauses, Tab resumes; the canvas keeps its keys (Space rotates the floating string)
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    h.hover_at(at2);
    h.run();
    key(&mut h, egui::Key::Space);
    assert_eq!(string_rot(&h), Some(180.0));
    click(&mut h, at2);
    assert_eq!(
        free_strings(&board(&h))
            .iter()
            .filter(|t| t.text == "REV-C")
            .count(),
        2
    );
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    assert!(!h.state().placement_paused);
    // save writes the edited strings
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
}
