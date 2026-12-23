//! UX baseline gap 6 (RUNBOOK §4g "EVERY property shown in the Properties panel is editable"): a text string /
//! designator / parameter shows Font, Rotation and Justification in Properties; each change is one undo step and is
//! saved (records Orientation / Justification / FontID). Synthetic sample.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

#[test]
fn designator_rotation_justification_and_font_in_properties() {
    let dir = std::env::temp_dir().join(format!("tr-ui-tsprops-{}", std::process::id()));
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
    let des = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::Designator)
            .next()
            .unwrap()
            .clone()
    };
    let depth = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .undo_depth()
    };
    let d = des(&h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![d.id]);
    h.run();
    let d0 = depth(&h);
    // Rotation 90
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("0 Degrees"))
        .expect("Rotation combo showing 0 Degrees")
        .click();
    h.run();
    h.get_all_by_label("90 Degrees").last().unwrap().click();
    h.run();
    h.run();
    assert_eq!(des(&h).orientation, 1);
    assert_eq!(depth(&h), d0 + 1, "one undo step");
    // Justification: top right (code 8)
    h.get_by_label("TR").click();
    h.run();
    assert_eq!(des(&h).justification, 8);
    // Font: Bold
    h.get_by_label("Bold").click();
    h.run();
    let f = des(&h).font_id;
    let bold = h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .font(f)
        .unwrap()
        .bold;
    assert!(bold, "font table entry with bold");
    assert_eq!(depth(&h), d0 + 3);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .is_dirty(),
        "Ctrl+S with the pointer over Properties saved the sheet"
    );
    let back = tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    let b = back.of_kind(SchKind::Designator).next().unwrap();
    assert_eq!((b.orientation, b.justification), (1, 8));
    assert!(back.font(b.font_id).unwrap().bold);
}
