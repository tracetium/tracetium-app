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

/// `file` saved with a wider track: the new file and what the save says.
fn with_a_wider_track(file: &[u8]) -> (Vec<u8>, String) {
    let board = read(file);
    let mut b = BoardBuilder::from_board(board.clone());
    let track = board.tracks().iter().next().unwrap().id;
    b.track_mut(track).unwrap().width += mil(1.0);
    let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
    let said = write_pcbdoc(&b.build(), file, &p).unwrap().notes_text();
    let out = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    (out, said)
}

/// A board saved by an earlier version holds zeros: saving any change of it repairs every text, not only the changed,
/// and says so once.
#[test]
fn zeros_of_an_earlier_version_are_repaired_on_saving() {
    let old = with_places(&sample(), [0; 8]);
    let (out, said) = with_a_wider_track(&old);
    assert_eq!(places(&out), [NO_PLACE; 4]);
    let at = |b: &Board| b.texts().iter().map(|t| t.position).collect::<Vec<_>>();
    assert_eq!(at(&read(&out)), at(&read(&old)));
    assert!(said.contains("4 texts written by an earlier"), "{said}");
    // the points are all that changed
    let (before, mut after) = (texts(&old), texts(&out));
    for (s, _) in blocks(&after) {
        after[s + 232..s + 240].fill(0);
        after[s + 244..s + 252].fill(0);
    }
    assert_eq!(after, before);
    let (again, said) = with_a_wider_track(&out);
    assert_eq!((texts(&again), said.as_str()), (texts(&out), ""));
}

/// Only what is surely our own fault is repaired. A text at (0, 0) needs nothing, and zeros in a record with a size or
/// an alignment come from another program: both stay byte for byte, and the save says nothing about them.
#[test]
fn zeros_that_are_not_ours_stay() {
    let old = with_places(&sample(), [0; 8]);
    // (offset in the geometry block, its new bytes) of every text
    let at_zero: (usize, &[u8]) = (13, &[0; 8]);
    let sized: (usize, &[u8]) = (124, &1_719_483i32.to_le_bytes());
    for (o, v) in [at_zero, sized, (132, &[3]), (240, &[1]), (244, &[1])] {
        let mut d = texts(&old);
        for (s, _) in blocks(&d) {
            d[s + o..s + o + v.len()].copy_from_slice(v);
        }
        let (out, said) = with_a_wider_track(&with_texts(&old, &d));
        assert!(!repaired_by_save(&out), "{o}: Save offered again and again");
        assert_eq!((texts(&out), said.as_str()), (d, ""), "{o}");
    }
}

/// The reader finds something in the file that a save repairs.
fn repaired_by_save(file: &[u8]) -> bool {
    read_pcbdoc_bytes("T", file).unwrap().1.repaired_by_save
}

/// A damaged file that counts Unicode texts but has no table of them: a save leaves that alone, so it is not offered
/// again and again (review PR 408 r2-1).
#[test]
fn a_count_without_a_table_is_nothing_a_save_repairs() {
    let changed = |file: Vec<u8>, table: bool| {
        let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
        let mut count = c.create_stream("/WideStrings6/Header").unwrap();
        count.write_all(&7u32.to_le_bytes()).unwrap();
        drop(count);
        if !table {
            c.remove_stream("/WideStrings6/Data").unwrap();
        }
        c.into_inner().into_inner()
    };
    let file = with_wide_table(&sample());
    assert!(repaired_by_save(&changed(file.clone(), true)));
    assert!(!repaired_by_save(&changed(file, false)));
}

