//! QUEUE Q-293: a drag of a part on a sheet stretches the wires on its pins; with Ctrl held when the drag starts only
//! the part moves and the wires stay. Ctrl + click without a move still adds to the selection. One undo step, saved.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";
const NONE: egui::Modifiers = egui::Modifiers::NONE;
const CTRL: egui::Modifiers = egui::Modifiers::COMMAND;
/// On the body of R1.
const R1: (f64, f64) = (3000.0, 3050.0);

type App = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-ctrl-drag-{tag}-{}-{:?}",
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
    Point::new(mil(x), mil(y))
}

fn at(h: &App, q: (f64, f64)) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(p(q.0, q.1))
}

fn of_kind(h: &App, k: SchKind) -> Vec<SchObject> {
    let ed = h.state().project.as_ref().unwrap().sheets[DOC].as_ref();
    let all = ed.unwrap().sheet.of_kind(k).filter(|o| !o.deleted);
    all.cloned().collect()
}

fn part(h: &App) -> (Point, u8) {
    let c = &of_kind(h, SchKind::Component)[0];
    (c.location, c.orientation)
}

fn wires(h: &App) -> Vec<Vec<Point>> {
    let w = of_kind(h, SchKind::Wire);
    w.into_iter().map(|w| w.points).collect()
}

fn selected(h: &App) -> usize {
    let s = &h.state().project.as_ref().unwrap().selection;
    s.get(DOC).map_or(0, |s| s.len())
}

/// One frame with the modifiers and the event together, as the desktop window sends them.
fn frame(h: &mut App, mods: egui::Modifiers, event: Option<egui::Event>) {
    let input = h.input_mut();
    input.events.push(egui::Event::ModifiersChanged(mods));
    input.events.extend(event);
    h.step();
}

fn button(h: &mut App, q: (f64, f64), pressed: bool, modifiers: egui::Modifiers) {
    let e = egui::Event::PointerButton {
        pos: at(h, q),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    frame(h, modifiers, Some(e));
}

fn go(h: &mut App, a: (f64, f64), b: (f64, f64), mods: egui::Modifiers) {
    for k in 1..=10 {
        let t = f64::from(k) / 10.0;
        let q = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let e = egui::Event::PointerMoved(at(h, q));
        frame(h, mods, Some(e));
    }
}

fn grab(h: &mut App, q: (f64, f64), mods: egui::Modifiers) {
    let e = egui::Event::PointerMoved(at(h, q));
    frame(h, mods, Some(e));
    for _ in 0..150 {
        frame(h, mods, None);
    }
    button(h, q, true, mods);
}

fn release(h: &mut App, q: (f64, f64), mods: egui::Modifiers) {
    button(h, q, false, mods);
    frame(h, NONE, None);
    h.run();
}

fn drag(h: &mut App, a: (f64, f64), b: (f64, f64), mods: egui::Modifiers) {
    grab(h, a, mods);
    go(h, a, b, mods);
    release(h, b, mods);
}

fn key(h: &mut App, mods: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(mods, k);
    h.run();
}

#[test]
fn ctrl_drag_moves_the_part_alone_in_one_undo_step_and_is_saved() {
    let (mut h, dir) = harness("part");
    let (c0, w0) = (part(&h), wires(&h));
    let pins0 = of_kind(&h, SchKind::Pin);
    drag(&mut h, R1, (3500.0, 3250.0), CTRL);
    let c1 = part(&h);
    assert_eq!(c1.0, c0.0 + p(500.0, 200.0), "the part moved");
    for (a, b) in pins0.iter().zip(of_kind(&h, SchKind::Pin)) {
        assert_eq!(b.pin_end(), a.pin_end() + p(500.0, 200.0), "with its pins");
    }
    assert_eq!(wires(&h), w0, "the wires stay");
    key(&mut h, CTRL, egui::Key::Z);
    assert_eq!((part(&h), wires(&h)), (c0, w0.clone()), "one undo step");
    key(&mut h, CTRL, egui::Key::Y);
    assert_eq!((part(&h), wires(&h)), (c1, w0.clone()), "Redo");
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let c = back.of_kind(SchKind::Component).next().unwrap();
    assert_eq!(c.location, c1.0, "saved");
    let saved = back.of_kind(SchKind::Wire).map(|w| w.points.clone());
    assert_eq!(saved.collect::<Vec<_>>(), w0, "the saved wires too");
}

#[test]
fn a_drag_without_ctrl_stretches_the_wires_also_when_ctrl_goes_down_on_the_way() {
    let (mut h, _dir) = harness("plain");
    let w0 = wires(&h);
    grab(&mut h, R1, NONE);
    go(&mut h, R1, (3300.0, 3050.0), NONE);
    go(&mut h, (3300.0, 3050.0), (3500.0, 3050.0), CTRL);
    release(&mut h, (3500.0, 3050.0), CTRL);
    assert_ne!(wires(&h), w0, "the wires follow the pins");
    let ends: Vec<Point> = wires(&h).into_iter().flatten().collect();
    for pin in of_kind(&h, SchKind::Pin) {
        assert!(ends.contains(&pin.pin_end()), "{:?}", pin.pin_end());
    }
}

#[test]
fn ctrl_click_still_adds_to_the_selection_and_moves_nothing() {
    let (mut h, _dir) = harness("click");
    let (c0, w0) = (part(&h), wires(&h));
    let note = (7000.0, 3400.0);
    for (q, mods, n) in [
        (R1, NONE, 1),
        (note, CTRL, 2),
        (note, CTRL, 1),
        (note, CTRL, 2),
    ] {
        grab(&mut h, q, mods);
        release(&mut h, q, mods);
        assert_eq!(selected(&h), n, "click at {q:?}");
        // no double click
        h.run_steps(150);
    }
    assert_eq!((part(&h), wires(&h)), (c0, w0.clone()));
    // a Ctrl drag of one of the two moves both, without the wires
    let at0 = of_kind(&h, SchKind::TextFrame)[0].location;
    drag(&mut h, R1, (3500.0, 3050.0), CTRL);
    assert_eq!(selected(&h), 2, "the selection stays");
    assert_eq!(part(&h).0, c0.0 + p(500.0, 0.0));
    let at1 = of_kind(&h, SchKind::TextFrame)[0].location;
    assert_eq!(at1, at0 + p(500.0, 0.0));
    assert_eq!(wires(&h), w0);
}

#[test]
fn a_turn_during_a_ctrl_drag_leaves_the_wires_too_and_escape_puts_all_back() {
    let (mut h, _dir) = harness("turn");
    let (c0, w0) = (part(&h), wires(&h));
    grab(&mut h, R1, CTRL);
    go(&mut h, R1, (3500.0, 3050.0), CTRL);
    // Ctrl up, Space turns the part, on to the right
    let key_down = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: NONE,
    };
    frame(&mut h, NONE, Some(key_down(egui::Key::Space)));
    go(&mut h, (3500.0, 3050.0), (4000.0, 3050.0), NONE);
    let c1 = part(&h);
    assert_ne!(c1.1, c0.1, "turned");
    assert!(c1.0.x > c0.0.x + mil(800.0), "moved on: {c1:?}");
    assert_eq!(wires(&h), w0, "the wires stay after the turn");
    frame(&mut h, NONE, Some(key_down(egui::Key::Escape)));
    release(&mut h, (4000.0, 3050.0), NONE);
    assert_eq!((part(&h), wires(&h)), (c0, w0));
}
