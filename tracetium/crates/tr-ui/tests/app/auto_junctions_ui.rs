//! QUEUE Q-018 (P-schematic-0061, P-schematic-0057) through real events on `TracetiumApp::ui`: with Tools › Schematic
//! Preferences › Break Wires At Autojunctions on, two wires placed onto the middle of the SIG wire of Top.SchDoc get
//! auto-junctions and cut it; selecting the first stub and pressing Delete removes its junction and joins the two
//! halves again.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-autojunc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    view.to_screen(Point::new(mil(x), mil(y)))
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64, button: egui::PointerButton) {
    let p = at(h, x, y);
    h.hover_at(p);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button,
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

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// (wires sorted, auto-junction points, manual junction count)
fn state(h: &Harness<'static, TracetiumApp>) -> (Vec<Vec<Point>>, Vec<Point>) {
    let s = &h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet;
    let mut w: Vec<Vec<Point>> = s
        .live()
        .filter(|o| o.kind == SchKind::Wire)
        .map(|o| o.points.clone())
        .collect();
    w.sort();
    let j = s
        .live()
        .filter(|o| o.kind == SchKind::Junction && !tr_edit::junctions::is_manual(o))
        .map(|o| o.location)
        .collect();
    (w, j)
}

#[test]
fn tools_menu_break_wires_t_joints_and_junction_aware_delete() {
    use egui::{Key, PointerButton};
    let mut h = harness();
    // Tools › Schematic Preferences › Break Wires At Autojunctions
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Schematic Preferences ⏵").click();
    h.run();
    h.get_by_label("Break Wires At Autojunctions").click();
    h.run();
    assert!(h.state().sheet_defaults.break_wires, "option ticked");
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    let c = at(&h, 6000.0, 6000.0);
    h.hover_at(c);
    h.run();
    key(&mut h, Key::P);
    key(&mut h, Key::W);
    // stub A onto the SIG wire (3000..5000 at y 4500), then stub B
    for x in [3500.0, 4500.0] {
        click(&mut h, x, 4500.0, PointerButton::Primary);
        click(&mut h, x, 3500.0, PointerButton::Primary);
        click(&mut h, x, 3500.0, PointerButton::Secondary);
    }
    key(&mut h, Key::Escape);
    let (w, j) = state(&h);
    assert_eq!(
        j,
        vec![p(3500.0, 4500.0), p(4500.0, 4500.0)],
        "two auto-junctions"
    );
    assert!(
        w.contains(&vec![p(3000.0, 4500.0), p(3500.0, 4500.0)]),
        "cut: {w:?}"
    );
    assert!(
        w.contains(&vec![p(3500.0, 4500.0), p(4500.0, 4500.0)]),
        "cut: {w:?}"
    );
    assert!(
        w.contains(&vec![p(4500.0, 4500.0), p(5000.0, 4500.0)]),
        "cut: {w:?}"
    );
    // select stub A, Delete: its junction goes and the halves on both sides of it join
    click(&mut h, 3500.0, 4000.0, PointerButton::Primary);
    key(&mut h, Key::Delete);
    let (w, j) = state(&h);
    assert_eq!(j, vec![p(4500.0, 4500.0)], "junction of stub A removed");
    assert!(
        w.contains(&vec![p(3000.0, 4500.0), p(4500.0, 4500.0)]),
        "merged: {w:?}"
    );
    assert!(
        !w.iter().any(|x| x.contains(&p(3500.0, 3500.0))),
        "stub A gone: {w:?}"
    );
}
