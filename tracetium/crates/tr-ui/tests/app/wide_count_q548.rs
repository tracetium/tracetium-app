//! Q-548: a board file whose header counts its Unicode texts wrong (written by an older build) is repaired by
//! File › Save, and the Messages line of the save says so; the next save says nothing. Synthetic sample project.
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
