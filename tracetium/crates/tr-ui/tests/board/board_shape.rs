//! QUEUE Q-043 phase 7 (spec §5, acceptance 5): Design › Board Shape › Redefine Board Shape places a new board
//! outline through the outline editor, Edit Board Shape reshapes it by its handles – one undo step each, the pours at
//! the edge poured again, the design rule check uses the new shape at once, what is left outside is reported and can
//! be selected, and the saved file holds the shape in the board record and in the board region.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn p(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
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

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .unwrap_or("")
        .to_string()
}

fn undo(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    h.hover_at(view.to_screen(p(1300.0, 1000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
}

fn click_mods(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, m: egui::Modifiers) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(m));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    click_mods(h, pos, egui::Modifiers::NONE);
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

/// What happens between the press and the release of a drag.
#[derive(Clone, Copy, PartialEq)]
enum Mid {
    Nothing,
    /// Shift+Space this many times after the first move.
    Cycle(usize),
    Delete,
    Escape,
}

fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2, mid: Mid) {
    h.hover_at(a);
    let _ = h.try_run();
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        let _ = h.try_run();
        if k == 5 {
            match mid {
                Mid::Cycle(n) => {
                    for _ in 0..n {
                        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
                        let _ = h.try_run();
                    }
                }
                Mid::Delete => {
                    h.key_press(egui::Key::Delete);
                    let _ = h.try_run();
                }
                Mid::Escape => {
                    h.key_press(egui::Key::Escape);
                    let _ = h.try_run();
                }
                Mid::Nothing => {}
            }
        }
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-board-shape-{tag}-{}-{:?}",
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

fn pts(c: &tr_model::Contour) -> Vec<Point> {
    c.vertices.iter().map(|v| v.p).collect()
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.06) && (a.y - b.y).abs() <= mm(0.06)
}

#[track_caller]
fn has_corner(c: &tr_model::Contour, q: Point) {
    assert!(
        c.vertices.iter().any(|v| near(v.p, q)),
        "no corner near {q:?} in {:?}",
        pts(c)
    );
}

fn board_shape_menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    h.run();
}

/// Board-edge violations of a design rule check run now.
fn edge_violations(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut().design_rule_check(DOC);
    h.run();
    let line = h
        .state()
        .messages
        .iter()
        .find(|m| m.contains("board-edge violations"))
        .cloned()
        .expect("the DRC summary line");
    let before = line.split(" board-edge violations").next().unwrap();
    before.rsplit(' ').next().unwrap().parse().unwrap()
}

