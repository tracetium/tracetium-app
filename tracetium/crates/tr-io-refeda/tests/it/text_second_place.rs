//! A text written to a board stands at its position in the reference tool too (Q-137): bytes 232..240 of its
//! geometry block say "no second place" (i32::MIN twice). With zeros there the tool opens the text at (0, 0).
//! Bytes 244..252 repeat the position.
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Layer, Point, Side};

const TEXTS: &str = "/Texts6/Data";
const NO_PLACE: [u8; 8] = [0, 0, 0, 0x80, 0, 0, 0, 0x80];

fn sample() -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

fn nonce() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("{}_{n}", std::process::id())
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("T", bytes).unwrap().0
}

fn save(edited: &Board, template: &[u8]) -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
    write_pcbdoc(edited, template, &p).unwrap();
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

/// The `Texts6` stream of a board file.
fn texts(bytes: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut d = Vec::new();
    c.open_stream(TEXTS).unwrap().read_to_end(&mut d).unwrap();
    d
}

fn u32_at(d: &[u8], o: usize) -> usize {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize
}

/// (start, length) of the geometry block of every text record.
fn blocks(d: &[u8]) -> Vec<(usize, usize)> {
    let (mut i, mut out) = (0, Vec::new());
    while i < d.len() {
        let n = u32_at(d, i + 1);
        out.push((i + 5, n));
        i += 5 + n;
        i += 4 + u32_at(d, i);
    }
    out
}

/// Bytes 232..240 of every text record; every one has to repeat its position at 244..252, as the reference tool does.
fn places(bytes: &[u8]) -> Vec<[u8; 8]> {
    let d = texts(bytes);
    for (s, _) in blocks(&d) {
        assert_eq!(d[s + 244..s + 252], d[s + 13..s + 21]);
    }
    let of = |(s, _): (usize, usize)| d[s + 232..s + 240].try_into().unwrap();
    blocks(&d).into_iter().map(of).collect()
}

fn with_texts(bytes: &[u8], d: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes.to_vec())).unwrap();
    c.create_stream(TEXTS).unwrap().write_all(d).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The file with bytes 232..240 of its text records replaced by `p`; with zeros, as an earlier version left them,
/// the repeated position is zero too.
fn with_places(bytes: &[u8], p: [u8; 8]) -> Vec<u8> {
    let mut d = texts(bytes);
    for (s, _) in blocks(&d) {
        d[s + 232..s + 240].copy_from_slice(&p);
        if p == [0; 8] {
            d[s + 244..s + 252].fill(0);
        }
    }
    with_texts(bytes, &d)
}

fn place(x: i32, y: i32) -> [u8; 8] {
    let mut p = [0; 8];
    p[..4].copy_from_slice(&x.to_le_bytes());
    p[4..].copy_from_slice(&y.to_le_bytes());
    p
}

fn add_string(b: &mut BoardBuilder, at: Point) {
    let id = b.add_text(Layer::Overlay(Side::Top), at, mil(40.0), "REV A");
    b.text_mut(id).unwrap().stroke_width = mil(5.0);
}

#[test]
fn a_string_placed_on_a_blank_board_has_no_second_place() {
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read(&blank));
    let at = Point::new(mil(412.0), mil(1662.0));
    add_string(&mut b, at);
    let out = save(&b.build(), &blank);
    assert_eq!(places(&out), [NO_PLACE]);
    assert_eq!(read(&out).texts().iter().next().unwrap().position, at);
}

#[test]
fn the_texts_of_a_placed_part_and_of_the_samples_have_no_second_place() {
    let file = sample();
    assert_eq!(places(&file), [NO_PLACE; 4], "the sample's own texts");
    let board = read(&file);
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let mut b = BoardBuilder::from_board(board.clone());
    let mut copy = r1.clone();
    copy.designator = "R2".into();
    let mut parts = board.component_parts(r1.id);
    for t in parts.texts.iter_mut().filter(|t| t.text == "R1") {
        t.text = "R2".into();
    }
    let id = b.add_component_copy(&copy, &parts);
    b.translate(id, Point::new(mil(300.0), 0));
    let out = save(&b.build(), &file);
    assert_eq!(places(&out), [NO_PLACE; 6]);
}

/// A board saved by an earlier version holds zeros: saving any change of it repairs every text, not only the changed.
#[test]
fn zeros_of_an_earlier_version_are_repaired_on_saving() {
    let old = with_places(&sample(), [0; 8]);
    let board = read(&old);
    let mut b = BoardBuilder::from_board(board.clone());
    let track = board.tracks().iter().next().unwrap().id;
    b.track_mut(track).unwrap().width += mil(1.0);
    let out = save(&b.build(), &old);
    assert_eq!(places(&out), [NO_PLACE; 4]);
    let at = |b: &Board| b.texts().iter().map(|t| t.position).collect::<Vec<_>>();
    assert_eq!(at(&read(&out)), at(&board));
}

/// Opening and saving is enough: the same board saved without any change is repaired in every text.
#[test]
fn zeros_of_an_earlier_version_are_repaired_by_a_save_without_an_edit() {
    let old = with_places(&sample(), [0; 8]);
    let out = save(&read(&old), &old);
    assert_eq!(places(&out), [NO_PLACE; 4]);
}

