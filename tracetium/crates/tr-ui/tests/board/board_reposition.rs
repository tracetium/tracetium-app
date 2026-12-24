//! Tools › Component Placement › Reposition Selected Components (Q-482): the selected components come to the cursor one
//! by one in the order of the selection; everything put down is one undo step.
use super::board_arrange::{add_parts, click, harness, lb, open_menu, pt, select};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::Point;
use tr_model::{ComponentId, ObjectId, Side};
use tr_ui::reposition::NAME;
use tr_ui::{Tool, TracetiumApp};

type H = Harness<'static, TracetiumApp>;

/// Three free components, selected in the order 3, 1, 2, and the command started from the menu.
fn started(tag: &str) -> (H, Vec<ObjectId>) {
    let (mut h, _) = harness(&format!("reposition-{tag}"));
    let ids = add_parts(&mut h, "Z", &[(60.0, 30.0); 3], Side::Top);
    let order = vec![ids[2], ids[0], ids[1]];
    select(&mut h, &order);
    start(&mut h);
    (h, order)
}

fn start(h: &mut H) {
    open_menu(h);
    h.get_by_label(NAME).click();
    h.run();
    assert!(running(h));
}

fn running(h: &H) -> bool {
    matches!(h.state().tool, Some(Tool::BoardReposition(_)))
}