#[test]
fn redefine_and_edit_the_board_shape() {
    let (mut h, dir) = harness("shape");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    assert_eq!(b0.outline().len(), 4);
    assert_eq!(h.state().board_shape_refused(DOC), None);
    let edge0 = edge_violations(&mut h);
    let d0 = depth(&mut h);

    // Design › Board Shape › Redefine Board Shape: four corners, Esc closes – the left edge now cuts the pad P1
    board_shape_menu(&mut h, "Redefine Board Shape  D, S, R");
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Redefine Board Shape")
    );
    for (x, y) in [(6.5, 2.0), (38.0, 2.0), (38.0, 28.0), (6.5, 28.0)] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    assert_eq!(
        board(&h).outline(),
        b0.outline(),
        "corners only, nothing replaced yet"
    );
    key(&mut h, egui::Key::Escape);
    let b1 = board(&h);
    assert_eq!(b1.outline().len(), 4, "{:?}", pts(b1.outline()));
    for (x, y) in [(6.5, 2.0), (38.0, 2.0), (38.0, 28.0), (6.5, 28.0)] {
        has_corner(b1.outline(), p(x, y));
    }
    assert!(h.state().tool.is_none(), "closing leaves the tool");
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Redefine Board Shape".to_string())
    );
    // the pour that reached the old edge area is poured again inside the new shape
    let (g0, g1) = (
        b0.polygons().iter().next().unwrap(),
        b1.polygons().iter().next().unwrap(),
    );
    assert_ne!(g0.fill, g1.fill, "the pour at the edge was poured again");
    // what is left outside is reported, never moved or deleted
    let outside = tr_ui::pour_edit::objects_outside(&b1, b1.outline());
    assert!(!outside.is_empty());
    assert!(
        h.state().messages.iter().any(|m| m.contains(&format!(
            "{} object(s) are outside the board shape",
            outside.len()
        ))),
        "{:?}",
        h.state().messages
    );
    assert_eq!(b1.components().len(), b0.components().len());
    assert_eq!(b1.pads().len(), b0.pads().len());
    // the design rule check uses the new shape at once
    let edge1 = edge_violations(&mut h);
    assert!(edge1 > edge0, "board-edge violations {edge0} -> {edge1}");
    // Edit › Select › Outside Board Shape
    h.state_mut().select_outside_board_shape(DOC);
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().board_selection[DOC].len(),
        outside.len()
    );
    // undo brings the old shape and the old copper back
    undo(&mut h, &view);
    assert_eq!(board(&h).outline(), b0.outline());
    assert_eq!(board(&h).polygons().iter().next().unwrap().fill, g0.fill);
    h.hover_at(view.to_screen(p(20.0, 15.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(board(&h).outline(), b1.outline(), "redo");

    // Design › Board Shape › Edit Board Shape: the outline has handles
    board_shape_menu(&mut h, "Edit Board Shape  D, S, E");
    let d1 = depth(&mut h);
    drag(
        &mut h,
        view.to_screen(p(38.0, 28.0)),
        view.to_screen(p(39.0, 29.0)),
        Mid::Nothing,
    );
    has_corner(board(&h).outline(), p(39.0, 29.0));
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d1 + 1, "Edit Board Shape".to_string())
    );
    // the handle in the middle of the bottom edge slides the edge
    drag(
        &mut h,
        view.to_screen(p(22.25, 2.0)),
        view.to_screen(p(22.25, 1.0)),
        Mid::Nothing,
    );
    let b2 = board(&h);
    has_corner(b2.outline(), p(6.5, 1.0));
    assert_eq!(b2.outline().len(), 4);
    // Shift+Space on a held corner: Mitre to Arc rounds it
    drag(
        &mut h,
        view.to_screen(p(6.5, 28.0)),
        view.to_screen(p(8.5, 26.0)),
        Mid::Cycle(2),
    );
    let b3 = board(&h);
    assert_eq!(b3.outline().len(), 5, "{:?}", pts(b3.outline()));
    assert!(b3.outline().has_arcs());
    // Ctrl+click on the right edge adds a corner; a click on a corner + Delete removes that corner
    let right_mid = {
        let c = b3.outline();
        let i = c
            .vertices
            .iter()
            .position(|v| near(v.p, p(39.0, 29.0)))
            .unwrap();
        let n = c.len();
        // the edge that runs down the right side ends or starts at (39, 29)
        let j = if c.vertices[(i + n - 1) % n].p.x > mm(30.0) {
            (i + n - 1) % n
        } else {
            i
        };
        c.edge_mid(j)
    };
    click_mods(&mut h, view.to_screen(right_mid), egui::Modifiers::CTRL);
    assert_eq!(board(&h).outline().len(), 6);
    assert_eq!(label(&mut h), "Add Board Shape Vertex");
    click(&mut h, view.to_screen(right_mid));
    key(&mut h, egui::Key::Delete);
    assert_eq!(board(&h).outline().len(), 5);
    assert_eq!(label(&mut h), "Delete Board Shape Vertex");
    // Esc while a handle is held cancels that drag only; Delete while a corner is held removes the corner
    let b_held = board(&h);
    drag(
        &mut h,
        view.to_screen(p(39.0, 29.0)),
        view.to_screen(p(36.0, 26.0)),
        Mid::Escape,
    );
    assert_eq!(board(&h).outline(), b_held.outline());
    drag(
        &mut h,
        view.to_screen(p(39.0, 29.0)),
        view.to_screen(p(39.5, 29.5)),
        Mid::Delete,
    );
    assert_eq!(board(&h).outline().len(), 4);
    undo(&mut h, &view);
    assert_eq!(board(&h).outline(), b_held.outline());
    // the edit mode is still on after the cancelled drag (Esc ended the drag, not the mode): leave it now
    h.hover_at(view.to_screen(p(20.0, 15.0)));
    h.run();
    key(&mut h, egui::Key::Escape);
    let b4 = board(&h);
    drag(
        &mut h,
        view.to_screen(p(39.0, 29.0)),
        view.to_screen(p(37.0, 27.0)),
        Mid::Nothing,
    );
    assert_eq!(board(&h).outline(), b4.outline(), "the handles are gone");

    // File › Save: the shape reads back equal; the sample has no board region record and gets none
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, st) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.outline(), b4.outline());
    assert_eq!(st.board_regions, 0);
}

/// The accelerators D, S, R and D, S, E start the two commands over the board.
#[test]
fn board_shape_accelerators() {
    let (mut h, _dir) = harness("keys");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    h.hover_at(view.to_screen(p(20.0, 15.0)));
    h.run();
    for k in [egui::Key::D, egui::Key::S, egui::Key::R] {
        key(&mut h, k);
    }
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Redefine Board Shape")
    );
    key(&mut h, egui::Key::Escape);
    assert!(
        h.state().tool.is_none(),
        "Esc with no corner leaves the tool"
    );
    assert_eq!(board(&h).outline(), b0.outline());
    h.hover_at(view.to_screen(p(20.0, 15.0)));
    h.run();
    for k in [egui::Key::D, egui::Key::S, egui::Key::E] {
        key(&mut h, k);
    }
    drag(
        &mut h,
        view.to_screen(p(40.0, 30.0)),
        view.to_screen(p(39.0, 29.0)),
        Mid::Nothing,
    );
    has_corner(board(&h).outline(), p(39.0, 29.0));
    assert_eq!(label(&mut h), "Edit Board Shape");
}