/// One wrong text beside a good one: only that one changes.
#[test]
fn only_the_text_without_its_place_is_repaired() {
    let file = aligned();
    let mut d = texts(&file);
    let first = blocks(&d)[0].0;
    d[first + 232..first + 240].fill(0);
    d[first + 244..first + 252].fill(0);
    let wrong = with_texts(&file, &d);
    let (out, said) = with_a_wider_track(&wrong);
    assert_eq!(texts(&out), texts(&file));
    assert!(repaired_by_save(&wrong) && !repaired_by_save(&out));
    assert!(said.contains("1 text written by an earlier"), "{said}");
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
        // the damaged record is not repaired: it stays byte for byte and is not counted (review PR 263 r1-1)
        let (last, _) = *blocks(&texts(&sample())).last().unwrap();
        assert_eq!(out[last - 5..], texts(&bytes)[last - 5..]);
        assert!(
            stats.notes_text().contains("3 texts written by an earlier"),
            "{:?}",
            stats.notes
        );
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

/// A record of another type than a text, with both blocks whole, is not repaired even when its geometry looks like a
/// text of an earlier version: it stays byte for byte and the save names it (review PR 263 r1-1).
#[test]
fn a_record_of_an_unknown_type_stays_and_is_reported() {
    let old = with_places(&sample(), [0; 8]);
    let mut d = texts(&old);
    let (last, _) = *blocks(&d).last().unwrap();
    d[last - 5] = 99;
    let file = with_texts(&old, &d);
    let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
    let stats = write_pcbdoc(&read(&file), &file, &p).unwrap();
    let out = texts(&std::fs::read(&p).unwrap());
    let _ = std::fs::remove_file(&p);
    assert_eq!(out[last - 5..], d[last - 5..]);
    let (first, _) = blocks(&d)[0];
    assert_eq!(out[first + 232..first + 240], NO_PLACE);
    let said = stats.notes_text();
    assert!(said.contains("3 texts written by an earlier"), "{said}");
    assert!(said.contains("unknown type 99"), "{said}");
}

/// An aligned designator moved on its own, by hand in the file's component or in a copy of it, keeps its alignment: the
/// alignment point goes with it and the save says nothing.
#[test]
fn an_aligned_designator_moved_on_its_own_stays_aligned() {
    let by = |p: [i32; 2]| [p[0] + 1_000_000, p[1] + 300_000];
    let designator = |b: &Board, c| {
        let own = |t: &&tr_model::Text| {
            t.component == Some(c) && t.role == tr_model::TextRole::Designator
        };
        let at = b.texts().iter().position(|t| own(&t)).unwrap();
        (at, b.texts().iter().find(own).unwrap().id)
    };
    let file = sample();
    let board = read(&file);
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let (at, _) = designator(&board, r1.id);
    let mut d = texts(&file);
    let (s, _) = blocks(&d)[at];
    let point = by([int(&d[s..], 13), int(&d[s..], 17)]);
    d[s + 244..s + 248].copy_from_slice(&point[0].to_le_bytes());
    d[s + 248..s + 252].copy_from_slice(&point[1].to_le_bytes());
    (d[s + 132], d[s + 240]) = (8, 1);
    let file = with_texts(&file, &d);
    let board = read(&file);
    for copied in [false, true] {
        let mut b = BoardBuilder::from_board(board.clone());
        let mut id = r1.id;
        if copied {
            id = b.add_component_copy(&r1, &board.component_parts(r1.id));
            b.translate(id, Point::new(mil(100.0), mil(900.0)));
        }
        let (at, text) = designator(b.board(), id);
        assert!(b.translate(text, Point::new(mil(35.0), mil(-20.0))));
        let to = b.board().texts().get(text).unwrap().position;
        let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
        let stats = write_pcbdoc(&b.build(), &file, &p).unwrap();
        let d = texts(&std::fs::read(&p).unwrap());
        let _ = std::fs::remove_file(&p);
        let g = &d[blocks(&d)[at].0..];
        let two = |o| [int(g, o), int(g, o + 4)];
        assert_eq!(
            i64::from(two(13)[0]),
            tr_model::units::to_refeda(to.x),
            "copied {copied}"
        );
        assert_eq!(two(244), by(two(13)), "copied {copied}");
        assert_eq!((g[132], g[240]), (8, 1), "copied {copied}");
        assert_eq!(g[232..240], NO_PLACE, "copied {copied}");
        assert!(stats.notes.is_empty(), "{:?}", stats.notes);
    }
}

/// i32 at `o` of a geometry block.
fn int(g: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(g[o..o + 4].try_into().unwrap())
}

/// The sample with the free text TOP as the reference tool saved it aligned right centre: measured bytes, position
/// (500, 500) mil, alignment point (665.9483, 529.9903) mil.
fn aligned() -> Vec<u8> {
    aligned_as("TOP")
}

/// [`aligned`] with the string `text` in place of TOP.
fn aligned_as(text: &str) -> Vec<u8> {
    let file = with_wide_table(&sample());
    let mut b = BoardBuilder::from_board(read(&file));
    let at = Point::new(mil(500.0), mil(500.0));
    let id = b.add_text(Layer::Overlay(Side::Top), at, mil(60.0), text);
    b.text_mut(id).unwrap().stroke_width = mil(6.0);
    let out = save(&b.build(), &file);
    let mut d = texts(&out);
    let (s, _) = *blocks(&d).last().unwrap();
    assert_eq!((int(&d[s..], 13), d[s + 240]), (5_000_000, 0));
    for (o, v) in [
        (124, 1_719_483),
        (128, 719_806),
        (244, 6_659_483),
        (248, 5_299_903),
    ] {
        d[s + o..s + o + 4].copy_from_slice(&i32::to_le_bytes(v));
    }
    (d[s + 132], d[s + 240]) = (8, 1);
    with_texts(&out, &d)
}

/// Save `file` with TOP changed by `f`: (position, alignment point, bytes 132 and 240) of its record and the notes.
type Placed = ([i32; 2], [i32; 2], [u8; 2], Vec<String>);
fn top_after(file: &[u8], f: impl FnOnce(&mut tr_model::Text)) -> Placed {
    text_after(file, "TOP", f)
}

/// [`top_after`] for the text with the string `text`.
fn text_after(file: &[u8], text: &str, f: impl FnOnce(&mut tr_model::Text)) -> Placed {
    let board = read(file);
    let id = board.texts().iter().find(|t| t.text == text).unwrap().id;
    let mut b = BoardBuilder::from_board(board);
    f(b.text_mut(id).unwrap());
    let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
    let stats = write_pcbdoc(&b.build(), file, &p).unwrap();
    let d = texts(&std::fs::read(&p).unwrap());
    let _ = std::fs::remove_file(&p);
    let (s, _) = *blocks(&d).last().unwrap();
    let g = &d[s..];
    let two = |o| [int(g, o), int(g, o + 4)];
    (two(13), two(244), [g[132], g[240]], stats.notes)
}

/// MEASURED: with 1 in byte 240 the reference tool puts the text by its alignment point. Turned about its position by
/// 90° the text needs the point (470.0097, 665.9483) mil; with the old point it opened at (695.939, 364.042) mil.
#[test]
fn the_alignment_point_turns_with_its_text() {
    let file = aligned();
    let at = [5_000_000; 2];
    let turned = top_after(&file, |t| t.rotation = 90.0);
    assert_eq!(turned, (at, [4_700_097, 6_659_483], [8, 1], vec![]));
    let moved = top_after(&file, |t| {
        t.rotation = 180.0;
        t.position = t.position + Point::new(mil(300.0), mil(200.0));
    });
    let at = [8_000_000, 7_000_000];
    assert_eq!(moved, (at, [6_340_517, 6_700_097], [8, 1], vec![]));
    // mirrored: the text runs to the other side of its position
    let mirrored = top_after(&file, |t| {
        t.mirrored = true;
        t.layer = Layer::Overlay(Side::Bottom);
    });
    let point = [3_340_517, 5_299_903];
    assert_eq!(mirrored, ([5_000_000; 2], point, [8, 1], vec![]));
}

/// With another string or size the point would depend on the size the reference tool gives the string: the text is
/// aligned left bottom, so that it opens where the board shows it, and the save says so.
#[test]
fn a_text_with_another_string_or_size_is_aligned_left_bottom() {
    let file = aligned();
    let changes: [fn(&mut tr_model::Text); 3] = [
        |t| t.text = "TOPLONGER".into(),
        |t| t.height = mil(80.0),
        |t| t.stroke_width = mil(8.0),
    ];
    for f in changes {
        let (at, point, bytes, notes) = top_after(&file, f);
        assert_eq!((at, point, bytes), ([5_000_000; 2], [5_000_000; 2], [3, 0]));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("aligned left bottom now"), "{notes:?}");
    }
    // an ordinary text: nothing to say
    let plain = top_after(&with_plain(&file), |t| t.text = "TOPLONGER".into());
    assert_eq!((plain.1, plain.3), ([5_000_000; 2], vec![]));
}

