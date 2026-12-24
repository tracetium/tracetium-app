//! QUEUE Q-344: Alt held while objects are dragged on a board keeps the move on one axis, as it already does while a
//! pad or a via is placed. The axis is the direction of the first movement after Alt goes down; releasing Alt frees
//! the move, pressing it again starts from where the objects are then. Parts, free objects, a locked part that follows
//! the pointer and a pasted copy behave the same; the move is one undo step and is saved.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const NONE: egui::Modifiers = egui::Modifiers::NONE;
const ALT: egui::Modifiers = egui::Modifiers::ALT;

type App = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-alt-drag-{tag}-{}-{:?}",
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

fn board(h: &App) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn editor(h: &mut App) -> &mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn at(h: &App, q: Point) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(q)
}

/// One frame that carries the modifiers and the event together, as the desktop window does while a key is held
/// (`Harness::event` would give every event a frame of its own).
fn frame(h: &mut App, mods: egui::Modifiers, event: Option<egui::Event>) {
    let input = h.input_mut();
    input.events.push(egui::Event::ModifiersChanged(mods));
    input.events.extend(event);
    h.step();
}

/// How far the objects under the pointer are moved right now: during a drag the board itself still has them at the
/// start, the canvas draws them shifted.
fn moved(h: &mut App) -> Point {
    let state = editor(h).drag_state();
    state.expect("a drag is in progress").1
}

fn button(h: &mut App, q: Point, pressed: bool, modifiers: egui::Modifiers) {
    let e = egui::Event::PointerButton {
        pos: at(h, q),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    frame(h, modifiers, Some(e));
}

fn go(h: &mut App, from: Point, to: Point, mods: egui::Modifiers) {
    for k in 1..=10 {
        let q = Point::new(
            from.x + (to.x - from.x) * k / 10,
            from.y + (to.y - from.y) * k / 10,
        );
        let e = egui::Event::PointerMoved(at(h, q));
        frame(h, mods, Some(e));
    }
}

fn grab(h: &mut App, q: Point, mods: egui::Modifiers) {
    let e = egui::Event::PointerMoved(at(h, q));
    frame(h, mods, Some(e));
    for _ in 0..150 {
        frame(h, mods, None);
    }
    button(h, q, true, mods);
}

fn drop_(h: &mut App, q: Point, mods: egui::Modifiers) {
    button(h, q, false, mods);
    frame(h, NONE, None);
    h.run();
}

/// Press at the first point, through the others, release at the last one – the modifiers held all the way.
fn drag(h: &mut App, path: &[Point], mods: egui::Modifiers) {
    grab(h, path[0], mods);
    for w in path.windows(2) {
        go(h, w[0], w[1], mods);
    }
    drop_(h, path[path.len() - 1], mods);
}

fn r1(h: &App) -> tr_model::Component {
    let b = board(h);
    let c = b.components().iter().find(|c| c.designator == "R1");
    c.unwrap().clone()
}

fn key(h: &mut App, mods: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(mods, k);
    h.run();
}

fn save(h: &mut App) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
}

const R1_PAD: (f64, f64) = (570.0, 600.0);

#[test]
fn alt_drag_of_a_part_keeps_its_row_or_column_in_one_undo_step_and_is_saved() {
    let (mut h, dir) = harness("part");
    let (p0, d0) = (r1(&h).position, editor(&mut h).undo_depth());
    let from = p(R1_PAD.0, R1_PAD.1);
    // first to the left, then far up: still on its row
    drag(&mut h, &[from, p(470.0, 610.0), p(370.0, 850.0)], ALT);
    let p1 = r1(&h).position;
    assert_eq!(p1.y, p0.y, "the row is kept");
    assert!((p1.x - p0.x + mil(200.0)).abs() <= mm(0.1), "{p0:?} {p1:?}");
    assert_eq!(editor(&mut h).undo_depth(), d0 + 1, "one undo step");
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(r1(&h).position, p0, "Undo");
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::Y);
    assert_eq!(r1(&h).position, p1, "Redo");
    // first up, then far right: on its column. Alt was up in between, so the axis is picked anew
    let from = p(R1_PAD.0 - 200.0, R1_PAD.1);
    drag(&mut h, &[from, p(380.0, 700.0), p(600.0, 800.0)], ALT);
    let p2 = r1(&h).position;
    assert_eq!(p2.x, p1.x, "the column is kept");
    assert!((p2.y - p1.y - mil(200.0)).abs() <= mm(0.1), "{p1:?} {p2:?}");
    save(&mut h);
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &bytes).unwrap();
    let c = back.components().iter().find(|c| c.designator == "R1");
    assert_eq!(c.unwrap().position, p2, "saved");
}

