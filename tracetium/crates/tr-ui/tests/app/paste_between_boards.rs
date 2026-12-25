//! Components copied on one board and pasted on another one with Ctrl+C / Ctrl+V: the other board is saved and reads
//! back the same, also with another number of copper layers; what cannot be stored there is refused before the paste;
//! a refused save leaves the file as it was. Synthetic boards.
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_model::units::{mil, Point};
use tr_model::{Board, Component, ComponentId, ObjectId};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const BOARD: &str = "Demo.PcbDoc";

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-between-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The sample project open in the window, and the path of a second one whose board is empty and has the inner copper
/// layers `inner`.
fn harness(tag: &str, inner: &[u8]) -> (H, PathBuf) {
    let first = tr_io_refeda::sample::write_sample_project(&folder(tag)).unwrap();
    let other = tr_io_refeda::sample::write_sample_project(&folder(&format!("{tag}-other")));
    let other = other.unwrap();
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes_of((4000.0, 3000.0), inner, &[]).unwrap();
    std::fs::write(other.with_file_name(BOARD), blank).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&first).unwrap();
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(8);
    (h, other)
}

fn open(h: &mut H, project: &std::path::Path) {
    h.state_mut().open_project(project).unwrap();
    h.state_mut().open_document(BOARD);
    h.run_steps(8);
    h.state_mut().messages.clear();
}

fn editor(h: &mut H) -> &mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap()
}

fn at(h: &H, x: f64, y: f64) -> egui::Pos2 {
    let v = h.state().project.as_ref().unwrap().views[BOARD];
    v.to_screen(Point::new(mil(x), mil(y)))
}

fn click(h: &mut H, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(4);
}

fn ctrl(h: &mut H, pos: egui::Pos2, key: egui::Key) {
    h.hover_at(pos);
    h.run_steps(4);
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(4);
}

/// Ctrl+C on the components `ids`, with their first one's place as the reference point.
fn copy(h: &mut H, ids: &[ComponentId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ids: Vec<ObjectId> = ids.iter().map(|c| (*c).into()).collect();
    p.board_selection.insert(BOARD.into(), ids);
    h.run_steps(4);
    let pos = at(h, 600.0, 600.0);
    ctrl(h, pos, egui::Key::C);
    click(h, pos);
    let clip = &h.state().board_clipboard;
    assert!(!clip.components.is_empty(), "{:?}", h.state().messages);
}

fn paste(h: &mut H, x: f64, y: f64) {
    let pos = at(h, x, y);
    ctrl(h, pos, egui::Key::V);
    click(h, pos);
}

/// Save the open board; the file read again, or the last message when it was not saved.
fn save(h: &mut H) -> Result<Board, String> {
    h.state_mut().save_interactive(BOARD);
    let app = h.state();
    let p = app.project.as_ref().unwrap();
    if p.is_dirty(BOARD) {
        return Err(app.messages.last().cloned().unwrap_or_default());
    }
    let bytes = std::fs::read(p.resolve(BOARD)).unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &bytes).unwrap();
    Ok(b)
}

/// Every pad, track, arc, text and body of the component relative to its place, in steps of 0.001 mil: a part turned by
/// an odd angle is rounded to the grid of the file once more on its way.
fn shape(b: &Board, c: &Component) -> Vec<String> {
    let parts = b.component_parts(c.id);
    let rel = |p: Point| {
        let r = |v: i64| (v as f64 / mil(0.001) as f64).round() as i64;
        (r(p.x - c.position.x), r(p.y - c.position.y))
    };
    let last = b.stackup().copper_count() - 1;
    let layer = |l: tr_model::Layer| match l {
        tr_model::Layer::Copper(0) => "top".to_string(),
        tr_model::Layer::Copper(k) if k == last => "bottom".to_string(),
        l => format!("{l:?}"),
    };
    let mut v: Vec<String> = Vec::new();
    v.extend((parts.pads.iter()).map(|p| {
        let stack = match &p.stack {
            tr_model::PadStack::Smd { layer: l, .. } => layer(*l),
            tr_model::PadStack::Through { .. } => "through".into(),
        };
        format!(
            "pad {} {:?} {:.3} {stack}",
            p.name,
            rel(p.position),
            p.rotation
        )
    }));
    v.extend((parts.tracks.iter()).map(|t| {
        format!(
            "track {} {:?} {:?} {}",
            layer(t.layer),
            rel(t.start),
            rel(t.end),
            t.width
        )
    }));
    let texts = parts
        .texts
        .iter()
        .filter(|t| t.role != tr_model::TextRole::Designator);
    v.extend(texts.map(|t| format!("text {:?} {} {:?}", t.role, t.text, rel(t.position))));
    v.push(format!("{:?} {:.3}", c.side, c.rotation));
    v.push(format!(
        "{} arcs, {} bodies",
        parts.arcs.len(),
        parts.bodies.len()
    ));
    v.sort();
    v
}

