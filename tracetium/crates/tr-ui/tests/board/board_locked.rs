//! R3: a LOCKED component (RefEDA "Locked" in the component properties; read from the PcbDoc LOCKED key) is not moved
//! by the mouse without a confirmation. Properties › Locked toggles it (one undo step, saved as the component record's
//! LOCKED key); a drag of a locked part opens Confirm – No leaves it where it is (no undo step), Yes lets it follow the
//! cursor until the next click (one undo step "Move"); File › Save writes position + LOCKED and the file reads back
//! equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn r1(h: &Harness<'static, TracetiumApp>) -> tr_model::Component {
    let b = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board();
    b.components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn press(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
}

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(h, from, true);
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    press(h, to, false);
    h.run();
}

#[test]
fn locked_part_asks_before_a_mouse_move_and_saves_locked() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-locked-{}-{:?}",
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
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let p0 = r1(&h).position;
    assert!(!r1(&h).locked, "sample R1 starts unlocked");
    // click pad 1 of R1 → Properties shows the component with a Locked switch
    let from = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(&mut h, from, true);
    press(&mut h, from, false);
    h.run();
    h.get_by_label("Component");
    h.get_by_label("Locked").click();
    h.run();
    assert!(r1(&h).locked, "Properties › Locked locks R1");
    let d_locked = depth(&mut h);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Lock  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();

    // drag the locked part → Confirm; No = nothing moves, no undo step
    let to = view.to_screen(Point::new(mil(570.0) + mm(5.0), mil(600.0)));
    drag(&mut h, from, to);
    h.get_by_label("Component R1 is locked.");
    assert_eq!(r1(&h).position, p0, "not moved while Confirm is open");
    h.get_by_label("No").click();
    h.run();
    assert!(
        h.query_by_label("Component R1 is locked.").is_none(),
        "Confirm closed"
    );
    assert_eq!(r1(&h).position, p0, "No: R1 stays");
    assert_eq!(depth(&mut h), d_locked, "No: no undo step");

    // again → Yes: R1 follows the cursor until the next click, one undo step
    drag(&mut h, from, to);
    h.get_by_label("Yes").click();
    h.run();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.run();
    press(&mut h, to, true);
    h.step();
    press(&mut h, to, false);
    h.run();
    let p1 = r1(&h).position;
    let d = tr_model::units::from_refeda(tr_model::units::to_refeda(mm(5.0)));
    assert_eq!(p1 - p0, Point::new(d, 0), "Yes: moved by the snapped delta");
    assert_eq!(depth(&mut h), d_locked + 1, "one undo step");
    assert!(r1(&h).locked, "still locked after the confirmed move");
    // the next mouse moves do not drag it any more
    h.event(egui::Event::PointerMoved(from));
    h.run();
    assert_eq!(r1(&h).position, p1, "dropped by the click");

    // File › Save → the file has R1 moved AND locked
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "{:?}",
        h.state().messages
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    let c = back
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap();
    assert!(c.locked, "saved LOCKED=TRUE");
    assert_eq!(c.position, p1);
    let mh = back
        .components()
        .iter()
        .find(|c| c.designator == "MH1")
        .unwrap();
    assert!(!mh.locked, "other parts unchanged");
}
