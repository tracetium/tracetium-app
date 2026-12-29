//! Deleting and cutting whole components on a board: the window refused both, so a board could not be laid out again.
use egui_kittest::Harness;
use tr_model::{Board, ObjectId};
use tr_ui::TracetiumApp;

const DOC: &str = "PadLists.PcbDoc";

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type App = Harness<'static, TracetiumApp>;

fn open(dir: &Dir) -> App {
    let mut app = TracetiumApp::new();
    app.open_project(&dir.0.join("PadLists/PadLists.PrjPcb"))
        .unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn project(tag: &str) -> Dir {
    let name = format!("tr-ui-delete-component-{tag}-{}", std::process::id());
    let dir = Dir(std::env::temp_dir().join(name));
    tr_io_refeda::sample_pads::write_pad_lists_project(&dir.0).unwrap();
    dir
}

fn board(h: &App) -> Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board().clone()
}

fn saved(dir: &Dir) -> Board {
    let file = dir.0.join("PadLists").join(DOC);
    tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap().0
}

/// R1 with its pads and texts, as a selection rectangle takes them.
fn select_r1(h: &mut App) {
    let b = board(h);
    let r1 = b.components().iter().find(|c| c.designator == "R1");
    let r1 = r1.unwrap().id;
    let mut ids: Vec<ObjectId> = vec![r1.into()];
    let texts = b.texts().iter().filter(|t| t.component == Some(r1));
    ids.extend(texts.map(|t| ObjectId::from(t.id)));
    assert!(ids.len() > 1);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids);
    let at = h.ctx.content_rect().center();
    h.hover_at(at);
    h.run();
}

fn press(h: &mut App, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

/// Ctrl+X, then a click for the reference point.
fn cut(h: &mut App) {
    h.event(egui::Event::Cut);
    h.run();
    let pos = h.ctx.content_rect().center();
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

fn save(h: &mut App) {
    press(h, egui::Modifiers::COMMAND, egui::Key::S);
    let said = format!("{:?}", h.state().messages.iter().rev().take(3));
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(DOC), "{said}");
}

/// Components, pads and free tracks.
fn counts(b: &Board) -> [usize; 3] {
    let free = b.tracks().iter().filter(|t| t.component.is_none());
    [b.components().len(), b.pads().len(), free.count()]
}

#[test]
fn a_deleted_component_is_gone_from_the_saved_board() {
    let dir = project("delete");
    let mut h = open(&dir);
    let ed = h.state_mut().project.as_mut().unwrap().board_editor(DOC);
    ed.unwrap()
        .edit_with("Class", |b| b.add_to_component_class("PARTS", "R1"));
    let before = board(&h);
    let [parts, pads, tracks] = counts(&before);
    let said = h.state().messages.len();
    select_r1(&mut h);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Delete);
    let gone = [parts - 1, pads - 2, tracks];
    assert_eq!(counts(&board(&h)), gone);
    assert_eq!(board(&h).component_classes_of("R1").count(), 0);
    let new = &h.state().messages[said..];
    assert!(!format!("{new:?}").contains("kept"), "{new:?}");
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(counts(&board(&h)), counts(&before));
    assert!(board(&h).component_classes_of("R1").any(|c| c == "PARTS"));
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::Y);
    save(&mut h);
    let back = saved(&dir);
    assert_eq!(counts(&back), gone);
    assert_eq!(back.component_classes_of("R1").count(), 0);
}

#[test]
fn a_component_that_was_cut_can_be_pasted_and_saved() {
    let dir = project("cut");
    let mut h = open(&dir);
    let before = counts(&board(&h));
    select_r1(&mut h);
    cut(&mut h);
    let [parts, pads, tracks] = before;
    assert_eq!(counts(&board(&h)), [parts - 1, pads - 2, tracks]);
    h.event(egui::Event::Paste(String::new()));
    h.run();
    assert_eq!(counts(&board(&h)), before);
    save(&mut h);
    let back = saved(&dir);
    assert_eq!(counts(&back), before);
    // the pasted copy counts on from the cut component
    let names: Vec<_> = (back.components().iter())
        .map(|c| c.designator.as_str())
        .collect();
    assert_eq!(names, ["MH1", "R2"]);
}

#[test]
fn on_a_board_with_an_unknown_list_the_component_stays_and_says_why() {
    let dir = project("unknown");
    let mut c = cfb::open_rw(dir.0.join("PadLists").join(DOC)).unwrap();
    c.create_storage("/SomeNewList").unwrap();
    c.create_stream("/SomeNewList/Data").unwrap();
    c.flush().unwrap();
    drop(c);
    let mut h = open(&dir);
    let before = counts(&board(&h));
    select_r1(&mut h);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Delete);
    assert_eq!(counts(&board(&h)), before);
    let said = format!("{:?}", h.state().messages.last());
    assert!(said.contains("SomeNewList"), "{said}");
}