/// QUEUE Q-099 (Q-043 spec §5): Redefine Board Shape that leaves a board cutout outside the new shape asks before
/// anything changes – Cancel (Esc) keeps the old shape, Keep (Enter) changes the shape only, Remove changes the
/// shape and removes the cutouts outside it in ONE undo step. A cutout inside the new shape is never touched.
#[test]
fn redefine_asks_about_board_cutouts_outside_the_new_shape() {
    let (mut h, _dir) = harness("cutouts");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    // two board cutouts: one that the new shape leaves outside, one well inside it
    for (x, y) in [(30.0, 10.0), (10.0, 20.0)] {
        let ring =
            tr_model::Contour::rect(tr_model::units::Rect::new(p(x, y), p(x + 3.0, y + 3.0)));
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap();
        tr_ui::place::cutout(
            ed,
            tr_model::Layer::MultiLayer,
            &ring,
            tr_model::RegionKind::BoardCutout,
        )
        .unwrap();
    }
    h.run();
    let b0 = board(&h);
    assert_eq!(b0.board_cutouts().count(), 2);
    let d0 = depth(&mut h);
    let new_shape = [(6.5, 2.0), (26.0, 2.0), (26.0, 28.0), (6.5, 28.0)];
    assert_eq!(
        tr_ui::pour_edit::cutouts_outside(
            &b0,
            &tr_model::Contour::from_points(new_shape.iter().map(|(x, y)| p(*x, *y)))
        )
        .len(),
        1
    );
    let redefine = |h: &mut Harness<'static, TracetiumApp>| {
        board_shape_menu(h, "Redefine Board Shape  D, S, R");
        for (x, y) in new_shape {
            click(h, view.to_screen(p(x, y)));
        }
        key(h, egui::Key::Escape);
        h.run();
        assert!(h.state().tool.is_none(), "the tool ended");
        assert_eq!(
            h.state().shape_pending.as_ref().map(|s| s.outside),
            Some(1),
            "the window asks about the one cutout outside"
        );
        assert!(h
            .query_by_label("1 board cutout lies outside the new board shape.")
            .is_some());
    };

    // Cancel (Esc): nothing changed, no undo step
    redefine(&mut h);
    assert_eq!(board(&h), b0, "nothing changes before the answer");
    key(&mut h, egui::Key::Escape);
    h.run();
    assert!(h.state().shape_pending.is_none());
    assert_eq!(board(&h), b0);
    assert_eq!(depth(&mut h), d0);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("the board shape was not changed")));

    // Keep (Enter, the default): the shape changes, both cutouts stay – one undo step
    redefine(&mut h);
    key(&mut h, egui::Key::Enter);
    h.run();
    let b1 = board(&h);
    has_corner(b1.outline(), p(26.0, 28.0));
    assert_eq!(b1.board_cutouts().count(), 2);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Redefine Board Shape".to_string())
    );
    undo(&mut h, &view);
    assert_eq!(board(&h).outline(), b0.outline());
    assert_eq!(depth(&mut h), d0);

    // Remove: the shape changes and the cutout outside goes in the SAME undo step; the one inside stays
    redefine(&mut h);
    h.get_by_label("Remove").click();
    h.run();
    h.run();
    let b2 = board(&h);
    has_corner(b2.outline(), p(26.0, 28.0));
    assert_eq!(b2.board_cutouts().count(), 1);
    let (_, kept) = b2.board_cutouts().next().unwrap();
    assert!(
        kept.vertices.iter().all(|v| v.p.x < mm(14.0)),
        "the inner cutout stays"
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Redefine Board Shape".to_string())
    );
    undo(&mut h, &view);
    let b3 = board(&h);
    assert_eq!(b3.outline(), b0.outline(), "one undo: the shape is back");
    assert_eq!(b3.board_cutouts().count(), 2, "and the cutout with it");
    assert_eq!(depth(&mut h), d0);

    // no cutout outside: no question, the shape changes at once (as before)
    board_shape_menu(&mut h, "Redefine Board Shape  D, S, R");
    for (x, y) in [(6.5, 2.0), (38.0, 2.0), (38.0, 28.0), (6.5, 28.0)] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    h.run();
    assert!(h.state().shape_pending.is_none());
    has_corner(board(&h).outline(), p(38.0, 28.0));
    assert_eq!(depth(&mut h), d0 + 1);
}
