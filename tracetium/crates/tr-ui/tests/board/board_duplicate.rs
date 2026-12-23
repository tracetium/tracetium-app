//! RUNBOOK §4g gap 15 [UX-BASE duplicate]: on a board, Ctrl+R / Edit › Duplicate copies the selection and a copy floats
//! on the cursor (RefEDA rubber stamp); every click places one copy (ONE undo step "Duplicate" each, the copy keeps
//! layer / width / net, a component gets the next free designator) and the next copy floats on; Esc / right-click
//! removes the floating copy and ends; File › Save writes the copies.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn free_tracks(b: &tr_model::Board) -> Vec<tr_model::Track> {
    b.tracks()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect()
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

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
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

fn ctrl(h: &mut Harness<'static, TracetiumApp>, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-board-dup-{tag}-{}-{:?}",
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
    (h, dir)
}

fn press(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    h.run();
}

#[test]
fn ctrl_r_stamps_copies_of_a_track_until_esc_and_save_keeps_them() {
    let (mut h, dir) = harness("keys");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let t0 = free_tracks(&b0)[0].clone();
    let n0 = free_tracks(&b0).len();
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    let d0 = depth(&mut h);
    ctrl(&mut h, egui::Key::R);
    h.run();
    // a floating copy exists while the stamp runs (not yet an undo step of its own once placed)
    assert_eq!(free_tracks(&board(&h)).len(), n0 + 1, "a copy floats");
    // two clicks: 5 mm and 10 mm above the track start
    for (k, dy) in [(1usize, 5.0), (2, 10.0)] {
        let at = Point::new(t0.start.x, t0.start.y + mm(dy));
        h.hover_at(view.to_screen(at));
        h.run();
        h.run();
        press(&mut h, view.to_screen(at));
        h.run();
        assert_eq!(
            depth(&mut h),
            d0 + k + 1,
            "placed copy {k} + the floating next one"
        );
    }
    // Esc: the floating copy goes, the two placed copies stay
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    let ft = free_tracks(&board(&h));
    assert_eq!(ft.len(), n0 + 2, "two copies placed");
    assert_eq!(depth(&mut h), d0 + 2, "ONE undo step per copy");
    for dy in [5.0, 10.0] {
        let want = t0.start.y + mm(dy);
        assert!(
            ft.iter().any(|t| (t.start.x - t0.start.x).abs() <= mm(0.1)
                && (t.start.y - want).abs() <= mm(0.1)
                && t.end - t.start == t0.end - t0.start
                && (t.layer, t.width, t.net) == (t0.layer, t0.width, t0.net)),
            "a copy {dy} mm above"
        );
    }
    // the stamp ended: a click selects again
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    ctrl(&mut h, egui::Key::Z);
    assert_eq!(
        free_tracks(&board(&h)).len(),
        n0 + 1,
        "Ctrl+Z removes the last copy"
    );
    ctrl(&mut h, egui::Key::Y);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        free_tracks(&back).len(),
        n0 + 2,
        "saved file has both copies"
    );
}

#[test]
fn edit_duplicate_stamps_a_component_with_the_next_designator() {
    let (mut h, dir) = harness("menu");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let nc0 = board(&h).components().len();
    // pad 1 of R1 selects R1
    click(&mut h, view.to_screen(Point::new(mil(570.0), mil(600.0))));
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Duplicate  Ctrl+R").click();
    h.run();
    h.run();
    let at = Point::new(mil(600.0), mil(600.0) + mm(8.0));
    h.hover_at(view.to_screen(at));
    h.run();
    h.run();
    press(&mut h, view.to_screen(at));
    h.run();
    // right-click ends (the floating copy goes)
    let p = view.to_screen(at);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    h.run();
    let b = board(&h);
    assert_eq!(b.components().len(), nc0 + 1, "one copy placed");
    let c = b.components().iter().last().unwrap();
    assert_eq!(c.designator, "R2");
    assert!(
        (c.position.y - at.y).abs() <= mm(0.1),
        "{:?} vs {:?}",
        c.position,
        at
    );
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(
        back.components().iter().any(|c| c.designator == "R2"),
        "R2 saved"
    );
}
