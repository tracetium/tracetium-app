//! The designator string of a component that lies across a track: a press on it drags the string, not the track under
//! it, and with the track selected in the list of overlapping objects the track.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_model::{ObjectId, TextRole};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

type App = Harness<'static, TracetiumApp>;

/// The sample board with the string "R1" across the free track at y = 600 mil.
fn harness(tag: &str) -> App {
    let dir = std::env::temp_dir().join(format!("tr-ui-string-track-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let id = string(&h).id;
    let ed = h.state_mut().project.as_mut().unwrap();
    let ed = ed.board_editor(DOC).unwrap();
    ed.edit_with("Move", |b| {
        b.text_mut(id).unwrap().position = Point::mil(815.0, 580.0)
    });
    h.run();
    h
}

fn board(h: &App) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board().clone()
}

fn string(h: &App) -> tr_model::Text {
    let b = board(h);
    let r1 = b.component_by_designator("R1").unwrap().id;
    let own = |t: &&tr_model::Text| t.component == Some(r1) && t.role == TextRole::Designator;
    b.texts().iter().find(own).unwrap().clone()
}

fn track(h: &App) -> tr_model::Track {
    let b = board(h);
    let free = |t: &&tr_model::Track| t.component.is_none() && t.start.y == mil(600.0);
    b.tracks().iter().find(free).unwrap().clone()
}

fn selected(h: &App) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(DOC).cloned().unwrap_or_default()
}

fn button(h: &mut App, pos: egui::Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

fn screen(h: &App, x: f64, y: f64) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(Point::mil(x, y))
}

/// Press on the string where the track runs, 100 mil up, release.
fn drag(h: &mut App) {
    let from = screen(h, 835.0, 600.0);
    let to = screen(h, 835.0, 700.0);
    h.hover_at(from);
    h.run_steps(150);
    button(h, from, true);
    for k in 1..=5 {
        h.hover_at(from + (to - from) * (k as f32 / 5.0));
        h.run();
    }
    button(h, to, false);
}

#[test]
fn a_press_on_a_string_over_a_track_drags_the_string() {
    let mut h = harness("string");
    let (s0, t0) = (string(&h), track(&h));
    drag(&mut h);
    let s1 = string(&h);
    assert!(s1.position.y > s0.position.y + mil(80.0), "{s0:?} {s1:?}");
    let t1 = track(&h);
    assert_eq!((t1.id, t1.start, t1.end), (t0.id, t0.start, t0.end));
}

#[test]
fn a_track_chosen_in_the_list_is_dragged_under_the_string() {
    let mut h = harness("track");
    let (s0, t0) = (string(&h), track(&h));
    let at = screen(&h, 835.0, 600.0);
    h.hover_at(at);
    h.run();
    button(&mut h, at, true);
    button(&mut h, at, false);
    h.get_by_label_contains("Track ").click();
    h.run();
    assert_eq!(selected(&h), [ObjectId::from(t0.id)]);
    drag(&mut h);
    assert_eq!(string(&h).position, s0.position, "the string stays");
    let b = board(&h);
    let same = |t: &tr_model::Track| (t.start, t.end) == (t0.start, t0.end);
    assert!(!b.tracks().iter().any(same), "the track was dragged");
}
