//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 4 (sheet Place › Part): Tab while a library part floats on the
//! cursor pauses the placement – Properties shows the part (Design Item, Designator, Comment) and a click places
//! nothing; the designator typed there is used for the next part and counts up per placement (R7, R8); Resume placement
//! (or Tab again) continues; Esc leaves; the saved sheet holds both parts with their designators.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Top.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetabp-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    tr_io_refeda::sample::write_sample_schlib(&prj.parent().unwrap().join("Sample.SchLib"))
        .unwrap();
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

fn sheet(h: &Harness<'static, TracetiumApp>) -> tr_model::sch::Sheet {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .clone()
}

fn designators(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    sheet(h)
        .of_kind(SchKind::Designator)
        .map(|o| o.text.clone())
        .collect()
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

#[test]
fn tab_pauses_part_placement_and_the_typed_designator_counts_up() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let a = view.to_screen(Point::new(mil(6000.0), mil(2000.0)));
    let b = view.to_screen(Point::new(mil(8000.0), mil(2000.0)));
    let n0 = sheet(&h).of_kind(SchKind::Component).count();
    let d0 = designators(&h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Part…  P, P").click();
    h.run();
    h.get_by_label("RES").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::Part(..))));
    h.hover_at(a);
    h.run();
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    // RES has no Comment in the library: it gets one with the part's name (measured)
    assert!(h
        .query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some("RES")));
    // a click while paused places nothing
    click(&mut h, a);
    assert_eq!(sheet(&h).of_kind(SchKind::Component).count(), n0);
    assert!(
        matches!(h.state().tool, Some(Tool::Part(..))),
        "the tool stays"
    );
    retype(&mut h, "R?", "R7");
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, a);
    click(&mut h, b);
    assert_eq!(sheet(&h).of_kind(SchKind::Component).count(), n0 + 2);
    let new: Vec<String> = designators(&h)
        .into_iter()
        .filter(|d| !d0.contains(d))
        .collect();
    assert_eq!(new, vec!["R7".to_string(), "R8".to_string()]);
    // Tab pauses again and shows the next designator; Tab resumes
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some("R9")));
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
}
