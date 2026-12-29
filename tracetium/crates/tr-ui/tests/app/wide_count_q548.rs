//! Q-548: a board file whose header counts its Unicode texts wrong (written by an older build) is repaired by
//! File › Save, and the Messages line of the save says so; the next save says nothing. Synthetic sample project.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::{Board, BoardBuilder};
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const HEADER: &str = "/WideStrings6/Header";

/// The sample project whose board has the table of Unicode texts (one Czech text) and the header count `off` too
/// high. Returns the project file, the board file and the right count.
fn project(tag: &str, off: u32) -> (std::path::PathBuf, std::path::PathBuf, u32) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q548-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let pcb = prj.parent().unwrap().join(BOARD);
    let source = std::fs::read(&pcb).unwrap();
    let board: Board = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &source)
        .unwrap()
        .0;
    let text = (board.texts().iter())
        .find(|t| {
            t.component
                .is_none_or(|c| board.component(c).unwrap().comment == t.text)
        })
        .expect("a free text or a comment");
    let mut b = BoardBuilder::from_board(board.clone());
    b.text_mut(text.id).unwrap().text = "Řízení".to_string();
    if let Some(c) = text.component {
        b.component_mut(c).unwrap().comment = "Řízení".to_string();
    }
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &source, &pcb).unwrap();
    let right = count(&pcb);
    assert!(right > 0);
    let mut c = cfb::open_rw(&pcb).unwrap();
    let wrong = (right + off).to_le_bytes();
    std::io::Write::write_all(&mut c.create_stream(HEADER).unwrap(), &wrong).unwrap();
    c.flush().unwrap();
    drop(c);
    assert_eq!(count(&pcb), right + off);
    (prj, pcb, right)
}

/// The count in the header of the Unicode texts of the file.
fn count(pcb: &std::path::Path) -> u32 {
    let mut c = cfb::open(pcb).unwrap();
    let mut header = Vec::new();
    std::io::Read::read_to_end(&mut c.open_stream(HEADER).unwrap(), &mut header).unwrap();
    u32::from_le_bytes(header[..4].try_into().unwrap())
}

#[test]
fn file_save_repairs_a_wrong_count_of_unicode_texts_and_messages_says_so() {
    let (prj, pcb, right) = project("save", 3);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(BOARD);
    app.save_interactive(BOARD);
    let line = app.messages.last().unwrap().clone();
    assert!(line.starts_with("Saved "), "{line}");
    let said = format!(
        "The file counted its Unicode texts wrong ({} in the header, {right} in the table); \
         this save repaired the count.",
        right + 3
    );
    assert!(line.ends_with(&said), "{line}");
    assert_eq!(count(&pcb), right);
    // the file is right now: the next save has nothing to repair and says nothing about it
    app.save_interactive(BOARD);
    let line = app.messages.last().unwrap().clone();
    assert!(line.starts_with("Saved "), "{line}");
    assert!(!line.contains("Unicode"), "{line}");
    assert_eq!(count(&pcb), right);
}

type H = Harness<'static, TracetiumApp>;
const SAVE: &str = "Save  Ctrl+S";

/// The application with the board of `prj` open and in front.
fn window(prj: &std::path::Path) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn dirty(h: &H) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(BOARD)
}

/// Opens the File menu and says whether Save can be chosen.
fn save_enabled(h: &mut H) -> bool {
    h.get_by_label("File").click();
    h.run();
    !h.get_by_label(SAVE).accesskit_node().is_disabled()
}

fn saved_lines(h: &H) -> usize {
    let lines = h.state().messages.iter();
    lines.filter(|m| m.starts_with("Saved ")).count()
}

/// Ctrl+S with the pointer in the corner of the window, away from the canvas (which has the key on its own).
fn ctrl_s_away_from_the_canvas(h: &mut H) {
    h.hover_at(egui::pos2(5.0, 5.0));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
}

#[test]
fn the_file_menu_saves_an_opened_board_that_a_save_repairs() {
    let (prj, pcb, right) = project("menu", 3);
    let mut h = window(&prj);
    assert!(!dirty(&h), "opening is no edit");
    assert!(save_enabled(&mut h));
    h.get_by_label(SAVE).click();
    h.run();
    assert_eq!(count(&pcb), right);
    let line = h.state().messages.last().unwrap().clone();
    assert!(line.contains("this save repaired the count"), "{line}");
    assert!(!dirty(&h));
    assert!(!save_enabled(&mut h), "nothing is left to save");
}

#[test]
fn ctrl_s_away_from_the_canvas_saves_an_opened_board_that_a_save_repairs() {
    let (prj, pcb, right) = project("key", 3);
    let mut h = window(&prj);
    ctrl_s_away_from_the_canvas(&mut h);
    assert_eq!(count(&pcb), right);
    assert_eq!(saved_lines(&h), 1);
    ctrl_s_away_from_the_canvas(&mut h);
    assert_eq!(saved_lines(&h), 1, "nothing is left to save");
}

#[test]
fn a_right_board_without_a_change_has_nothing_to_save() {
    let (prj, pcb, right) = project("right", 0);
    let before = std::fs::read(&pcb).unwrap();
    let mut h = window(&prj);
    ctrl_s_away_from_the_canvas(&mut h);
    assert_eq!(saved_lines(&h), 0);
    assert!(!save_enabled(&mut h));
    assert_eq!(count(&pcb), right);
    assert_eq!(std::fs::read(&pcb).unwrap(), before);
}

/// The other error of an earlier version: zeros as the second place of every text (Q-137).
#[test]
fn the_file_menu_saves_an_opened_board_whose_texts_have_a_zero_place() {
    let (prj, pcb, _) = project("place", 0);
    let texts = |file: &std::path::Path| {
        let mut d = Vec::new();
        let mut c = cfb::open(file).unwrap();
        std::io::Read::read_to_end(&mut c.open_stream("/Texts6/Data").unwrap(), &mut d).unwrap();
        d
    };
    let good = texts(&pcb);
    // the second place of the first record: type byte, length, 232 bytes of geometry
    let at = 5 + 232;
    assert_eq!(good[at..at + 8], [0, 0, 0, 0x80, 0, 0, 0, 0x80]);
    let mut old = good.clone();
    old[at..at + 8].fill(0);
    old[at + 12..at + 20].fill(0); // the alignment point the same writer left at zero
    let mut c = cfb::open_rw(&pcb).unwrap();
    std::io::Write::write_all(&mut c.create_stream("/Texts6/Data").unwrap(), &old).unwrap();
    c.flush().unwrap();
    drop(c);
    let mut h = window(&prj);
    assert!(!dirty(&h));
    assert!(save_enabled(&mut h));
    h.get_by_label(SAVE).click();
    h.run();
    assert_eq!(texts(&pcb), good);
    assert!(!save_enabled(&mut h), "nothing is left to save");
}

#[test]
fn save_copy_as_says_that_it_repaired_the_count_of_the_copy() {
    let (prj, pcb, right) = project("copy", 3);
    let before = std::fs::read(&pcb).unwrap();
    let copy = pcb.with_file_name("Copy.PcbDoc");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(BOARD);
    let p = app.project.as_mut().unwrap();
    let line = p.save_copy_as(BOARD, &copy).unwrap();
    assert!(line.contains("this save repaired the count"), "{line}");
    assert_eq!(count(&copy), right);
    assert_eq!(std::fs::read(&pcb).unwrap(), before);
}
