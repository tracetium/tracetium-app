//! Q-342 step 1: library Place › Pin – Tab pauses into Properties with separate Designator / Name increments
//! (negative counts down), X mirrors the floating pin, Alt holds the axis from where it went down, each pin is one
//! undo step and the status bar shows the orientation. Synthetic sample library (Sample.SchLib, component RES).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Sample.SchLib|RES";

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, nth: usize, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .filter(|n| n.value().as_deref() == Some(old))
        .nth(nth)
        .unwrap_or_else(|| panic!("field {nth} showing {old:?}"))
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

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, mods: egui::Modifiers) {
    h.run_steps(100); // no double click
    h.event(egui::Event::PointerMoved(pos));
    h.event(egui::Event::ModifiersChanged(mods));
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: mods,
        });
        h.event(egui::Event::ModifiersChanged(mods));
    }
    h.run();
}

fn placed(h: &Harness<'static, TracetiumApp>) -> Vec<SchObject> {
    let ed = h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap();
    ed.sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.kind == SchKind::Pin)
        .filter(|o| !["1", "2"].contains(&o.props.get("Designator").unwrap_or("")))
        .cloned()
        .collect()
}

#[test]
fn pins_step_designator_and_name_separately_mirror_and_keep_the_alt_axis() {
    let dir = std::env::temp_dir().join(format!("tr-ui-pinplace-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(300.0, -200.0));
    h.run();
    for k in [egui::Key::P, egui::Key::P] {
        h.key_press(k);
        h.run();
    }
    assert_eq!(h.state().tool, Some(Tool::Pin(0)));
    // Tab: paused, Properties shows the next pin with both increments
    h.key_press(egui::Key::Tab);
    h.run();
    h.get_by_label("PLACEMENT · PAUSED (Tab resumes)");
    h.get_by_label("Designator Increment");
    h.get_by_label("Name Increment");
    retype(&mut h, "1", 0, "2"); // Designator Increment
    retype(&mut h, "3", 1, "D7"); // Name (the Designator shows 3 too)
    retype(&mut h, "1", 0, "-1"); // Name Increment
    let d = &h.state().sheet_defaults;
    assert_eq!((d.pin_des_step, d.pin_name_step), (2, -1));
    assert_eq!(
        d.pin_designator, None,
        "the automatic designator is not stored"
    );
    h.get_by_label("Resume placement").click();
    h.run();
    // X mirrors the floating pin (0 -> 180°), the status bar says so
    h.hover_at(at(300.0, -200.0));
    h.run();
    h.key_press(egui::Key::X);
    h.run();
    assert_eq!(h.state().tool, Some(Tool::Pin(2)));
    h.get_by_label_contains("Pin  180°");
    // Alt down at (300, -200), pointer mostly right, then up and right: the pin stays on y = -200
    let alt = egui::Modifiers::ALT;
    for p in [at(300.0, -200.0), at(500.0, -220.0)] {
        h.event(egui::Event::PointerMoved(p));
        h.event(egui::Event::ModifiersChanged(alt));
        h.run();
    }
    click(&mut h, at(600.0, -500.0), alt);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    let p = placed(&h);
    assert_eq!(p.len(), 1, "one pin placed");
    assert_eq!(
        p[0].location,
        Point::new(mil(600.0), mil(-200.0)),
        "Alt kept the axis"
    );
    click(&mut h, at(600.0, -500.0), egui::Modifiers::NONE);
    click(&mut h, at(600.0, -350.0), egui::Modifiers::NONE);
    let p = placed(&h);
    let got: Vec<(&str, &str, u8)> = p
        .iter()
        .map(|o| {
            (
                o.props.get("Designator").unwrap(),
                o.props.get("Name").unwrap(),
                o.orientation,
            )
        })
        .collect();
    assert_eq!(got, [("3", "D7", 2), ("5", "D6", 2), ("7", "D5", 2)]);
    // each pin is one undo step
    h.key_press(egui::Key::Escape);
    h.run();
    for left in [2, 1, 0] {
        h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
        h.run();
        assert_eq!(placed(&h).len(), left);
    }
}

#[test]
fn a_selected_pin_turns_through_its_rotation_row_in_one_undo_step() {
    let dir = std::env::temp_dir().join(format!("tr-ui-pinrot-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pin_a = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::Pin && o.name == "A")
            .map(|o| (o.orientation & 3, o.location))
            .expect("pin A")
    };
    let (o0, at0) = pin_a(&h);
    assert_eq!(o0, 2, "the sample's pin A points left");
    click(
        &mut h,
        view.to_screen(Point::new(mil(-150.0), mil(0.0))),
        egui::Modifiers::NONE,
    );
    h.get_by_label("Rotation");
    let combo = |h: &Harness<'static, TracetiumApp>, v: &str| {
        h.query_all(by().role(Role::ComboBox))
            .any(|n| n.value().as_deref() == Some(v))
    };
    assert!(
        combo(&h, "180 Degrees"),
        "the Rotation row shows 180 Degrees"
    );
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("180 Degrees"))
        .unwrap()
        .click();
    h.run();
    h.get_by_label("90 Degrees").click();
    h.run();
    h.run();
    assert_eq!(pin_a(&h), (1, at0), "turned about its location");
    assert!(combo(&h, "90 Degrees"), "the row shows the new rotation");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(pin_a(&h).0, 2, "one undo step");
}
