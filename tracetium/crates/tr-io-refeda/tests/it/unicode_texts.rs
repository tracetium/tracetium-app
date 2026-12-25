//! Texts with characters outside Latin-1 on a board without the table of Unicode texts, as every board made here is
//! until its first save in RefEDA. The table has the form of the boards RefEDA saves: entries 0, 1, 2 … in the order of
//! the text records, the index of its entry in every record, the number of entries in the header.
use crate::pad_via_mask_records::streams;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, ComponentId, Layer, Point, Side, Text, TextId};

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("tr_unicode_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn sample(dir: &Dir) -> Vec<u8> {
    let path = dir.0.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    std::fs::read(path).unwrap()
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("t", bytes).unwrap().0
}

fn save(dir: &Dir, edited: &Board, source: &[u8]) -> Vec<u8> {
    let path = dir.0.join("saved.PcbDoc");
    write_pcbdoc(edited, source, &path).unwrap();
    std::fs::read(path).unwrap()
}

fn strings(b: &Board) -> Vec<String> {
    b.texts().iter().map(|t| t.text.clone()).collect()
}

/// The string of a text changed; the comment of a component changes with its text.
fn with_text(board: &Board, id: TextId, text: &str) -> Board {
    let mut b = BoardBuilder::from_board(board.clone());
    b.text_mut(id).unwrap().text = text.to_string();
    if let Some(c) = board.texts().get(id).unwrap().component {
        b.component_mut(c).unwrap().comment = text.to_string();
    }
    b.build()
}

/// The free texts of the board and the comments of its components.
fn free_texts_and_comments(b: &Board) -> Vec<TextId> {
    let is_comment = |t: &Text, c: ComponentId| b.component(c).unwrap().comment == t.text;
    (b.texts().iter())
        .filter(|t| t.component.is_none_or(|c| is_comment(t, c)))
        .map(|t| t.id)
        .collect()
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

/// The table read without the code of the crate: (index, text) of every entry, in the order of the file.
fn table(file: &[u8]) -> Vec<(u32, String)> {
    let d = &streams(file)["/WideStrings6/Data"];
    let (mut at, mut out) = (0, Vec::new());
    while at < d.len() {
        let len = match u32_at(d, at + 4) as usize {
            2 => 0,
            n => n,
        };
        let units: Vec<u16> = (d[at + 8..at + 8 + len].chunks(2))
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        out.push((u32_at(d, at), text.trim_end_matches('\0').to_string()));
        at += 8 + len;
    }
    out
}

/// The index of the table entry in every text record.
fn indices(file: &[u8]) -> Vec<u32> {
    let d = &streams(file)["/Texts6/Data"];
    let (mut at, mut out) = (0, Vec::new());
    while at < d.len() {
        out.push(u32_at(d, at + 5 + 115));
        at += 5 + u32_at(d, at + 1) as usize;
        at += 4 + u32_at(d, at) as usize;
    }
    out
}

fn check_table(file: &[u8]) {
    let entries = table(file);
    let texts = strings(&read(file));
    let expected: Vec<(u32, String)> = (0..).zip(texts).collect();
    assert_eq!(entries, expected);
    assert_eq!(indices(file), (0..entries.len() as u32).collect::<Vec<_>>());
    let header = &streams(file)["/WideStrings6/Header"];
    assert_eq!(u32_at(header, 0) as usize, entries.len());
}

#[test]
fn a_changed_text_with_czech_letters_is_saved_and_the_others_stay() {
    let t = dir("changed");
    let source = sample(&t);
    assert!(!streams(&source).contains_key("/WideStrings6/Data"));
    let board = read(&source);
    let ids = free_texts_and_comments(&board);
    assert!(!ids.is_empty());
    for id in ids {
        let edited = with_text(&board, id, "Napájení řídí čip");
        let saved = save(&t, &edited, &source);
        assert_eq!(strings(&read(&saved)), strings(&edited));
        check_table(&saved);
    }
}

#[test]
fn a_new_text_with_czech_letters_is_saved() {
    let t = dir("new");
    let source = sample(&t);
    let mut b = BoardBuilder::from_board(read(&source));
    for text in ["Zkouška měření", "GND"] {
        let at = Point::new(mil(300.0), mil(400.0));
        b.add_text(Layer::Overlay(Side::Top), at, mil(60.0), text);
    }
    let edited = b.build();
    let saved = save(&t, &edited, &source);
    assert_eq!(strings(&read(&saved)), strings(&edited));
    check_table(&saved);
    // the next edit finds the table and only changes it
    let board = read(&saved);
    let id = board.texts().iter().last().unwrap().id;
    let again = save(&t, &with_text(&board, id, "Země ⏚"), &saved);
    check_table(&again);
    assert_eq!(table(&again).last().unwrap().1, "Země ⏚");
}

#[test]
fn a_board_with_latin_texts_only_gets_no_table() {
    let t = dir("latin");
    let source = sample(&t);
    let board = read(&source);
    let id = free_texts_and_comments(&board)[0];
    let saved = save(&t, &with_text(&board, id, "Größe 5 µm"), &source);
    assert!(!streams(&saved).contains_key("/WideStrings6/Data"));
}
