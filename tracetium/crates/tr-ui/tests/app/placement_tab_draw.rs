//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 7 (sheet): Tab during Place › Drawing Tools › Line / Polygon /
//! Rectangle / Ellipse / Arc and Place › Bus Entry pauses the placement – Properties shows (Border) Width, Fill for
//! closed shapes, Rotation for the bus entry; a click adds no vertex / fixes no corner / places nothing while paused;
//! Resume placement or Tab continues and the next object carries the edited values.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetab-draw-{}-{:?}",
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

fn objs(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> Vec<tr_model::sch::SchObject> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == kind && !o.deleted)
        .cloned()
        .collect()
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

fn draw_keys(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    key(h, egui::Key::P);
    key(h, egui::Key::D);
    key(h, k);
}

#[test]
fn tab_pauses_rectangle_line_and_arc_with_width_and_fill() {
    let mut h = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let paused = "PLACEMENT · PAUSED (Tab resumes)";
    // rectangle: P, D, R, Tab, Border Width Large, Fill off, a click fixes no corner, Resume, two clicks
    let r0 = objs(&h, SchKind::Rectangle).len();
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    draw_keys(&mut h, egui::Key::R);
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h.query_by_label(paused).is_some());
    assert!(h.query_by_label("Border Width").is_some());
    click(&mut h, at(1500.0, 1500.0));
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::SchRect(None))));
    pick(&mut h, "Smallest", "Large");
    h.get_by_label("Filled").click();
    h.run();
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at(1500.0, 1500.0));
    click(&mut h, at(1900.0, 1200.0));
    key(&mut h, egui::Key::Escape);
    let r = objs(&h, SchKind::Rectangle);
    assert_eq!(r.len(), r0 + 1);
    let last = r.last().unwrap();
    assert_eq!((last.line_width, last.solid), (3, false));
    // line: P, D, L, start click, Tab, Width Medium, a click adds no vertex, Tab, click, Esc
    let l0 = objs(&h, SchKind::Polyline).len();
    h.hover_at(at(1500.0, 2500.0));
    h.run();
    draw_keys(&mut h, egui::Key::L);
    click(&mut h, at(1500.0, 2500.0));
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Width").is_some());
    click(&mut h, at(1500.0, 2900.0));
    match h.state().tool.as_ref() {
        Some(tr_ui::Tool::SchLine(pts, _)) => {
            assert_eq!(pts.len(), 1, "paused click added a vertex")
        }
        t => panic!("line tool expected, got {t:?}"),
    }
    pick(&mut h, "Small", "Medium");
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    click(&mut h, at(1900.0, 2500.0));
    key(&mut h, egui::Key::Escape);
    let l = objs(&h, SchKind::Polyline);
    assert_eq!(l.len(), l0 + 1);
    assert_eq!(l.last().unwrap().line_width, 2);
    key(&mut h, egui::Key::Escape);
    // arc: P, D, A, Tab, Width Large, Tab, centre, radius, start, end
    let a0 = objs(&h, SchKind::Arc).len();
    h.hover_at(at(2500.0, 2500.0));
    h.run();
    draw_keys(&mut h, egui::Key::A);
    key(&mut h, egui::Key::Tab);
    pick(&mut h, "Small", "Large");
    key(&mut h, egui::Key::Tab);
    click(&mut h, at(2500.0, 2500.0));
    click(&mut h, at(2800.0, 2500.0));
    click(&mut h, at(2800.0, 2500.0));
    click(&mut h, at(2500.0, 2800.0));
    key(&mut h, egui::Key::Escape);
    let a = objs(&h, SchKind::Arc);
    assert_eq!(a.len(), a0 + 1, "arc placed");
    assert_eq!(a.last().unwrap().line_width, 3);
    assert!(!h.state().placement_paused);
}

#[test]
fn tab_pauses_bus_entry_with_rotation() {
    let mut h = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let b0 = objs(&h, SchKind::BusEntry).len();
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::U);
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::BusEntry(0))));
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Bus Entry").is_some());
    click(&mut h, at(1500.0, 1500.0));
    assert_eq!(
        objs(&h, SchKind::BusEntry).len(),
        b0,
        "paused click placed an entry"
    );
    pick(&mut h, "0", "90");
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::BusEntry(1))));
    key(&mut h, egui::Key::Tab);
    click(&mut h, at(1500.0, 1500.0));
    assert_eq!(objs(&h, SchKind::BusEntry).len(), b0 + 1);
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
}
