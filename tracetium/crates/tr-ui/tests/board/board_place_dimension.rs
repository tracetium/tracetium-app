//! RUNBOOK §4g gap 8 [UX-BASE board place] – Place › Dimension › Linear on a board (menu, Active Bar, P, D, L): 1st
//! click = first reference point (a pad centre under the pointer snaps it), 2nd click = second point – a second click
//! on the first point (fast double-click) is ignored, so no zero-length dimension (KB-0357) –, the dimension line
//! follows the cursor, the 3rd click places it on the current layer: one undo step "Place Dimension"; Space turns the
//! direction 90°; the tool repeats, Esc drops started points, a second Esc leaves. File › Save appends a Dimensions6
//! record and the file reads back with the dimensions by value.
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
        "tr-ui-place-dimension-{tag}-{}-{:?}",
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

fn text(d: &tr_model::Dimension) -> (String, f64) {
    let t = d.text.as_ref().expect("value text");
    (t.text.clone(), t.rotation)
}

#[test]
fn place_linear_dimension_from_the_menu_and_the_keyboard_then_save() {
    let (mut h, dir) = harness("place");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = dims(&board(&h)).len();

    let d0 = depth(&mut h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Dimension ⏵").click();
    h.run();
    h.get_by_label("Linear  P, D, L").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Linear Dimension"));
    // first point, the same point again (KB-0357: fast double-click), the second point, then the line position
    click(&mut h, view.to_screen(p(300.0, 1100.0)));
    click(&mut h, view.to_screen(p(300.0, 1100.0)));
    click(&mut h, view.to_screen(p(1000.0, 1100.0)));
    assert_eq!(
        dims(&board(&h)).len(),
        n0,
        "two points only, nothing placed yet"
    );
    click(&mut h, view.to_screen(p(650.0, 900.0)));
    let ds = dims(&board(&h));
    assert_eq!(ds.len(), n0 + 1, "the third click places it");
    // 300 / 1000 mil snap to 7.6 / 25.4 mm on the 0.1 mm grid
    assert_eq!(text(&ds[n0]), ("17.80mm".to_string(), 0.0));
    assert_eq!(ds[n0].kind, 1);
    assert_eq!(
        ds[n0].layer,
        tr_model::Layer::Copper(0),
        "on the current layer"
    );
    assert_eq!(ds[n0].lines.len(), 8);
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // the tool repeats; one point + Esc drops it, Esc leaves
    assert_eq!(tool_name(&h), Some("Linear Dimension"));
    click(&mut h, view.to_screen(p(300.0, 900.0)));
    key(&mut h, egui::Key::Escape);
    assert_eq!(
        tool_name(&h),
        Some("Linear Dimension"),
        "Esc drops the started point"
    );
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None, "a second Esc leaves the tool");
    // P, D, L over the board; Space turns it vertical
    h.hover_at(view.to_screen(p(300.0, 1100.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::D);
    key(&mut h, egui::Key::L);
    assert_eq!(tool_name(&h), Some("Linear Dimension"), "P, D, L starts it");
    key(&mut h, egui::Key::Space);
    click(&mut h, view.to_screen(p(1000.0, 500.0)));
    click(&mut h, view.to_screen(p(1150.0, 800.0)));
    click(&mut h, view.to_screen(p(1250.0, 600.0)));
    key(&mut h, egui::Key::Escape);
    let ds = dims(&board(&h));
    assert_eq!(ds.len(), n0 + 2);
    // 500 / 800 mil snap to 12.7 / 20.3 mm
    assert_eq!(
        text(&ds[n0 + 1]),
        ("7.60mm".to_string(), 90.0),
        "vertical after Space"
    );
    // a reference on a pad snaps to the pad centre (sample pad P1 at 6.4 / 8.2 mm)
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Dimension ⏵").click();
    h.run();
    h.get_by_label("Linear  P, D, L").click();
    h.run();
    click(&mut h, view.to_screen(p(256.0, 326.0)));
    click(&mut h, view.to_screen(p(755.9, 326.0)));
    click(&mut h, view.to_screen(p(500.0, 150.0)));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let ds = dims(&board(&h));
    assert_eq!(ds.len(), n0 + 3);
    assert_eq!(
        text(&ds[n0 + 2]).0,
        "12.80mm",
        "pad centre 6.4 mm to 19.2 mm"
    );
    // Undo / Redo
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(
        dims(&board(&h)).len(),
        n0 + 2,
        "Ctrl+Z removes the last one"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(dims(&board(&h)).len(), n0 + 3, "Ctrl+Y brings it back");
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.dimensions(), model.dimensions(), "read back equal");
}
