//! R3 locked primitives: a free track / arc / via / fill carries RefEDA's lock bit (PcbDoc head flag 0x0004 clear).
//! Properties › Locked on a free track toggles it (one undo step "Lock Track"); a mouse drag of the locked track
//! opens Confirm "Track is locked." – No = it stays (no undo step), Yes = it follows the cursor until the next click
//! (one undo step); File › Save writes the lock bit + the move and the file reads back equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

/// The sample's free track (600 mil high, 630 → 1000 mil).
fn track(h: &Harness<'static, TracetiumApp>) -> tr_model::Track {
    let b = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board();
    b.tracks()
        .iter()
        .find(|t| t.component.is_none())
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
fn locked_track_asks_before_a_mouse_move_and_saves_the_lock_bit() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-locked-prim-{}-{:?}",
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
    let t0 = track(&h);
    assert!(!t0.flags.locked, "the sample track starts unlocked");
    // click the middle of the track → Properties shows the track with a Locked switch
    let from = view.to_screen(Point::new(mil(815.0), mil(600.0)));
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(&mut h, from, true);
    press(&mut h, from, false);
    h.run();
    h.get_by_label("Track");
    h.get_by_label("Locked").click();
    h.run();
    assert!(
        track(&h).flags.locked,
        "Properties › Locked locks the track"
    );
    let d_locked = depth(&mut h);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Lock Track  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();

    // drag the locked track → Confirm; No = nothing moves, no undo step
    let to = view.to_screen(Point::new(mil(815.0), mil(600.0) + mm(2.0)));
    drag(&mut h, from, to);
    h.get_by_label("Track is locked.");
    assert_eq!(track(&h).start, t0.start, "not moved while Confirm is open");
    h.get_by_label("No").click();
    h.run();
    assert!(
        h.query_by_label("Track is locked.").is_none(),
        "Confirm closed"
    );
    assert_eq!(track(&h).start, t0.start, "No: the track stays");
    assert_eq!(depth(&mut h), d_locked, "No: no undo step");

    // again → Yes: the track follows the cursor until the next click, one undo step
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
    let t1 = track(&h);
    assert_ne!(t1.start, t0.start, "Yes: moved");
    assert_eq!(t1.end - t1.start, t0.end - t0.start, "moved as a whole");
    assert_eq!(depth(&mut h), d_locked + 1, "one undo step");
    assert!(t1.flags.locked, "still locked after the confirmed move");

    // File › Save → the file has the track moved AND locked; the via stays unlocked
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
    let t = back
        .tracks()
        .iter()
        .find(|t| t.component.is_none())
        .unwrap();
    assert!(t.flags.locked, "saved with the lock bit");
    assert_eq!((t.start, t.end), (t1.start, t1.end));
    assert!(back.vias().iter().all(|v| !v.flags.locked), "via unchanged");
}

fn free_pad(h: &Harness<'static, TracetiumApp>) -> tr_model::Pad {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .pads()
        .iter()
        .find(|p| p.component.is_none())
        .expect("the sample has a free pad")
        .clone()
}

/// R20261105T1211: Properties › Locked on a free PAD (one undo step "Lock Pad"), a drag of the locked pad asks first
/// ("Pad <name> is locked.", No = stays), File › Save writes the lock bit into the pad's geometry block head and the
/// file reads back locked.
#[test]
fn locked_free_pad_asks_before_a_mouse_move_and_saves_the_lock_bit() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-locked-pad-{}-{:?}",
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
    let p0 = free_pad(&h);
    assert!(!p0.flags.locked, "the sample's free pad starts unlocked");
    let from = view.to_screen(p0.position);
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(&mut h, from, true);
    press(&mut h, from, false);
    h.run();
    h.get_by_label("Pad");
    h.get_by_label("Locked").click();
    h.run();
    assert!(
        free_pad(&h).flags.locked,
        "Properties › Locked locks the pad"
    );
    let d_locked = depth(&mut h);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Lock Pad  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    let to = view.to_screen(p0.position + Point::new(mm(2.0), 0));
    drag(&mut h, from, to);
    let msg = format!("Pad {} is locked.", p0.name);
    h.get_by_label(&msg);
    h.get_by_label("No").click();
    h.run();
    assert_eq!(free_pad(&h).position, p0.position, "No: the pad stays");
    assert_eq!(depth(&mut h), d_locked, "No: no undo step");
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    let pb = back.pads().iter().find(|p| p.id == p0.id).unwrap();
    assert!(pb.flags.locked, "saved file: the pad is locked");
    assert_eq!(pb.position, p0.position);
    assert!(
        back.pads()
            .iter()
            .filter(|p| p.id != p0.id)
            .all(|p| !p.flags.locked),
        "no other pad changed"
    );
}
