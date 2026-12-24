//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 2 (sheet): Tab during Place › Net Label / Power Port / Text String
//! pauses the placement – Properties shows the object being placed with its name / text (editable), a click places
//! nothing; Resume placement or Tab continues; a typed net name ending in a number counts up per placement (D0, D1).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetab-sch-{}-{:?}",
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

fn texts(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> Vec<String> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == kind && !o.deleted)
        .map(|o| o.text.clone())
        .collect()
}

#[test]
fn tab_pauses_sheet_placements_and_names_count_up() {
    let mut h = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let paused = "PLACEMENT · PAUSED (Tab resumes)";
    // net label: P, N, Tab, a click places nothing, Net Name D0, Resume, two clicks = D0, D1
    let nl0 = texts(&h, SchKind::NetLabel).len();
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::N);
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h.query_by_label(paused).is_some());
    assert!(h.query_by_label("Net Name").is_some());
    click(&mut h, at(1500.0, 1500.0));
    assert_eq!(texts(&h, SchKind::NetLabel).len(), nl0);
    retype(&mut h, "NetLabel1", "D0");
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, at(1500.0, 1500.0));
    click(&mut h, at(1500.0, 1700.0));
    let nl = texts(&h, SchKind::NetLabel);
    assert!(
        nl.contains(&"D0".to_string()) && nl.contains(&"D1".to_string()),
        "{nl:?}"
    );
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    // power port: P, O, Tab, Name 3V3, Tab resumes, click
    h.hover_at(at(2000.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::O);
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Power Port").is_some());
    retype(&mut h, "VCC", "3V3");
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    click(&mut h, at(2000.0, 1500.0));
    assert!(texts(&h, SchKind::PowerPort).contains(&"3V3".to_string()));
    key(&mut h, egui::Key::Escape);
    // text string: P, T, Tab, Text Hello, Resume, click
    h.hover_at(at(2500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::T);
    key(&mut h, egui::Key::Tab);
    retype(&mut h, "Text", "Hello");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at(2500.0, 1500.0));
    assert!(texts(&h, SchKind::Label).contains(&"Hello".to_string()));
    key(&mut h, egui::Key::Escape);
    assert!(!h.state().placement_paused);
}

/// Q-338: a negated name typed in the pause counts up on its last number, is drawn with a bar per negated run, keeps
/// its backslashes in the model, in the in-place editor and in the file, and undoes placement by placement.
#[test]
fn a_negated_net_name_counts_up_and_keeps_its_backslashes() {
    let mut h = harness();
    let path = {
        let p = h.state().project.as_ref().unwrap();
        p.dir.join(DOC)
    };
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let names = |h: &Harness<'static, TracetiumApp>| {
        let mut t = texts(h, SchKind::NetLabel);
        t.retain(|t| t.contains('\\'));
        t
    };
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::N);
    key(&mut h, egui::Key::Tab);
    retype(&mut h, "NetLabel1", r"D\8");
    key(&mut h, egui::Key::Tab);
    click(&mut h, at(1500.0, 1500.0));
    click(&mut h, at(1500.0, 1700.0));
    key(&mut h, egui::Key::Escape);
    assert_eq!(names(&h), [r"D\8", r"D\9"]);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(names(&h), [r"D\8"]);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(names(&h), [r"D\8", r"D\9"]);
    // F2 shows the stored name; the edited one is stored as typed
    click(&mut h, at(1520.0, 1530.0));
    key(&mut h, egui::Key::F2);
    h.run();
    let field = h
        .query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("in-place editor focused");
    assert_eq!(field.value().as_deref(), Some(r"D\8"));
    field.type_text(r"N\R\S\T\");
    h.run();
    key(&mut h, egui::Key::Enter);
    h.run();
    assert_eq!(names(&h), [r"N\R\S\T\", r"D\9"]);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let mut saved: Vec<_> = back
        .of_kind(SchKind::NetLabel)
        .map(|o| o.text.clone())
        .filter(|t| t.contains('\\'))
        .collect();
    saved.sort();
    assert_eq!(saved, [r"D\9", r"N\R\S\T\"]);
}