fn components(b: &Board) -> Vec<Component> {
    b.components().iter().cloned().collect()
}

fn round_trip(tag: &str, inner: &[u8]) {
    let (mut h, other) = harness(tag, inner);
    let ids: Vec<ComponentId> = (editor(&mut h).board.components().iter())
        .map(|c| c.id)
        .collect();
    // not as in the file: turned and on the other side, and not saved
    let last = *ids.last().unwrap();
    editor(&mut h).edit_with("Turn", |b| {
        let at = b.board().component(last).unwrap().position;
        b.rotate_component(last, at, 90.0);
        b.flip_component(last, at.x);
    });
    h.run_steps(4);
    let board = editor(&mut h).board.clone();
    let before: Vec<_> = components(&board)
        .iter()
        .map(|c| shape(&board, c))
        .collect();
    copy(&mut h, &ids);
    // what happens to the first board after the copy does not matter, nor that it is closed
    editor(&mut h).edit_with("Remove", |b| {
        b.remove(last);
    });
    h.state_mut().save_interactive(BOARD);
    open(&mut h, &other);
    paste(&mut h, 1200.0, 1200.0);
    paste(&mut h, 2600.0, 1200.0);
    let pasted = editor(&mut h).board.clone();
    assert_eq!(
        components(&pasted).len(),
        2 * ids.len(),
        "{:?}",
        h.state().messages
    );
    let saved = save(&mut h).unwrap();
    for b in [&pasted, &saved] {
        let shapes: Vec<_> = components(b).iter().map(|c| shape(b, c)).collect();
        assert_eq!(shapes[..ids.len()], before[..]);
        assert_eq!(shapes[ids.len()..], before[..]);
    }
    // and again onto the saved board
    paste(&mut h, 1200.0, 2300.0);
    assert_eq!(components(&save(&mut h).unwrap()).len(), 3 * ids.len());
}

#[test]
fn components_of_another_board_are_pasted_and_saved() {
    round_trip("two", &[]);
}

#[test]
fn a_board_with_more_copper_layers_takes_them_too() {
    round_trip("four", &[2, 3]);
}

#[test]
fn a_component_that_cannot_be_stored_there_is_not_pasted() {
    let (mut h, other) = harness("refused", &[]);
    let id = editor(&mut h).board.components().iter().next().unwrap().id;
    copy(&mut h, &[id]);
    // the file of the first board could not be read when it was copied
    let clip = &mut h.state_mut().board_clipboard;
    let origin = clip.origin.as_mut().unwrap();
    origin.source = Some(std::sync::Arc::new(tr_edit::ClipSource {
        board: origin.source.as_ref().unwrap().board.clone(),
        file: Err("Demo.PcbDoc cannot be read".into()),
        taken: Default::default(),
    }));
    open(&mut h, &other);
    paste(&mut h, 1200.0, 1200.0);
    assert!(components(&editor(&mut h).board).is_empty());
    assert_eq!(editor(&mut h).undo_depth(), 0);
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Paste: nothing pasted – Demo.PcbDoc cannot be read"
    );
}

/// Without the records of its footprint a component cannot be written: the file must stay byte for byte.
#[test]
fn a_refused_save_leaves_the_file_as_it_was() {
    let (mut h, other) = harness("untouched", &[]);
    let id = editor(&mut h).board.components().iter().next().unwrap().id;
    copy(&mut h, &[id]);
    h.state_mut().board_clipboard.origin = None;
    open(&mut h, &other);
    let file = other.with_file_name(BOARD);
    let before = std::fs::read(&file).unwrap();
    paste(&mut h, 1200.0, 1200.0);
    assert_eq!(components(&editor(&mut h).board).len(), 1);
    let why = save(&mut h).unwrap_err();
    assert!(why.contains("Not saved"), "{why}");
    assert!(std::fs::read(&file).unwrap() == before, "the file changed");
    let left: Vec<_> = std::fs::read_dir(other.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("Demo.PcbDoc") && n != BOARD)
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
