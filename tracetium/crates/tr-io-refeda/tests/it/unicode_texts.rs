//! Texts with characters outside Latin-1 on a board without the table of Unicode texts, as every board made here is
//! until its first save in RefEDA. The table has the form of the boards RefEDA saves: entries 0, 1, 2 … in the order of
//! the text records, the index of its entry in every record, the number of entries in the header.
use crate::pad_via_mask_records::streams;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, ComponentId, Layer, Point, Side, Text, TextId, TextRole};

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

/// `file` with stream `name` replaced by `data` (`None` = removed).
fn with_stream(tag: &str, file: &[u8], name: &str, data: Option<&[u8]>) -> Vec<u8> {
    let t = dir(tag);
    let path = t.0.join("patched.PcbDoc");
    std::fs::write(&path, file).unwrap();
    let mut c = cfb::open_rw(&path).unwrap();
    match data {
        Some(d) => std::io::Write::write_all(&mut c.create_stream(name).unwrap(), d).unwrap(),
        None => c.remove_stream(name).unwrap(),
    }
    c.flush().unwrap();
    drop(c);
    std::fs::read(&path).unwrap()
}

/// A board that has the table: the sample with one Czech text saved once.
fn with_table(t: &Dir) -> Vec<u8> {
    let source = sample(t);
    let board = read(&source);
    let id = free_texts_and_comments(&board)[0];
    let saved = save(t, &with_text(&board, id, "Řízení"), &source);
    check_table(&saved);
    saved
}

fn added_text(board: &Board, text: &str) -> Board {
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mil(300.0), mil(400.0)),
        mil(60.0),
        text,
    );
    b.build()
}

/// Bytes of the header after the count that the model does not hold: an unchanged save keeps them, a save that adds
/// an entry patches only the count (review tracetium-app#296-r1-1).
#[test]
fn the_header_keeps_bytes_after_the_count() {
    let t = dir("header_tail");
    let file = with_table(&t);
    let n = table(&file).len() as u32;
    let mut header = n.to_le_bytes().to_vec();
    header.extend(b"UNKNOWN_HEADER_TAIL");
    let file = with_stream(
        "header_tail_p",
        &file,
        "/WideStrings6/Header",
        Some(&header),
    );
    let unchanged = save(&t, &read(&file), &file);
    assert_eq!(streams(&unchanged)["/WideStrings6/Header"], header);
    let added = save(&t, &added_text(&read(&file), "Zkouška"), &file);
    let mut expected = (n + 1).to_le_bytes().to_vec();
    expected.extend(b"UNKNOWN_HEADER_TAIL");
    assert_eq!(streams(&added)["/WideStrings6/Header"], expected);
    assert_eq!(table(&added).len() as u32, n + 1);
}

/// Two entries with the same index are two entries: an unchanged save keeps the header's count of them.
#[test]
fn an_unchanged_save_keeps_the_count_of_a_table_with_a_repeated_index() {
    let t = dir("dup_index");
    let file = with_table(&t);
    let mut data = streams(&file)["/WideStrings6/Data"].clone();
    let first_len = 8 + match u32_at(&data, 4) {
        2 => 0,
        n => n as usize,
    };
    data.extend(data[..first_len].to_vec());
    let n = table(&file).len() as u32 + 1;
    let file = with_stream("dup_index_d", &file, "/WideStrings6/Data", Some(&data));
    let file = with_stream(
        "dup_index_h",
        &file,
        "/WideStrings6/Header",
        Some(&n.to_le_bytes()),
    );
    let saved = save(&t, &read(&file), &file);
    assert_eq!(streams(&saved)["/WideStrings6/Header"], n.to_le_bytes());
    assert_eq!(streams(&saved)["/WideStrings6/Data"], data);
}