fn key(h: &mut H, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn right_click(h: &mut H) {
    let pos = h.ctx.input(|i| i.pointer.hover_pos()).unwrap();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// (place, rotation) of every component.
fn places(h: &mut H, ids: &[ObjectId]) -> Vec<(Point, f64)> {
    let b = lb(h).board();
    ids.iter()
        .map(|i| b.component(ComponentId(i.0)).unwrap())
        .map(|c| (c.position, c.rotation))
        .collect()
}

/// Within the snap grid of the place that was clicked.
fn near(p: Point, x: f64, y: f64) -> bool {
    let d = p - pt(x, y);
    d.x.abs().max(d.y.abs()) <= tr_model::units::mm(0.1)
}

fn last_message(h: &H) -> &str {
    h.state().messages.last().map_or("", String::as_str)
}

#[test]
fn components_come_in_the_order_of_the_selection_and_undo_takes_all_back() {
    let (mut h, ids) = started("order");
    let before = places(&mut h, &ids);
    let depth = lb(&mut h).ed.undo_depth();
    let to = [(500.0, 300.0), (700.0, 300.0), (900.0, 300.0)];
    assert!(h
        .query_by_label_contains("Reposition Z3 (1 of 3)")
        .is_some());
    click(&mut h, pt(to[0].0, to[0].1));
    assert!(h
        .query_by_label_contains("Reposition Z1 (2 of 3)")
        .is_some());
    click(&mut h, pt(to[1].0, to[1].1));
    assert!(running(&h));
    click(&mut h, pt(to[2].0, to[2].1));
    assert!(!running(&h), "the last component ends the command");
    let after = places(&mut h, &ids);
    for ((p, turn), (x, y)) in after.iter().zip(to) {
        assert!(near(*p, x, y), "{p:?}");
        assert_eq!(*turn, 0.0);
    }
    assert_eq!(last_message(&h), format!("{NAME}: 3 put down"));

    let ed = &mut lb(&mut h).ed;
    assert_eq!((ed.undo_depth(), ed.undo_label()), (depth + 1, Some(NAME)));
    ed.undo();
    assert_eq!(places(&mut h, &ids), before);
    lb(&mut h).ed.redo();
    assert_eq!(places(&mut h, &ids), after);
}

#[test]
fn space_turns_the_component_on_the_cursor_alone() {
    let (mut h, ids) = started("turn");
    let view = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    h.hover_at(view.to_screen(pt(500.0, 300.0)));
    h.run();
    key(&mut h, egui::Key::Space);
    let untouched = places(&mut h, &ids);
    assert!(untouched.iter().all(|p| p.1 == 0.0), "nothing turns yet");
    click(&mut h, pt(500.0, 300.0));
    click(&mut h, pt(700.0, 300.0));
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    click(&mut h, pt(900.0, 300.0));
    let turns: Vec<f64> = places(&mut h, &ids).iter().map(|p| p.1).collect();
    assert_eq!(turns, [90.0, 0.0, 270.0]);
    let r = tr_render::board_pick::component_box(lb(&mut h).board(), ComponentId(ids[0].0));
    assert!(r.height() > r.width(), "the pad turned with it");
}

#[test]
fn escape_leaves_a_component_and_takes_the_next_one() {
    let (mut h, ids) = started("skip");
    let before = places(&mut h, &ids);
    click(&mut h, pt(500.0, 300.0));
    key(&mut h, egui::Key::Escape);
    assert!(running(&h));
    click(&mut h, pt(900.0, 300.0));
    let after = places(&mut h, &ids);
    assert_eq!(after[1], before[1]);
    assert!(near(after[0].0, 500.0, 300.0) && near(after[2].0, 900.0, 300.0));
    assert_eq!(last_message(&h), format!("{NAME}: 2 put down, 1 skipped"));
}

#[test]
fn a_right_click_ends_and_keeps_what_was_put_down() {
    let (mut h, ids) = started("end");
    let before = places(&mut h, &ids);
    let depth = lb(&mut h).ed.undo_depth();
    click(&mut h, pt(500.0, 300.0));
    right_click(&mut h);
    assert!(!running(&h));
    let after = places(&mut h, &ids);
    assert!(near(after[0].0, 500.0, 300.0));
    assert_eq!(after[1..], before[1..]);
    let said = format!("{NAME}: 1 put down, ended before the other 2");
    assert_eq!(last_message(&h), said);
    assert!(
        h.query_by_label("Component Actions ⏵").is_none(),
        "no menu opens"
    );

    // nothing put down: no undo step
    start(&mut h);
    right_click(&mut h);
    assert_eq!(lb(&mut h).ed.undo_depth(), depth + 1);
}

#[test]
fn a_locked_component_is_left_out_and_named() {
    let (mut h, _) = harness("reposition-locked");
    let ids = add_parts(&mut h, "Z", &[(60.0, 30.0); 2], Side::Top);
    let lock = |h: &mut H, i: ObjectId| {
        lb(h).ed.set_component_locked(ComponentId(i.0), true);
        h.run();
    };
    lock(&mut h, ids[0]);
    let before = places(&mut h, &ids);
    select(&mut h, &ids);
    start(&mut h);
    assert_eq!(last_message(&h), format!("{NAME}: locked, left out: Z1"));
    assert!(h
        .query_by_label_contains("Reposition Z2 (1 of 1)")
        .is_some());
    click(&mut h, pt(500.0, 300.0));
    assert!(!running(&h));
    let after = places(&mut h, &ids);
    assert_eq!(after[0], before[0]);
    assert!(near(after[1].0, 500.0, 300.0));

    // every one locked, then nothing selected: off, with the reason
    lock(&mut h, ids[1]);
    for (selection, why) in [(&ids[..], "is locked"), (&[], "select the components")] {
        select(&mut h, selection);
        open_menu(&mut h);
        assert!(h.get_by_label(NAME).accesskit_node().is_disabled());
        let refused = tr_ui::reposition::refused(lb(&mut h).board(), selection);
        assert!(refused.unwrap().contains(why));
        key(&mut h, egui::Key::Escape);
        key(&mut h, egui::Key::Escape);
    }
}

/// Undo while the command runs takes back what was put down so far; the next components make a new step.
#[test]
fn undo_in_between_starts_a_new_step() {
    let (mut h, ids) = started("undo");
    let before = places(&mut h, &ids);
    let depth = lb(&mut h).ed.undo_depth();
    click(&mut h, pt(500.0, 300.0));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(places(&mut h, &ids), before);
    assert!(running(&h));
    click(&mut h, pt(700.0, 300.0));
    // a component that is gone when its turn comes is passed over
    lb(&mut h).ed.edit_with("Other", |b| {
        b.component_mut(ComponentId(ids[2].0)).unwrap().locked = true;
    });
    h.run();
    assert!(!running(&h));
    let ed = &mut lb(&mut h).ed;
    assert_eq!(ed.undo_depth(), depth + 2);
    ed.undo();
    ed.undo();
    assert_eq!(places(&mut h, &ids), before);
}

/// Another tool takes over: the board keeps what was put down, no drag is left behind.
#[test]
fn another_tool_leaves_a_finished_step() {
    let (mut h, ids) = started("tool");
    let depth = lb(&mut h).ed.undo_depth();
    click(&mut h, pt(500.0, 300.0));
    let placed = places(&mut h, &ids);
    h.state_mut().tool = None;
    h.run();
    assert!(!lb(&mut h).ed.dragging());
    assert_eq!(places(&mut h, &ids), placed);
    assert_eq!(lb(&mut h).ed.undo_depth(), depth + 1);
}

/// On a polar grid the component faces the grid's origin, as after a drag; Space turns it from there.
#[test]
fn on_a_polar_grid_the_component_faces_the_origin() {
    let (mut h, ids) = started("polar");
    lb(&mut h).ed.edit_with("Grid", |b| {
        let mut grid = tr_model::grid::BoardGrid::local_polar("P", pt(800.0, 500.0), false);
        grid.comp = true;
        b.set_grids(vec![tr_model::grid::BoardGrid::default_global(), grid]);
    });
    h.run();
    click(&mut h, pt(900.0, 600.0));
    key(&mut h, egui::Key::Space);
    click(&mut h, pt(900.0, 600.0));
    let after = places(&mut h, &ids);
    let grids = lb(&mut h).board().grids_or_default();
    let facing = tr_model::grid::polar_rotation_at(&grids, after[0].0).unwrap();
    assert!(facing > 0.0 && facing < 90.0, "{facing}");
    assert!((after[0].1 - facing).abs() < 0.001, "{after:?}");
    assert!((after[1].1 - facing - 90.0).abs() < 0.001, "{after:?}");
}

/// The command belongs to the board it was started on: another board in front ends it, and a click there moves nothing,
/// although that board has components with the same ids.
#[test]
fn another_board_in_front_ends_the_command() {
    const TWO: &str = "Two.PcbDoc";
    let (h, dir) = harness("reposition-two");
    drop(h);
    std::fs::copy(dir.join("Demo.PcbDoc"), dir.join(TWO)).unwrap();
    let prj = dir.join("Demo.PrjPcb");
    let text = std::fs::read_to_string(&prj).unwrap();
    let doc = format!("\r\n[Document99]\r\nDocumentPath={TWO}\r\n");
    std::fs::write(&prj, text + &doc).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h: H = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let ids: Vec<ObjectId> = (lb(&mut h).board().components().iter())
        .map(|c| c.id.into())
        .collect();
    select(&mut h, &ids);
    start(&mut h);
    click(&mut h, pt(500.0, 300.0));
    let first = places(&mut h, &ids);

    let two = |h: &H| {
        let boards = &h.state().project.as_ref().unwrap().boards;
        let ed = &boards[TWO].as_ref().unwrap().ed;
        let at = |i: &ObjectId| ed.board.component(ComponentId(i.0)).unwrap().position;
        (ids.iter().map(at).collect::<Vec<_>>(), ed.undo_depth())
    };
    h.state_mut().open_document(TWO);
    h.run();
    assert!(!running(&h));
    assert_eq!(
        last_message(&h),
        format!("{NAME}: 1 put down, ended before the other 1 – another document is in front")
    );
    let before = two(&h);
    let view = h.state().project.as_ref().unwrap().views[TWO];
    let pos = view.to_screen(pt(500.0, 300.0));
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
    assert_eq!(two(&h), before);
    assert_eq!(places(&mut h, &ids), first, "what was put down stays");
}
