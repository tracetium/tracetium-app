//! QUEUE Q-017 (P-schematic-0054): Place › Wire modes driven through real key / pointer events on `TracetiumApp::ui` –
//! Ctrl+W starts the wire tool, Shift+Space cycles 90 / 45 / Any Angle / Auto Wire (status bar names the mode),
//! Space switches Start / End, Backspace drops the whole last segment, Auto Wire goes round the sheet symbol.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-wiremodes-{tag}-{}", std::process::id()));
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

fn click(h: &mut Harness<'static, TracetiumApp>, p: egui::Pos2, button: egui::PointerButton) {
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

fn key(h: &mut Harness<'static, TracetiumApp>, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

fn last_wire(h: &Harness<'static, TracetiumApp>) -> Vec<Point> {
    h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::Wire)
        .last()
        .unwrap()
        .points
        .clone()
}

/// A label containing this text exists (Role::Label keeps its text in the value – `By::label_contains` reads it).
fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label_contains(t))
        .next()
        .is_some()
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn ctrl_w_shift_space_45_degree_end_and_backspace_segment() {
    use egui::{Key, Modifiers, PointerButton};
    let mut h = harness("45");
    let c = at(&h, 6000.0, 6000.0);
    h.hover_at(c);
    h.run();
    key(&mut h, Modifiers::CTRL, Key::W);
    assert!(
        matches!(h.state().tool, Some(tr_ui::Tool::Wire(_))),
        "Ctrl+W = Place › Wire"
    );
    assert!(has_text(&h, "90 Degree Start · Wire"), "status: 90 Start");
    key(&mut h, Modifiers::SHIFT, Key::Space);
    assert!(has_text(&h, "45 Degree Start · Wire"), "status: 45 Start");
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(has_text(&h, "45 Degree End · Wire"), "status: 45 End");
    let pa = at(&h, 6000.0, 6000.0);
    click(&mut h, pa, PointerButton::Primary);
    // 45 End: diagonal 200 × 200 first, then 300 horizontal
    let pb = at(&h, 6500.0, 6200.0);
    let pk = at(&h, 6200.0, 6200.0);
    click(&mut h, pk, PointerButton::Primary);
    click(&mut h, pb, PointerButton::Primary);
    // one more click (adds the first of the two shown segments), then Backspace drops it
    let pc = at(&h, 7000.0, 7000.0);
    click(&mut h, pc, PointerButton::Primary);
    key(&mut h, Modifiers::NONE, Key::Backspace);
    click(&mut h, pb, PointerButton::Secondary);
    assert_eq!(
        last_wire(&h),
        vec![p(6000.0, 6000.0), p(6200.0, 6200.0), p(6500.0, 6200.0)],
        "45 Degree End wire, the last segment undone"
    );
    // the mode is kept for the next wire
    assert_eq!(
        h.state().sheet_defaults.wire_mode,
        tr_edit::wiring::WireMode::Diag45
    );
}

#[test]
fn any_angle_and_auto_wire_round_the_sheet_symbol() {
    use egui::{Key, Modifiers, PointerButton};
    let mut h = harness("auto");
    let c = at(&h, 6000.0, 6000.0);
    h.hover_at(c);
    h.run();
    key(&mut h, Modifiers::NONE, Key::P);
    key(&mut h, Modifiers::NONE, Key::W);
    key(&mut h, Modifiers::SHIFT, Key::Space);
    key(&mut h, Modifiers::SHIFT, Key::Space);
    assert!(has_text(&h, "Any Angle · Wire"), "status: Any Angle");
    let (a, b) = (at(&h, 6000.0, 6000.0), at(&h, 6700.0, 6300.0));
    click(&mut h, a, PointerButton::Primary);
    click(&mut h, b, PointerButton::Primary);
    click(&mut h, b, PointerButton::Secondary);
    assert_eq!(last_wire(&h), vec![p(6000.0, 6000.0), p(6700.0, 6300.0)]);
    key(&mut h, Modifiers::SHIFT, Key::Space);
    assert!(has_text(&h, "Auto Wire · Wire"), "status: Auto Wire");
    // the sheet symbol occupies 1000..3000 × 4000..5000 mil: a straight / L wire 500,4500 → 3500,4700 would cut it
    let (a, b) = (at(&h, 500.0, 4500.0), at(&h, 3500.0, 4700.0));
    click(&mut h, a, PointerButton::Primary);
    click(&mut h, b, PointerButton::Primary);
    click(&mut h, b, PointerButton::Secondary);
    let w = last_wire(&h);
    assert_eq!(w.first(), Some(&p(500.0, 4500.0)));
    assert_eq!(w.last(), Some(&p(3500.0, 4700.0)));
    assert!(w.len() >= 3, "routed with corners: {w:?}");
    for s in w.windows(2) {
        assert!(s[0].x == s[1].x || s[0].y == s[1].y, "orthogonal {w:?}");
        // no segment passes through the symbol's inside
        let (x0, x1) = (s[0].x.min(s[1].x), s[0].x.max(s[1].x));
        let (y0, y1) = (s[0].y.min(s[1].y), s[0].y.max(s[1].y));
        let cuts = x1 >= mil(1000.0) && x0 <= mil(3000.0) && y1 >= mil(4000.0) && y0 <= mil(5000.0);
        assert!(!cuts, "segment {s:?} cuts the sheet symbol");
    }
}
