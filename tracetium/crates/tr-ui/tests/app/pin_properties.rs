//! Owner click-test #4 item 2 in the library editor: a pin's Properties – Designator, Name, Electrical Type, Pin Length
//! (units, 10 mil grid), Show Name – each one undo step; File › Save (SchLib writer) and the library reads back with
//! the new values. Synthetic sample library.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{PinElectrical, SchKind};
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Sample.SchLib|RES";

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
fn pin_properties_edit_save_and_read_back() {
    let dir = std::env::temp_dir().join(format!("tr-ui-pinprops-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let sheet = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet
            .clone()
    };
    let pin = sheet(&h)
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Pin && o.text == "1")
        .expect("pin 1")
        .clone();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![pin.id]);
    h.run();
    h.get_by_label("Pin");
    let depth = |h: &mut Harness<'static, TracetiumApp>| {
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .sheets
            .get_mut(DOC)
            .unwrap()
            .as_mut()
            .unwrap()
            .undo_depth()
    };
    let d0 = depth(&mut h);
    retype(&mut h, "1", "A1");
    retype(&mut h, &pin.name, "IN+");
    let len_txt = format!(
        "{}mil",
        tr_model::units::to_mil(pin.pin_length).round() as i64
    );
    retype(&mut h, &len_txt, "7.62mm");
    // Electrical Type combo → Input
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("Passive"))
        .expect("Electrical Type shows Passive")
        .click();
    h.run();
    h.get_by_label("Input").click();
    h.run();
    h.run();
    h.get_by_label("Show Name").click();
    h.run();
    assert_eq!(depth(&mut h), d0 + 5, "one undo step per field");
    let p1 = sheet(&h).get(pin.id).unwrap().clone();
    assert_eq!((p1.text.as_str(), p1.name.as_str()), ("A1", "IN+"));
    assert_eq!(p1.pin_length, mil(300.0), "7.62 mm = 300 mil");
    assert_eq!(p1.electrical, Some(PinElectrical::Input));
    assert_eq!(p1.show_name, !pin.show_name);
    // File › Save → the library reads back with the new pin
    let msg = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_lib_component(DOC)
        .unwrap();
    let lib = tr_io_refeda::schlib::read_schlib(&dir.join("Sample.SchLib")).unwrap();
    let back = lib[0]
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Pin && o.text == "A1")
        .unwrap_or_else(|| panic!("{msg}: pin A1 saved"));
    assert_eq!(back.name, "IN+");
    assert_eq!(back.pin_length, mil(300.0));
    assert_eq!(back.electrical, Some(PinElectrical::Input));
    assert_eq!(back.show_name, !pin.show_name);
    let _ = std::fs::remove_dir_all(&dir);
}
