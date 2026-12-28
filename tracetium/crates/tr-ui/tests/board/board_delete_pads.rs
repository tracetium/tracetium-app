//! Deleting and cutting pads of a board whose file lists its pads by record number (QUEUE Q-518): the save was
//! refused, and with it everything else that was edited.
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

fn harness(tag: &str) -> (App, Dir) {
    let name = format!("tr-ui-delete-pads-{tag}-{}", std::process::id());
    let dir = Dir(std::env::temp_dir().join(name));
    let prj = tr_io_refeda::sample_pads::write_pad_lists_project(&dir.0).unwrap();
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

fn board(h: &App) -> Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board().clone()
}

fn select(h: &mut App, names: &[&str]) {
    let b = board(h);
    let free = b.pads().iter().filter(|p| p.component.is_none());
    let ids = free.filter(|p| names.contains(&p.name.as_str()));
    let ids: Vec<ObjectId> = ids.map(|p| p.id.into()).collect();
    assert_eq!(ids.len(), names.len());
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
    let said = h.state().messages.iter().rev().take(3);
    let said: Vec<_> = said.map(|m| m.to_string()).collect();
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(DOC), "{said:?}");
}

fn names(b: &Board) -> Vec<String> {
    b.pads().iter().map(|p| p.name.clone()).collect()
}

#[test]
fn deleted_pads_are_saved() {
    let (mut h, dir) = harness("delete");
    let all = names(&board(&h));
    let free = all[2..].to_vec();
    select(&mut h, &[&free[0]]);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Delete);
    assert_eq!(names(&board(&h)).len(), all.len() - 1);
    // back and gone again
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(names(&board(&h)), all);
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::Y);
    save(&mut h);
    let file = dir.0.join("PadLists").join(DOC);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(names(&back), [&all[..2], &free[1..]].concat());
}

#[test]
fn a_pad_that_was_cut_is_saved() {
    let (mut h, dir) = harness("cut");
    let all = names(&board(&h));
    select(&mut h, &["P2"]);
    cut(&mut h);
    assert_eq!(names(&board(&h)).len(), all.len() - 1);
    save(&mut h);
    let file = dir.0.join("PadLists").join(DOC);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert!(!names(&back).contains(&"P2".to_string()));
}

#[test]
fn on_a_board_with_an_unknown_list_the_pads_stay_and_say_why() {
    let (h, dir) = harness("unknown");
    drop(h);
    let file = dir.0.join("PadLists").join(DOC);
    let mut c = cfb::open_rw(&file).unwrap();
    c.create_storage("/SomeNewList").unwrap();
    c.create_stream("/SomeNewList/Data").unwrap();
    c.flush().unwrap();
    drop(c);
    let mut app = TracetiumApp::new();
    app.open_project(&dir.0.join("PadLists/PadLists.PrjPcb"))
        .unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let all = names(&board(&h));
    select(&mut h, &["P2"]);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Delete);
    assert_eq!(names(&board(&h)), all);
    let said = format!("{:?}", h.state().messages.last());
    assert!(said.contains("SomeNewList"), "{said}");
    cut(&mut h);
    assert_eq!(names(&board(&h)), all);
    let said = format!("{:?}", h.state().messages);
    assert!(
        said.contains("Cut: pads and components copied but left"),
        "{said}"
    );
}