/// A table whose last entry is cut off is not given a new count: a save that changes the table is refused.
#[test]
fn a_cut_off_table_is_refused_when_the_save_changes_it() {
    let t = dir("cut_table");
    let file = with_table(&t);
    let mut data = streams(&file)["/WideStrings6/Data"].clone();
    data.pop();
    let file = with_stream("cut_table_d", &file, "/WideStrings6/Data", Some(&data));
    let path = t.0.join("refused.PcbDoc");
    let e = write_pcbdoc(&added_text(&read(&file), "Zkouška"), &file, &path).unwrap_err();
    assert!(e.to_string().contains("WideStrings6"), "{e}");
}

/// A table without its header gets the header again when a save changes the table.
#[test]
fn a_missing_header_is_written_when_the_save_changes_the_table() {
    let t = dir("no_header");
    let file = with_table(&t);
    let file = with_stream("no_header_p", &file, "/WideStrings6/Header", None);
    assert!(!streams(&file).contains_key("/WideStrings6/Header"));
    let saved = save(&t, &added_text(&read(&file), "Zkouška"), &file);
    check_table(&saved);
}

/// The names of a component are in its record as character codes and in the table as the strings that show them.
#[test]
fn a_component_with_accents_is_placed_and_renamed_on_a_board_without_the_table() {
    let t = dir("component");
    let source = sample(&t);
    let board = read(&source);
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let named = |b: &mut BoardBuilder, id: ComponentId| {
        b.component_mut(id).unwrap().designator = "Ř1".into();
        b.component_mut(id).unwrap().comment = "10 kΩ".into();
        // as the window renames a part: the name of the schematic stays with it
        let source = b.component_mut(id).unwrap();
        source
            .parameters
            .insert("SourceDesignator".into(), "R1".into());
        for text in b.board().component_parts(id).texts {
            let shown = match text.role {
                TextRole::Designator => "Ř1",
                TextRole::Comment => "10 kΩ",
                TextRole::Free => continue,
            };
            b.text_mut(text.id).unwrap().text = shown.into();
        }
    };
    let mut renamed = BoardBuilder::from_board(board.clone());
    named(&mut renamed, r1.id);
    let mut placed = BoardBuilder::from_board(board.clone());
    let copy = placed.add_component_copy(&r1, &board.component_parts(r1.id));
    named(&mut placed, copy);
    placed.translate(copy, Point::new(mil(500.0), 0));
    for edited in [renamed.build(), placed.build()] {
        let saved = save(&t, &edited, &source);
        let back = read(&saved);
        assert_eq!(strings(&back), strings(&edited));
        assert_eq!(back.components().len(), edited.components().len());
        let part = back.component_by_designator("Ř1").unwrap();
        assert_eq!(part.comment, "10 kΩ");
        check_table(&saved);
    }
}

/// A save with its notes (what it repaired in the file).
fn save_noted(dir: &Dir, edited: &Board, source: &[u8]) -> (Vec<u8>, Vec<String>) {
    let path = dir.0.join("saved.PcbDoc");
    let stats = write_pcbdoc(edited, source, &path).unwrap();
    (std::fs::read(path).unwrap(), stats.notes)
}

/// The board with the table and the header count `n` in front of bytes the model does not hold.
fn with_count(tag: &str, file: &[u8], n: u32) -> (Vec<u8>, Vec<u8>) {
    let mut header = n.to_le_bytes().to_vec();
    header.extend(b"UNKNOWN_HEADER_TAIL");
    let file = with_stream(tag, file, "/WideStrings6/Header", Some(&header));
    (file, header)
}

/// A wrong count (a board saved by an older build) is repaired by a save without any edit: only the 4 bytes of the
/// count differ, the save says so, and the next save changes nothing and says nothing (QUEUE Q-548).
#[test]
fn a_wrong_count_is_repaired_by_a_save_without_an_edit() {
    let t = dir("wrong_count");
    let file = with_table(&t);
    let n = table(&file).len() as u32;
    let (file, header) = with_count("wrong_count_h", &file, n - 1);
    let (saved, notes) = save_noted(&t, &read(&file), &file);
    let got = &streams(&saved)["/WideStrings6/Header"];
    assert_eq!(got[..4], n.to_le_bytes());
    assert_eq!(got[4..], header[4..]);
    let other = |f: &[u8]| {
        let mut s = streams(f);
        s.remove("/WideStrings6/Header");
        s
    };
    assert_eq!(other(&saved), other(&file));
    assert_eq!(notes.len(), 1, "{notes:?}");
    let said = format!("({} in the header, {n} in the table)", n - 1);
    assert!(
        notes[0].contains(&said) && notes[0].contains("repaired"),
        "{notes:?}"
    );
    let (again, notes) = save_noted(&t, &read(&saved), &saved);
    assert_eq!(streams(&again), streams(&saved));
    assert!(notes.is_empty(), "{notes:?}");
}

