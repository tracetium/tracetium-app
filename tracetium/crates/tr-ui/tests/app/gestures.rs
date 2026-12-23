//! Owner click-test #2 items 3 + 6: right-click during a drag cancels it (no undo step, also after a Space turn made
//! during the drag); Shift+Space turns 90° clockwise (Space = counter-clockwise) – schematic and PCB.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

fn project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-gest-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn harness(doc: &str) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(&project()).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn press(
    h: &mut Harness<'static, TracetiumApp>,
    at: egui::Pos2,
    b: egui::PointerButton,
    down: bool,
) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: b,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    press(h, at, egui::PointerButton::Primary, true);
    press(h, at, egui::PointerButton::Primary, false);
    h.run();
}

/// Press at `from`, move to `to` in steps (button held).
fn drag_to(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
}

fn sch_comp(h: &Harness<'static, TracetiumApp>) -> (Point, u8) {
    let c = h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(tr_model::sch::SchKind::Component)
        .next()
        .unwrap()
        .clone();
    (c.location, c.orientation)
}

fn sch_can_undo(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .can_undo()
}

#[test]
fn schematic_right_click_during_drag_cancels_everything() {
    let mut h = harness("Child.SchDoc");
    let c0 = sch_comp(&h);
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    let from = view.to_screen(Point::new(mil(3000.0), mil(3050.0)));
    let mid = view.to_screen(Point::new(mil(3500.0), mil(3050.0)));
    let to = view.to_screen(Point::new(mil(4200.0), mil(3550.0)));
    click(&mut h, from);
    press(&mut h, from, egui::PointerButton::Primary, true);
    h.step();
    drag_to(&mut h, from, mid);
    h.key_press(egui::Key::Space); // a turn during the drag (recorded as steps today)
    h.step();
    drag_to(&mut h, mid, to);
    assert_ne!(sch_comp(&h), c0, "the drag moved / turned the part");
    // right-click while the left button is still down
    press(&mut h, to, egui::PointerButton::Secondary, true);
    h.step();
    press(&mut h, to, egui::PointerButton::Secondary, false);
    h.step();
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    assert_eq!(sch_comp(&h), c0, "everything back where it was");
    assert!(!sch_can_undo(&h), "no undo step");
    // Esc does the same
    click(&mut h, from);
    press(&mut h, from, egui::PointerButton::Primary, true);
    h.step();
    drag_to(&mut h, from, to);
    h.key_press(egui::Key::Escape);
    h.step();
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    assert_eq!(sch_comp(&h), c0);
    assert!(!sch_can_undo(&h));
}

#[test]
fn schematic_shift_space_turns_clockwise() {
    let mut h = harness("Child.SchDoc");
    let (_, o0) = sch_comp(&h);
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    let at = view.to_screen(Point::new(mil(3000.0), mil(3050.0)));
    click(&mut h, at);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    assert_eq!(sch_comp(&h).1, (o0 + 3) % 4, "Shift+Space = 90° CW");
    h.key_press(egui::Key::Space);
    h.run();
    assert_eq!(sch_comp(&h).1, o0, "Space = 90° CCW turns it back");
    // also while dragging
    press(&mut h, at, egui::PointerButton::Primary, true);
    h.step();
    let to = view.to_screen(Point::new(mil(3500.0), mil(3050.0)));
    drag_to(&mut h, at, to);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.step();
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    assert_eq!(sch_comp(&h).1, (o0 + 3) % 4, "Shift+Space while dragging");
}

fn board_comp(h: &Harness<'static, TracetiumApp>) -> (Point, f64) {
    let b = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board();
    let c = b.components().iter().next().unwrap();
    (c.position, c.rotation)
}

#[test]
fn board_right_click_during_drag_cancels_and_shift_space_turns_clockwise() {
    let mut h = harness("Demo.PcbDoc");
    let c0 = board_comp(&h);
    let view = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    let from = view.to_screen(Point::new(mil(570.0), mil(600.0))); // pad 1 of R1
    let to = view.to_screen(Point::new(mil(900.0), mil(700.0)));
    click(&mut h, from);
    press(&mut h, from, egui::PointerButton::Primary, true);
    h.step();
    drag_to(&mut h, from, to);
    h.key_press(egui::Key::Space);
    h.step();
    drag_to(&mut h, to, to + egui::vec2(15.0, 0.0));
    press(&mut h, to, egui::PointerButton::Secondary, true);
    h.step();
    press(&mut h, to, egui::PointerButton::Secondary, false);
    h.step();
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    assert_eq!(board_comp(&h), c0, "right-click cancelled move + turn");
    let lb = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap();
    assert!(!lb.ed.can_undo(), "no undo step");
    // Shift+Space on the selection: 90° clockwise
    click(&mut h, from);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    let r = board_comp(&h).1;
    assert!(
        (r - 270.0).abs() < 1e-6 || (r + 90.0).abs() < 1e-6,
        "rotation {r}"
    );
}