/// The file of [`aligned`] with TOP aligned left bottom.
fn with_plain(file: &[u8]) -> Vec<u8> {
    let mut d = texts(file);
    let (s, _) = *blocks(&d).last().unwrap();
    d.copy_within(s + 13..s + 21, s + 244);
    (d[s + 132], d[s + 240]) = (3, 0);
    with_texts(file, &d)
}

/// A new text made from an aligned one of the file stands at its own position.
#[test]
fn a_new_text_does_not_take_over_the_alignment() {
    let file = aligned();
    let mut b = BoardBuilder::from_board(read(&file));
    let free = |b: &mut BoardBuilder| add_string(b, Point::new(mil(100.0), mil(200.0)));
    free(&mut b);
    let d = texts(&save(&b.build(), &file));
    let (s, _) = *blocks(&d).last().unwrap();
    let g = &d[s..];
    assert_eq!((int(g, 13), int(g, 244), g[240]), (1_000_000, 1_000_000, 0));
}

/// Damaged numbers in an aligned record never stop the program.
#[test]
fn a_damaged_alignment_does_not_panic() {
    let whole = aligned();
    for (o, v) in [
        (27, f64::NAN),
        (27, 1e300),
        (244, f64::from_bits(0x7fff_ffff_8000_0000)),
    ] {
        let mut d = texts(&whole);
        let (s, _) = *blocks(&d).last().unwrap();
        d[s + o..s + o + 8].copy_from_slice(&v.to_le_bytes());
        let file = with_texts(&whole, &d);
        let board = read(&file);
        let id = board.texts().iter().find(|t| t.text == "TOP").unwrap().id;
        let mut b = BoardBuilder::from_board(board);
        b.text_mut(id).unwrap().rotation = 45.0;
        let p = std::env::temp_dir().join(format!("tr_text_place_{}.PcbDoc", nonce()));
        // refused or written, both are fine
        let _ = write_pcbdoc(&b.build(), &file, &p);
        let _ = std::fs::remove_file(&p);
    }
}

