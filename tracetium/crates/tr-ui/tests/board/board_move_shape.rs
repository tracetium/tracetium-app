//! QUEUE Q-053 phase 6 (spec §4.7, acceptance 8): Design › Board Shape › Move Board Shape – the outline with its
//! cutouts follows the pointer by the lower-left corner of its box, Space / Shift+Space turn it, X / Y mirror it,
//! a click or Enter puts it down as ONE undo step; nothing else moves; right-click / Esc cancels; the saved file
//! reads back equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::RegionKind;
use tr_ui::moveshape::Turn;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    editor(h).undo_depth()
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    editor(h).undo_label().unwrap_or("").to_string()
}

fn messages(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.join("\n")
}

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-move-shape-{tag}-{}-{:?}",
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

fn p(x: f64, y: f64) -> Point {
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    Point::new(g(x), g(y))
}

fn near(a: tr_model::Coord, b: tr_model::Coord) -> bool {
    (a - b).abs() <= 600 // two steps of the file grid
}

fn menu(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Move Board Shape").click();
    h.run();
    h.run();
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
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
    h.run();
}

/// Everything but the board shape, the cutout regions and the copper of the pours.
fn others(b: &tr_model::Board) -> impl PartialEq + std::fmt::Debug {
    (
        b.pads().iter().cloned().collect::<Vec<_>>(),
        b.tracks().iter().cloned().collect::<Vec<_>>(),
        b.vias().iter().cloned().collect::<Vec<_>>(),
        b.components()
            .iter()
            .map(|c| (c.id, c.position))
            .collect::<Vec<_>>(),
        b.polygons()
            .iter()
            .map(|g| (g.id, g.outline.clone()))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn move_turn_and_mirror_the_board_shape_in_one_step() {
    let (mut h, dir) = harness("move");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    // a board cutout near the lower-left corner: it is part of the shape and moves with it
    let ring = tr_model::Contour::from_points([p(4.0, 3.0), p(9.0, 3.0), p(9.0, 5.0), p(4.0, 5.0)]);
    tr_ui::place::cutout(
        editor(&mut h),
        tr_model::Layer::Copper(0),
        &ring,
        RegionKind::BoardCutout,
    )
    .unwrap();
    h.run();
    h.run();
    let b0 = board(&h);
    let o0 = b0.outline().bbox();
    assert!(near(o0.width(), mm(40.0)) && near(o0.height(), mm(30.0)));
    let cut0 = b0.board_cutouts().next().unwrap().1.clone();
    let d0 = depth(&mut h);

    // right-click / Esc cancels: nothing changes
    menu(&mut h);
    assert_eq!(tool_name(&h), Some("Move Board Shape"));
    h.hover_at(view.to_screen(p(10.0, 10.0)));
    h.run();
    key(&mut h, egui::Key::Space);
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::BoardMoveShape(Turn::default().ccw()))
    );
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None);
    assert_eq!(depth(&mut h), d0);
    assert_eq!(board(&h).outline(), b0.outline());
    assert!(messages(&h).contains("Move Board Shape: cancelled – nothing changed"));

    // Space (quarter turn counter-clockwise), X (mirror left ↔ right), click at (1, 2) mm: one step
    menu(&mut h);
    h.hover_at(view.to_screen(p(1.0, 2.0)));
    h.run();
    key(&mut h, egui::Key::Space);
    key(&mut h, egui::Key::X);
    let turn = Turn::default().ccw().mirror_x();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardMoveShape(turn)));
    click(&mut h, view.to_screen(p(1.0, 2.0)));
    assert_eq!(tool_name(&h), None, "putting it down leaves the tool");
    let b1 = board(&h);
    let o1 = b1.outline().bbox();
    assert!(
        near(o1.min.x, mm(1.0)) && near(o1.min.y, mm(2.0)),
        "lower-left corner on the click: {o1:?}"
    );
    assert!(
        near(o1.width(), mm(30.0)) && near(o1.height(), mm(40.0)),
        "turned: {o1:?}"
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Move Board Shape".to_string())
    );
    // the cutout went with the shape: the same turn and mirror about the outline's corner
    let want = tr_ui::moveshape::moved(&b0, turn, o1.min);
    let cut1 = b1.board_cutouts().next().unwrap().1.clone();
    assert_eq!(cut1.signed_area2().abs(), cut0.signed_area2().abs());
    let (wb, cb) = (want.cutouts[0].1.bbox(), cut1.bbox());
    assert!(
        near(wb.min.x, cb.min.x)
            && near(wb.min.y, cb.min.y)
            && near(wb.max.x, cb.max.x)
            && near(wb.max.y, cb.max.y),
        "{wb:?} vs {cb:?}"
    );
    // turned + mirrored: the cutout 4–9 × 3–5 from the corner is 3–5 × 4–9 from the new corner
    assert!(
        near(cb.min.x - o1.min.x, mm(3.0))
            && near(cb.max.x - o1.min.x, mm(5.0))
            && near(cb.min.y - o1.min.y, mm(4.0))
            && near(cb.max.y - o1.min.y, mm(9.0)),
        "{cb:?}"
    );
    // nothing else moved (the pours are poured again inside the new shape; their outlines stay)
    assert_eq!(format!("{:?}", others(&b1)), format!("{:?}", others(&b0)));
    assert!(
        messages(&h)
            .contains("Move Board Shape: moved by (1.000, 2.000) mm, turned 270°, mirrored"),
        "{}",
        messages(&h)
    );
    assert!(
        messages(&h).contains("outside the board shape"),
        "{}",
        messages(&h)
    );
    // undo: shape, cutout and copper back
    editor(&mut h).undo();
    h.run();
    h.run();
    assert_eq!(board(&h), b0);
    editor(&mut h).redo();
    h.run();
    h.run();
    assert_eq!(board(&h).outline(), b1.outline());

    // Enter puts it down too; Shift+Space and Y; the shape where it is = no step
    menu(&mut h);
    h.hover_at(view.to_screen(p(1.0, 2.0)));
    h.run();
    let d1 = depth(&mut h);
    key(&mut h, egui::Key::Enter);
    assert_eq!(depth(&mut h), d1, "where it was: nothing changed");
    assert!(messages(&h).contains("the shape is where it was"));
    menu(&mut h);
    h.hover_at(view.to_screen(p(3.0, 3.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    h.run();
    key(&mut h, egui::Key::Y);
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::BoardMoveShape(Turn::default().cw().mirror_y()))
    );
    key(&mut h, egui::Key::Enter);
    let o2 = board(&h).outline().bbox();
    assert!(
        near(o2.width(), mm(40.0)) && near(o2.height(), mm(30.0)),
        "{o2:?}"
    );
    assert!(near(o2.min.x, mm(3.0)) && near(o2.min.y, mm(3.0)));
    assert_eq!(depth(&mut h), d1 + 1);

    // File › Save: outline and cutout read back equal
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
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
    assert_eq!(back.outline(), model.outline());
    assert_eq!(back.board_cutouts().count(), 1);
    let _ = std::fs::remove_dir_all(dir);
}