// ---------- owner click-test #2 items 4 + 5: hit areas ----------

fn sample_sheet() -> tr_model::sch::Sheet {
    let prj = project();
    tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Child.SchDoc")).unwrap()
}

fn id_of(s: &tr_model::sch::Sheet, k: tr_model::sch::SchKind) -> tr_model::sch::SchId {
    s.of_kind(k).next().unwrap().id
}

#[test]
fn ports_power_ports_and_texts_are_hit_on_their_drawn_shape() {
    use tr_model::sch::SchKind;
    use tr_render::pick::pick;
    let s = sample_sheet();
    let tol = mil(5.0);
    // VCC power port at (3000, 4000) pointing up: its bar is 100 mil above the anchor
    assert_eq!(
        pick(&s, Point::new(mil(3030.0), mil(4100.0)), tol),
        Some(id_of(&s, SchKind::PowerPort))
    );
    // ... and its name above the bar
    assert_eq!(
        pick(&s, Point::new(mil(3000.0), mil(4180.0)), tol),
        Some(id_of(&s, SchKind::PowerPort))
    );
    // port SIG (5000, 2000), 600 mil long: the middle of its body
    assert_eq!(
        pick(&s, Point::new(mil(5300.0), mil(2030.0)), tol),
        Some(id_of(&s, SchKind::Port))
    );
    // net label text on the top sheet is tested by the drag test below; the designator text selects itself
    assert_eq!(
        pick(&s, Point::new(mil(3230.0), mil(3090.0)), tol),
        Some(id_of(&s, SchKind::Designator))
    );
    // the part is hit on its body and on its pins …
    let part = id_of(&s, SchKind::Component);
    assert_eq!(
        pick(&s, Point::new(mil(3000.0), mil(3000.0)), tol),
        Some(part)
    );
    assert_eq!(
        pick(&s, Point::new(mil(3002.0), mil(3300.0)), tol),
        Some(part)
    );
    // … but not on empty space inside its bounding box (left of the upper pin, above the body)
    assert_eq!(pick(&s, Point::new(mil(2940.0), mil(3300.0)), tol), None);
}

#[test]
fn power_port_and_port_drag_by_their_shape() {
    use tr_model::sch::SchKind;
    let mut h = harness("Child.SchDoc");
    let loc = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .next()
            .unwrap()
            .location
    };
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    for (k, grab) in [
        (SchKind::PowerPort, Point::new(mil(3030.0), mil(4100.0))),
        (SchKind::Port, Point::new(mil(5300.0), mil(2030.0))),
    ] {
        let l0 = loc(&h, k);
        let from = view.to_screen(grab);
        let to = view.to_screen(grab + Point::new(mil(500.0), mil(0.0)));
        h.hover_at(from);
        h.run();
        h.run_steps(150);
        press(&mut h, from, egui::PointerButton::Primary, true);
        h.step();
        drag_to(&mut h, from, to);
        press(&mut h, to, egui::PointerButton::Primary, false);
        h.run();
        assert_eq!(
            loc(&h, k),
            l0 + Point::new(mil(500.0), 0),
            "{k:?} dragged by its shape"
        );
    }
}

// ---------- owner click-test #2 item 2: orthogonal rubber band ----------

fn wires(h: &Harness<'static, TracetiumApp>) -> Vec<Vec<Point>> {
    h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(tr_model::sch::SchKind::Wire)
        .map(|w| w.points.clone())
        .collect()
}

fn drag_part(h: &mut Harness<'static, TracetiumApp>, d: Point) {
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    let grab = Point::new(mil(3000.0), mil(3050.0));
    let from = view.to_screen(grab);
    let to = view.to_screen(grab + d);
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(h, from, egui::PointerButton::Primary, true);
    h.step();
    drag_to(h, from, to);
    press(h, to, egui::PointerButton::Primary, false);
    h.run();
}