/// A right count in front of unknown bytes: the header stays byte for byte and the save says nothing.
#[test]
fn a_right_count_is_left_alone_and_nothing_is_said() {
    let t = dir("right_count");
    let file = with_table(&t);
    let n = table(&file).len() as u32;
    let (file, header) = with_count("right_count_h", &file, n);
    let (saved, notes) = save_noted(&t, &read(&file), &file);
    assert_eq!(streams(&saved)["/WideStrings6/Header"], header);
    assert!(notes.is_empty(), "{notes:?}");
}

/// Two entries with the same index count twice: a header that counts them once is repaired.
#[test]
fn a_count_that_merges_a_repeated_index_is_repaired() {
    let t = dir("dup_wrong");
    let file = with_table(&t);
    let mut data = streams(&file)["/WideStrings6/Data"].clone();
    let first_len = 8 + match u32_at(&data, 4) {
        2 => 0,
        n => n as usize,
    };
    data.extend(data[..first_len].to_vec());
    let n = table(&file).len() as u32;
    let file = with_stream("dup_wrong_d", &file, "/WideStrings6/Data", Some(&data));
    let (file, header) = with_count("dup_wrong_h", &file, n);
    let (saved, notes) = save_noted(&t, &read(&file), &file);
    let got = &streams(&saved)["/WideStrings6/Header"];
    assert_eq!(got[..4], (n + 1).to_le_bytes());
    assert_eq!(got[4..], header[4..]);
    assert_eq!(streams(&saved)["/WideStrings6/Data"], data);
    assert_eq!(notes.len(), 1, "{notes:?}");
}

/// A wrong count and a new text in one save: the count is the number of entries after the save, and the save says
/// what the file held.
#[test]
fn a_wrong_count_is_repaired_by_a_save_that_adds_a_text() {
    let t = dir("wrong_added");
    let file = with_table(&t);
    let n = table(&file).len() as u32;
    let (file, header) = with_count("wrong_added_h", &file, n + 7);
    let (saved, notes) = save_noted(&t, &added_text(&read(&file), "Zkouška"), &file);
    let got = &streams(&saved)["/WideStrings6/Header"];
    assert_eq!(got[..4], (n + 1).to_le_bytes());
    assert_eq!(got[4..], header[4..]);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let said = format!("({} in the header, {n} in the table)", n + 7);
    assert!(notes[0].contains(&said), "{notes:?}");
}

/// A table that cannot be counted, or a header shorter than the count: a save that leaves the texts alone is not
/// refused and keeps both streams as read, without a word.
#[test]
fn a_damaged_table_or_header_is_kept_as_read_by_a_save_without_a_text_edit() {
    let t = dir("damaged_kept");
    let file = with_table(&t);
    let mut cut = streams(&file)["/WideStrings6/Data"].clone();
    cut.pop();
    let cut_table = with_stream("damaged_kept_d", &file, "/WideStrings6/Data", Some(&cut));
    let short_header = with_stream(
        "damaged_kept_h",
        &file,
        "/WideStrings6/Header",
        Some(&[9, 0]),
    );
    for file in [cut_table, short_header] {
        let (saved, notes) = save_noted(&t, &read(&file), &file);
        for name in ["/WideStrings6/Data", "/WideStrings6/Header"] {
            assert_eq!(streams(&saved)[name], streams(&file)[name], "{name}");
        }
        assert!(notes.is_empty(), "{notes:?}");
    }
}