#[test]
fn a_drag_without_alt_moves_both_ways() {
    let (mut h, _dir) = harness("free");
    let p0 = r1(&h).position;
    let from = p(R1_PAD.0, R1_PAD.1);
    drag(&mut h, &[from, p(670.0, 610.0), p(770.0, 850.0)], NONE);
    let d = r1(&h).position - p0;
    assert!(d.x > mil(190.0) && d.y > mil(240.0), "{d:?}");
}

#[test]
fn alt_pressed_on_the_way_keeps_the_row_reached_and_releasing_it_frees_the_move() {
    let (mut h, _dir) = harness("midway");
    let p0 = r1(&h).position;
    let from = p(R1_PAD.0, R1_PAD.1);
    let near = |a: i64, want: f64| (a - mil(want)).abs() <= mm(0.1);
    grab(&mut h, from, NONE);
    go(&mut h, from, p(620.0, 700.0), NONE);
    let row = moved(&mut h);
    assert!(near(row.x, 50.0) && near(row.y, 100.0), "{row:?}");
    // Alt down here: to the right, then down
    go(&mut h, p(620.0, 700.0), p(720.0, 710.0), ALT);
    go(&mut h, p(720.0, 710.0), p(770.0, 500.0), ALT);
    let on_row = moved(&mut h);
    assert_eq!(on_row.y, row.y, "the row where Alt went down");
    assert!(near(on_row.x, 200.0), "{on_row:?}");
    // Alt up: the part is at the pointer again
    go(&mut h, p(770.0, 500.0), p(770.0, 550.0), NONE);
    let free = moved(&mut h);
    assert!(near(free.x, 200.0) && near(free.y, -50.0), "{free:?}");
    // Alt again, this time upwards: the column reached now
    go(&mut h, p(770.0, 550.0), p(775.0, 700.0), ALT);
    go(&mut h, p(775.0, 700.0), p(900.0, 750.0), ALT);
    drop_(&mut h, p(900.0, 750.0), ALT);
    let end = r1(&h).position - p0;
    assert_eq!(end.x, free.x, "the column where Alt went down again");
    assert!(near(end.y, 150.0), "{end:?}");
}

#[test]
fn alt_released_together_with_the_button_does_not_move_the_part_off_the_axis() {
    let (mut h, _dir) = harness("release");
    let p0 = r1(&h).position;
    let (from, to) = (p(R1_PAD.0, R1_PAD.1), p(770.0, 650.0));
    grab(&mut h, from, ALT);
    go(&mut h, from, to, ALT);
    drop_(&mut h, to, NONE);
    assert_eq!(r1(&h).position.y, p0.y);
}

#[test]
fn escape_cancels_an_alt_drag_and_the_next_one_picks_its_own_axis() {
    let (mut h, _dir) = harness("esc");
    let (p0, d0) = (r1(&h).position, editor(&mut h).undo_depth());
    let from = p(R1_PAD.0, R1_PAD.1);
    grab(&mut h, from, ALT);
    go(&mut h, from, p(770.0, 610.0), ALT);
    assert!(moved(&mut h).x > mil(190.0));
    let esc = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: ALT,
    };
    frame(&mut h, ALT, Some(esc));
    assert!(!editor(&mut h).dragging(), "Esc ends the drag");
    assert_eq!(r1(&h).position, p0, "the part is where it was");
    button(&mut h, p(770.0, 610.0), false, ALT);
    assert_eq!(editor(&mut h).undo_depth(), d0, "no undo step");
    // Alt stays down: the next drag goes up
    drag(&mut h, &[from, p(580.0, 700.0), p(700.0, 800.0)], ALT);
    let p1 = r1(&h).position;
    assert_eq!(p1.x, p0.x);
    assert!(p1.y > p0.y + mil(190.0), "{p1:?}");
}