#[test]
fn dragging_a_part_keeps_its_wires_orthogonal_unless_any_angle_is_chosen() {
    let mut h = harness("Child.SchDoc");
    let w0 = wires(&h);
    drag_part(&mut h, Point::new(mil(500.0), mil(0.0)));
    let w1 = wires(&h);
    assert_ne!(w0, w1, "wires stretched");
    for w in &w1 {
        assert!(
            w.windows(2).all(|s| s[0].x == s[1].x || s[0].y == s[1].y),
            "orthogonal: {w:?}"
        );
    }
    // the VCC wire: pin end (3500, 3400) → Z → power port (3000, 4000)
    assert!(
        w1.contains(&vec![
            Point::new(mil(3500.0), mil(3400.0)),
            Point::new(mil(3500.0), mil(3700.0)),
            Point::new(mil(3000.0), mil(3700.0)),
            Point::new(mil(3000.0), mil(4000.0)),
        ]),
        "{w1:?}"
    );
    // the junction at (3000, 2000) stays on its wire corner
    assert!(w1
        .iter()
        .any(|w| w.contains(&Point::new(mil(3000.0), mil(2000.0)))));
    // File › Save (Ctrl+S) writes the inserted corners; the file reads back equal
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    h.hover_at(view.to_screen(Point::new(mil(4000.0), mil(3000.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = h.state().project.as_ref().unwrap().dir.join("Child.SchDoc");
    let back = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    let wb: Vec<Vec<Point>> = back
        .of_kind(tr_model::sch::SchKind::Wire)
        .map(|w| w.points.clone())
        .collect();
    assert_eq!(wb, w1, "saved: {:?}", h.state().messages);
    // Edit › Rubber Band: Any Angle → only the attached vertex moves
    h.hover_at(view.to_screen(Point::new(mil(4000.0), mil(3000.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(wires(&h), w0);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Rubber Band: Any Angle").click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().drag_any_angle);
    drag_part(&mut h, Point::new(mil(500.0), mil(0.0)));
    let w2 = wires(&h);
    assert!(
        w2.contains(&vec![
            Point::new(mil(3500.0), mil(3400.0)),
            Point::new(mil(3000.0), mil(4000.0)),
        ]),
        "{w2:?}"
    );
}

// ---------- owner click-test #2 item 7: Ctrl+Shift+wheel ----------

fn ctrl_shift_wheel(h: &mut Harness<'static, TracetiumApp>, up: bool) {
    let m = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    h.event(egui::Event::ModifiersChanged(m));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, if up { 1.0 } else { -1.0 }),
        phase: egui::TouchPhase::Move,
        modifiers: m,
    });
    h.run_steps(3);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(30);
}

#[test]
fn ctrl_shift_wheel_cycles_the_signal_layer_and_changes_layer_while_routing() {
    let mut h = harness("Demo.PcbDoc");
    let cur = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().layers["Demo.PcbDoc"].current
    };
    let view0 = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    let over = view0.to_screen(Point::new(mil(800.0), mil(800.0)));
    h.hover_at(over);
    h.run();
    assert_eq!(cur(&h), Some(tr_model::Layer::Copper(0)));
    ctrl_shift_wheel(&mut h, true);
    assert_eq!(
        cur(&h),
        Some(tr_model::Layer::Copper(1)),
        "next signal layer"
    );
    ctrl_shift_wheel(&mut h, true);
    assert_eq!(
        cur(&h),
        Some(tr_model::Layer::Copper(0)),
        "wraps to the top"
    );
    ctrl_shift_wheel(&mut h, false);
    assert_eq!(cur(&h), Some(tr_model::Layer::Copper(1)), "previous");
    let v1 = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    assert_eq!(v1.scale, view0.scale, "no zoom");
    ctrl_shift_wheel(&mut h, false);
    assert_eq!(cur(&h), Some(tr_model::Layer::Copper(0)));
    // while routing: the route changes layer with a via
    let nv0 = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .vias()
        .len();
    let start = view0.to_screen(Point::new(mil(570.0), mil(600.0)));
    let p1 = view0.to_screen(Point::new(mil(570.0), mil(800.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    click(&mut h, start);
    h.hover_at(p1);
    h.run();
    ctrl_shift_wheel(&mut h, true);
    let nv1 = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .vias()
        .len();
    assert_eq!(nv1, nv0 + 1, "a via at the layer change");
    assert_eq!(
        h.state().route.as_ref().and_then(|r| r.start).map(|s| s.1),
        Some(1),
        "routing goes on on the bottom layer"
    );
}
