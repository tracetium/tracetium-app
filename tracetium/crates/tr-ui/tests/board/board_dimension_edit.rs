//! RUNBOOK §4g gap 8e [UX-BASE board dimension edit] slice 1 – select and delete dimensions on a board: click on a
//! dimension line or its value text selects it (Shift / Ctrl + click toggles, a frame selects, empty space clears),
//! Properties shows Linear Dimension with its value, Delete / Edit › Delete removes the selected dimensions as one undo
//! step and File › Save drops their Dimensions6 records (file dimensions too).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn dims(b: &tr_model::Board) -> Vec<tr_model::Dimension> {
    b.dimensions().to_vec()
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dimension-edit-{tag}-{}-{:?}",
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

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn dsel(h: &Harness<'static, TracetiumApp>) -> Vec<usize> {
    h.state().project.as_ref().unwrap().dim_selection(DOC)
}

fn click_mod(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, modifiers: egui::Modifiers) {
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

/// P, D, L then three clicks: reference points `a`, `b`, dimension line through `at` (horizontal).
fn place(
    h: &mut Harness<'static, TracetiumApp>,
    to: impl Fn(Point) -> egui::Pos2,
    a: Point,
    b: Point,
    at: Point,
) {
    h.hover_at(to(a));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::D);
    key(h, egui::Key::L);
    assert_eq!(tool_name(h), Some("Linear Dimension"));
    click(h, to(a));
    click(h, to(b));
    click(h, to(at));
    key(h, egui::Key::Escape);
    if tool_name(h).is_some() {
        key(h, egui::Key::Escape);
    }
    assert_eq!(tool_name(h), None);
}

fn save(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
}

fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2) {
    h.hover_at(a);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

/// RUNBOOK §4g gap 8e slice 1: dimensions on a board are click-selectable (line or value text; Shift / Ctrl + click
/// toggles, empty space clears, a frame selects them), the Properties panel shows them, Delete / Edit › Delete removes
/// them as ONE undo step (Ctrl+Z / Ctrl+Y), and File › Save drops their records – also for dimensions that came from
/// the file – and reads back equal.
#[test]
fn select_and_delete_dimensions_then_save() {
    let (mut h, dir) = harness("del");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = dims(&board(&h)).len();
    place(
        &mut h,
        |q| view.to_screen(q),
        p(200.0, 1150.0),
        p(700.0, 1150.0),
        p(450.0, 1100.0),
    );
    place(
        &mut h,
        |q| view.to_screen(q),
        p(200.0, 1000.0),
        p(900.0, 1000.0),
        p(550.0, 950.0),
    );
    place(
        &mut h,
        |q| view.to_screen(q),
        p(200.0, 800.0),
        p(900.0, 800.0),
        p(550.0, 760.0),
    );
    assert_eq!(dims(&board(&h)).len(), n0 + 3);
    // saved: from now on they are file dimensions (re-read with their record indices)
    save(&mut h);
    let b = board(&h);
    assert_eq!(b.dimension_source(n0), Some(n0 as u32));

    // a click on the dimension line (left of the value text) selects it
    click(&mut h, view.to_screen(p(300.0, 1100.0)));
    assert_eq!(dsel(&h), vec![n0]);
    assert!(
        h.query_by_label("Linear Dimension").is_some(),
        "Properties shows the dimension"
    );
    assert!(h.query_by_label("12.70mm").is_some(), "Properties › Value");
    // Shift + click on the second one adds it; Ctrl + click on the first removes it
    click_mod(
        &mut h,
        view.to_screen(p(300.0, 950.0)),
        egui::Modifiers::SHIFT,
    );
    assert_eq!(dsel(&h), vec![n0, n0 + 1]);
    assert!(h.query_by_label("2 Dimensions").is_some());
    click_mod(
        &mut h,
        view.to_screen(p(300.0, 1100.0)),
        egui::Modifiers::COMMAND,
    );
    assert_eq!(dsel(&h), vec![n0 + 1]);
    // empty space clears the selection
    click(&mut h, view.to_screen(p(1500.0, 1150.0)));
    assert!(dsel(&h).is_empty(), "click on empty space clears");
    // select the middle one, Delete = one undo step
    click(&mut h, view.to_screen(p(300.0, 950.0)));
    assert_eq!(dsel(&h), vec![n0 + 1]);
    let d0 = depth(&mut h);
    let kept = [
        dims(&board(&h))[n0].clone(),
        dims(&board(&h))[n0 + 2].clone(),
    ];
    key(&mut h, egui::Key::Delete);
    assert_eq!(dims(&board(&h))[n0..], kept[..], "the middle one is gone");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert!(dsel(&h).is_empty());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(dims(&board(&h)).len(), n0 + 3, "Ctrl+Z brings it back");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(dims(&board(&h))[n0..], kept[..], "Ctrl+Y deletes it again");
    // a frame (left → right, inside) around the last one selects it; Edit › Delete removes it
    drag(
        &mut h,
        view.to_screen(p(150.0, 830.0)),
        view.to_screen(p(1000.0, 690.0)),
    );
    assert_eq!(dsel(&h), vec![n0 + 1], "frame selects the dimension inside");
    assert!(
        h.state().project.as_ref().unwrap().board_selection[DOC].is_empty(),
        "nothing else inside the frame"
    );
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Delete  Del").click();
    h.run();
    assert_eq!(dims(&board(&h))[n0..], kept[..1]);
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.dimensions(),
        model.dimensions(),
        "file records dropped, read back equal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// RUNBOOK §4g gap 8e slice 2: a dimension is moved by dragging its line (ghost frame, ONE undo step, Ctrl+Z puts it
/// back) and by Ctrl+arrow (0.1 mm steps); File › Save shifts the file record and the board reads back equal.
#[test]
fn drag_and_nudge_a_dimension_then_save() {
    let (mut h, dir) = harness("move");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = dims(&board(&h)).len();
    place(
        &mut h,
        |q| view.to_screen(q),
        p(200.0, 1150.0),
        p(700.0, 1150.0),
        p(450.0, 1100.0),
    );
    save(&mut h);
    let before = dims(&board(&h))[n0].clone();
    let shifted = |d: &tr_model::Dimension, dx: i64, dy: i64| {
        let mut m = d.clone();
        for l in m.lines.iter_mut() {
            l.start = Point::new(l.start.x + dx, l.start.y + dy);
            l.end = Point::new(l.end.x + dx, l.end.y + dy);
        }
        if let Some(t) = m.text.as_mut() {
            t.position = Point::new(t.position.x + dx, t.position.y + dy);
        }
        m
    };
    // drag the line 100 mil to the right and 50 mil down → on the 0.1 mm grid: 2.5 mm / -1.3 mm
    let d0 = depth(&mut h);
    drag(
        &mut h,
        view.to_screen(p(300.0, 1100.0)),
        view.to_screen(p(400.0, 1050.0)),
    );
    let g =
        |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(v)));
    let after = dims(&board(&h))[n0].clone();
    assert_eq!(
        after,
        shifted(&before, g(2.5), g(-1.3)),
        "moved by the snapped drag"
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert_eq!(dsel(&h), vec![n0], "still selected");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(dims(&board(&h))[n0], before, "Ctrl+Z puts it back");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(dims(&board(&h))[n0], after);
    // Ctrl+Right: 0.1 mm (pointer over the board)
    h.hover_at(view.to_screen(p(1500.0, 1150.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowRight);
    h.run();
    assert_eq!(
        dims(&board(&h))[n0],
        shifted(&before, g(2.6), g(-1.3)),
        "Ctrl+Right nudges it 0.1 mm"
    );
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.dimensions(),
        model.dimensions(),
        "file record shifted, read back equal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// gap 8e slice 3: Ctrl+C / Ctrl+V copies a selected free dimension (editor record and, after save → re-read, its
/// file record) to the cursor as one undo step; the copy is the new dimension selection; Ctrl+X cuts; Save writes the
/// copies and they read back equal.
#[test]
fn copy_paste_and_cut_dimensions_then_save() {
    let (mut h, dir) = harness("clip");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = dims(&board(&h)).len();
    place(
        &mut h,
        |q| view.to_screen(q),
        p(200.0, 1150.0),
        p(700.0, 1150.0),
        p(450.0, 1100.0),
    );
    // save → the editor re-reads the file: the placed dimension is a FILE dimension now
    save(&mut h);
    assert!(board(&h).dimension_file_record(n0).is_some());
    click(&mut h, view.to_screen(p(300.0, 1100.0)));
    assert_eq!(dsel(&h), vec![n0], "clicked dimension selected");
    let orig = dims(&board(&h))[n0].clone();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    // Q-144: the reference point = the copy's default anchor (its first line's start)
    ref_click(&mut h, view.to_screen(orig.lines[0].start));
    assert_eq!(dims(&board(&h)).len(), n0 + 1, "copy changes nothing");
    let d0 = depth(&mut h);
    // paste with the pointer 4 mm above the copy's anchor (its first line's start)
    let a = orig.lines[0].start;
    let target = Point::new(a.x, a.y + tr_model::units::mm(4.0));
    h.hover_at(view.to_screen(target));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
    // QUEUE Q-022: the paste floats on the cursor until a click places it
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: view.to_screen(target),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let b1 = board(&h);
    assert_eq!(b1.dimensions().len(), n0 + 2, "Ctrl+V adds one dimension");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert_eq!(dsel(&h), vec![n0 + 1], "the copy is selected");
    let c = b1.dimensions()[n0 + 1].clone();
    let (dx, dy) = (c.lines[0].start.x - a.x, c.lines[0].start.y - a.y);
    assert!(
        dx.abs() <= tr_model::units::mm(0.1)
            && (dy - tr_model::units::mm(4.0)).abs() <= tr_model::units::mm(0.1),
        "lands at the cursor (0.1 mm grid): {dx} {dy}"
    );
    assert_eq!(
        c.text.as_ref().map(|t| t.text.clone()),
        orig.text.as_ref().map(|t| t.text.clone()),
        "same value"
    );
    // Ctrl+Z removes the copy, Ctrl+Y brings it back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(dims(&board(&h)).len(), n0 + 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(dims(&board(&h)).len(), n0 + 2);
    // Ctrl+X on the copy (still selected after redo? select it by clicking its line)
    let cl = board(&h).dimensions()[n0 + 1].lines[0].clone();
    let mid = Point::new((cl.start.x + cl.end.x) / 2, (cl.start.y + cl.end.y) / 2);
    click(&mut h, view.to_screen(mid));
    assert_eq!(dsel(&h), vec![n0 + 1], "copy selected by click");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::X);
    h.run();
    // Q-144: Ctrl+X waits for the reference point – the copy's first line's start
    assert_eq!(
        dims(&board(&h)).len(),
        n0 + 2,
        "Ctrl+X waits for the reference point"
    );
    ref_click(&mut h, view.to_screen(cl.start));
    assert_eq!(dims(&board(&h)).len(), n0 + 1, "Ctrl+X cuts it");
    // paste it twice at two places to the right (the pointer must stay on the canvas, not over the Active Bar)
    for (dx, dy) in [(15.0, 0.0), (15.0, -4.0)] {
        let t = Point::new(a.x + tr_model::units::mm(dx), a.y + tr_model::units::mm(dy));
        h.hover_at(view.to_screen(t));
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
        h.run();
        // QUEUE Q-022: the paste floats on the cursor until a click places it
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: view.to_screen(t),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run();
    }
    let model = board(&h);
    assert_eq!(
        model.dimensions().len(),
        n0 + 3,
        "two pastes of the cut copy"
    );
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.dimensions(),
        model.dimensions(),
        "copies written, read back equal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-144 (P-pcb-0512): a board Cut / Copy waits for the reference point – a press + release at `pos`.
fn ref_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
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
