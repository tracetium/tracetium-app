//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 8 (sheet): the part on the cursor during Place › Part turns with
//! Space (CCW) / Shift+Space (CW) and mirrors with X / Y (the status bar always promised it – the keys did nothing);
//! paused by Tab, Properties › Part shows Rotation and Mirrored and edits the part on the cursor; the placed part keeps
//! the orientation / mirror.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Top.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-partkeys-{}-{:?}",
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

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run();
    h.run();
}

fn part_on_cursor(h: &Harness<'static, TracetiumApp>) -> (u8, bool) {
    match h.state().tool.as_ref() {
        Some(Tool::Part(_, clip)) => (clip[0].orientation, clip[0].mirrored),
        t => panic!("part tool expected, got {t:?}"),
    }
}

fn start_res(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Part…  P, P").click();
    h.run();
    h.get_by_label("RES").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::Part(..))));
}

#[test]
fn space_and_x_turn_and_mirror_the_part_on_the_cursor() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let a = view.to_screen(Point::new(mil(6000.0), mil(2000.0)));
    start_res(&mut h);
    h.hover_at(a);
    h.run();
    assert_eq!(part_on_cursor(&h), (0, false));
    key(&mut h, egui::Key::Space);
    assert_eq!(part_on_cursor(&h).0, 1, "Space turns 90° CCW");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    assert_eq!(part_on_cursor(&h).0, 0, "Shift+Space turns back (CW)");
    key(&mut h, egui::Key::Space);
    key(&mut h, egui::Key::X);
    assert_eq!(part_on_cursor(&h), (1, true), "X mirrors");
    let n0 = sheet(&h).of_kind(SchKind::Component).count();
    click(&mut h, a);
    let comps: Vec<_> = sheet(&h).of_kind(SchKind::Component).cloned().collect();
    assert_eq!(comps.len(), n0 + 1);
    let placed = comps.last().unwrap();
    assert_eq!((placed.orientation, placed.mirrored), (1, true));
    key(&mut h, egui::Key::Escape);
}

#[test]
fn paused_properties_set_rotation_and_mirrored() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let a = view.to_screen(Point::new(mil(6000.0), mil(2000.0)));
    start_res(&mut h);
    h.hover_at(a);
    h.run();
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h.query_by_label("Rotation").is_some());
    pick(&mut h, "0", "180");
    assert_eq!(part_on_cursor(&h).0, 2);
    h.get_by_label("Mirrored").click();
    h.run();
    assert_eq!(part_on_cursor(&h), (2, true));
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    let n0 = sheet(&h).of_kind(SchKind::Component).count();
    click(&mut h, a);
    let comps: Vec<_> = sheet(&h).of_kind(SchKind::Component).cloned().collect();
    assert_eq!(comps.len(), n0 + 1);
    let placed = comps.last().unwrap();
    assert_eq!((placed.orientation, placed.mirrored), (2, true));
    key(&mut h, egui::Key::Escape);
}