#[test]
fn a_second_place_goes_with_its_text_and_is_not_copied_to_a_new_one() {
    // the sample's texts at (600, 640) and (600, 560) mil, their second place at (500, 700) mil
    let file = with_places(&sample(), place(5_000_000, 7_000_000));
    let board = read(&file);
    let mut b = BoardBuilder::from_board(board.clone());
    let r1 = board.component_by_designator("R1").unwrap().id;
    b.translate(r1, Point::new(mil(100.0), -mil(50.0)));
    add_string(&mut b, Point::new(mil(100.0), mil(100.0)));
    let out = save(&b.build(), &file);
    let expected = [
        place(6_000_000, 6_500_000),
        place(6_000_000, 6_500_000),
        // the texts of MH1, which stays
        place(5_000_000, 7_000_000),
        place(5_000_000, 7_000_000),
        NO_PLACE,
    ];
    assert_eq!(places(&out), expected);
}

/// Older files have shorter geometry blocks without the field: moving such a text leaves its length alone.
#[test]
fn a_short_text_record_is_moved_without_the_field() {
    let file = sample();
    let old = texts(&file);
    let mut d = Vec::new();
    for (s, n) in blocks(&old) {
        d.push(5);
        d.extend(230u32.to_le_bytes());
        d.extend(&old[s..s + 230]);
        let string = s + n;
        d.extend(&old[string..string + 4 + u32_at(&old, string)]);
    }
    let short = with_texts(&file, &d);
    let board = read(&short);
    let mut b = BoardBuilder::from_board(board.clone());
    let r1 = board.component_by_designator("R1").unwrap().id;
    b.translate(r1, Point::new(mil(100.0), 0));
    let out = texts(&save(&b.build(), &short));
    assert_eq!(
        blocks(&out).iter().map(|b| b.1).collect::<Vec<_>>(),
        [230; 4]
    );
    assert_eq!(out.len(), d.len());
}

/// The sample board whose last text record states `len` bytes of geometry and has only `keep` of them.
fn cut(len: u32, keep: usize) -> Vec<u8> {
    let bytes = with_places(&sample(), [0; 8]);
    let mut d = texts(&bytes);
    let (at, _) = *blocks(&d).last().unwrap();
    d[at - 4..at].copy_from_slice(&len.to_le_bytes());
    d.truncate(at + keep);
    with_texts(&bytes, &d)
}

/// A length the record does not have never stops the program: the new text is refused with a message.
#[test]
fn a_new_text_beside_a_damaged_one_does_not_panic() {
    let whole = sample();
    let first = blocks(&texts(&whole))[0].0;
    for len in [u32::MAX, i32::MAX as u32, 300] {
        let mut d = texts(&whole);
        d.truncate(first + 252);
        d[first - 4..first].copy_from_slice(&len.to_le_bytes());
        let bytes = with_texts(&whole, &d);
        let mut b = BoardBuilder::from_board(read(&bytes));
        add_string(&mut b, Point::new(mil(300.0), mil(400.0)));
        let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
        let e = write_pcbdoc(&b.build(), &bytes, &p)
            .unwrap_err()
            .to_string();
        assert!(e.contains("text record too short"), "{len}: {e}");
        assert!(!p.exists());
    }
}

/// The whole texts are repaired, the damaged end stays byte for byte and the save says so.
#[test]
fn a_damaged_end_of_the_texts_is_reported() {
    let write = |bytes: &[u8]| {
        let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
        let stats = write_pcbdoc(&read(bytes), bytes, &p).unwrap();
        let out = texts(&std::fs::read(&p).unwrap());
        let _ = std::fs::remove_file(&p);
        (stats, out)
    };
    for bytes in [cut(252, 100), cut(u32::MAX, 252), cut(252, 252)] {
        let (stats, out) = write(&bytes);
        let n = blocks(&texts(&sample())).len();
        let said = format!("damaged from text record {n} on");
        assert!(stats.notes_text().contains(&said), "{:?}", stats.notes);
        let (first, _) = blocks(&texts(&sample()))[0];
        assert_eq!(out[first + 232..first + 240], NO_PLACE);
        assert_eq!(out.len(), texts(&bytes).len());
    }
    assert!(write(&sample()).0.notes.is_empty());
}

/// The designator string of a component moved on its own: a second place that the file holds does not stay behind.
#[test]
fn a_designator_moved_on_its_own_stands_at_its_new_position() {
    for old in [NO_PLACE, place(1_000_000, 2_000_000), [0; 8]] {
        let file = with_places(&sample(), old);
        let mut b = BoardBuilder::from_board(read(&file));
        let r1 = b.board().component_by_designator("R1").unwrap().id;
        let own = |t: &&tr_model::Text| {
            t.component == Some(r1) && t.role == tr_model::TextRole::Designator
        };
        let at = b.board().texts().iter().position(|t| own(&t)).unwrap();
        let id = b.board().texts().iter().find(own).unwrap().id;
        let to = b.board().texts().get(id).unwrap().position + Point::new(mil(35.0), mil(-20.0));
        b.text_mut(id).unwrap().position = to;
        let out = save(&b.build(), &file);
        let d = texts(&out);
        let (s, _) = blocks(&d)[at];
        assert_eq!(d[s + 232..s + 240], NO_PLACE, "{old:?}");
        assert_eq!(d[s + 244..s + 252], d[s + 13..s + 21], "{old:?}");
        assert_eq!(read(&out).texts().get(id).unwrap().position, to);
    }
}