/// A new string beyond Latin-1 with as many characters leaves the narrow record as it was ('?' for '?', the real text
/// is in `WideStrings6`); the text is aligned anew all the same (review tracetium-app#240-r1-1).
#[test]
fn a_new_wide_string_of_the_same_length_is_aligned_left_bottom() {
    let file = aligned_as("A\u{03A9}");
    let (at, point, bytes, notes) = text_after(&file, "A\u{03A9}", |t| t.text = "A\u{0174}".into());
    assert_eq!((at, point, bytes), ([5_000_000; 2], [5_000_000; 2], [3, 0]));
    assert_eq!(notes.len(), 1, "{notes:?}");
    let saved = read(&save_text(&file, "A\u{03A9}", "A\u{0174}"));
    assert!(
        saved.texts().iter().any(|t| t.text == "A\u{0174}"),
        "the wide string is saved"
    );
}

/// `file` with a Unicode string table as the reference tool writes it (one entry, index 0 = "X"); the synthetic
/// sample has none and keeps Latin-1 strings only.
fn with_wide_table(file: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    if !c.exists("/WideStrings6") {
        c.create_storage("/WideStrings6").unwrap();
    }
    let entry = [0, 0, 0, 0, 4, 0, 0, 0, b'X', 0, 0, 0];
    c.create_stream("/WideStrings6/Data")
        .unwrap()
        .write_all(&entry)
        .unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// `file` with the text `from` given the string `to`.
fn save_text(file: &[u8], from: &str, to: &str) -> Vec<u8> {
    let board = read(file);
    let id = board.texts().iter().find(|t| t.text == from).unwrap().id;
    let mut b = BoardBuilder::from_board(board);
    b.text_mut(id).unwrap().text = to.into();
    save(&b.build(), file)
}

/// A damaged angle before the edit leaves no offset to turn: the text is aligned left bottom at its position and the
/// save says so, never left aligned with its point on the position (review tracetium-app#240-r1-2).
#[test]
fn a_damaged_angle_before_the_edit_aligns_the_text_anew() {
    let whole = aligned();
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut d = texts(&whole);
        let (s, _) = *blocks(&d).last().unwrap();
        d[s + 27..s + 35].copy_from_slice(&v.to_le_bytes());
        let file = with_texts(&whole, &d);
        let (at, point, bytes, notes) = top_after(&file, |t| t.rotation = 45.0);
        assert_eq!(
            (at, point, bytes),
            ([5_000_000; 2], [5_000_000; 2], [3, 0]),
            "{v}"
        );
        assert_eq!(notes.len(), 1, "{v}: {notes:?}");
    }
}