#[test]
fn alt_drag_keeps_the_axis_of_a_free_pad_and_with_ctrl_of_a_free_track() {
    let (mut h, _dir) = harness("objects");
    let pad = |h: &App| {
        let b = board(h);
        let q = b
            .pads()
            .iter()
            .find(|q| q.component.is_none() && q.name == "1");
        q.unwrap().position
    };
    let a0 = pad(&h);
    drag(&mut h, &[a0, a0 + p(5.0, 60.0), a0 + p(150.0, 100.0)], ALT);
    let a1 = pad(&h);
    assert_eq!(a1.x, a0.x, "the pad keeps its column");
    assert!(a1.y > a0.y + mil(90.0), "{a0:?} {a1:?}");
    // Ctrl moves a single track as it is (without Ctrl the router slides it); Alt keeps its row
    let track = |h: &App| {
        let b = board(h);
        let t = b.tracks().iter().find(|t| t.component.is_none());
        t.unwrap().clone()
    };
    let t0 = track(&h);
    let ctrl_alt = egui::Modifiers::COMMAND | ALT;
    let from = p(815.0, 600.0);
    drag(&mut h, &[from, p(900.0, 605.0), p(950.0, 700.0)], ctrl_alt);
    let t1 = track(&h);
    assert_eq!(t1.id, t0.id);
    assert_eq!((t1.start.y, t1.end.y), (t0.start.y, t0.end.y));
    assert!(t1.start.x > t0.start.x + mil(130.0), "{t0:?} {t1:?}");
}

#[test]
fn a_locked_part_that_follows_the_pointer_keeps_the_axis_too() {
    let (mut h, _dir) = harness("locked");
    let id = r1(&h).id;
    let p0 = r1(&h).position;
    assert!(editor(&mut h).set_component_locked(id, true));
    let (from, to) = (p(R1_PAD.0, R1_PAD.1), p(770.0, 700.0));
    drag(&mut h, &[from, to], NONE);
    h.get_by_label("Yes").click();
    h.run();
    // the pointer is somewhere on the way; Alt goes down after the part reached it
    go(&mut h, from, p(600.0, 600.0), NONE);
    let row = moved(&mut h);
    assert!(row.x > mil(20.0), "the part follows the pointer: {row:?}");
    go(&mut h, p(600.0, 600.0), p(700.0, 610.0), ALT);
    go(&mut h, p(700.0, 610.0), to, ALT);
    button(&mut h, to, true, ALT);
    drop_(&mut h, to, ALT);
    let end = r1(&h).position - p0;
    assert_eq!(end.y, row.y, "dropped on its row");
    assert!(end.x > row.x + mil(150.0), "{row:?} {end:?}");
}

#[test]
fn a_pasted_copy_is_placed_on_the_axis_the_preview_shows() {
    let (mut h, _dir) = harness("paste");
    let free = |h: &App| -> Vec<tr_model::Track> {
        let b = board(h);
        let t = b.tracks().iter().filter(|t| t.component.is_none());
        t.cloned().collect()
    };
    let before = free(&h);
    let from = p(815.0, 600.0);
    grab(&mut h, from, NONE);
    drop_(&mut h, from, NONE);
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::C);
    let e = egui::Event::PointerMoved(at(&h, p(700.0, 800.0)));
    frame(&mut h, NONE, Some(e));
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::V);
    let copy = |h: &App| {
        let new: Vec<_> = free(h)
            .into_iter()
            .filter(|t| before.iter().all(|o| o.id != t.id))
            .collect();
        assert_eq!(new.len(), 1);
        new[0].start
    };
    let (c0, m0) = (copy(&h), moved(&mut h));
    let to = p(900.0, 900.0);
    go(&mut h, p(700.0, 800.0), p(800.0, 805.0), ALT);
    go(&mut h, p(800.0, 805.0), to, ALT);
    let shown = moved(&mut h);
    assert_eq!(shown.y, m0.y, "the floating copy stays on its row");
    assert!(shown.x > m0.x + mil(180.0), "{m0:?} {shown:?}");
    button(&mut h, to, true, ALT);
    drop_(&mut h, to, ALT);
    assert_eq!(copy(&h), c0 + shown, "placed where it was shown");
}
