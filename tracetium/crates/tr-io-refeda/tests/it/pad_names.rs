//! A pad designator is stored as Windows-1252 only (measured: `Ž1` is `8E 31`; `Ω1` has no second place in the file).
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Hole, PadShape, Point};

fn pads(file: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    let mut s = c.open_stream("/Pads6/Data").unwrap();
    s.read_to_end(&mut d).unwrap();
    d
}

/// The written file, or why it was not written.
fn save(b: &Board, template: &[u8], tag: &str) -> Result<Vec<u8>, String> {
    let out = std::env::temp_dir().join(format!("tr_pad_{}_{tag}.PcbDoc", std::process::id()));
    let done = write_pcbdoc(b, template, &out).map_err(|e| e.to_string());
    let bytes = std::fs::read(&out).ok();
    let _ = std::fs::remove_file(&out);
    done.map(|_| bytes.unwrap())
}

/// A new board with one free pad called `name`, saved.
fn board(name: &str, tag: &str) -> Result<Vec<u8>, String> {
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let mut b = BoardBuilder::from_board(read_pcbdoc_bytes("t", &blank).unwrap().0);
    let (at, d) = (Point::new(mil(100.0), mil(100.0)), mil(60.0));
    b.add_th_pad(
        None,
        name,
        at,
        PadShape::round(d),
        Hole::round(mil(30.0), true),
        None,
    );
    save(&b.build(), &blank, tag)
}

fn first_name(file: &[u8]) -> String {
    let (b, _) = read_pcbdoc_bytes("t", file).unwrap();
    let name = b.pads().iter().next().unwrap().name.clone();
    name
}

#[test]
fn a_pad_designator_of_the_code_page_is_written_as_measured() {
    let file = board("Ž1", "new").unwrap();
    assert_eq!(pads(&file)[..8], [2, 3, 0, 0, 0, 2, 0x8e, b'1']);
    assert_eq!(first_name(&file), "Ž1");
}

#[test]
fn a_renamed_pad_takes_the_code_page_and_refuses_what_it_lacks() {
    let file = board("1", "plain").unwrap();
    let renamed = |name: &str, tag: &str| {
        let mut b = BoardBuilder::from_board(read_pcbdoc_bytes("t", &file).unwrap().0);
        let id = b.board().pads().iter().next().unwrap().id;
        b.pad_mut(id).unwrap().name = name.into();
        save(&b.build(), &file, tag)
    };
    assert_eq!(first_name(&renamed("Š€", "cp").unwrap()), "Š€");
    for bad in ["Ω1", "ř", "a\0"] {
        let e = renamed(bad, "bad").unwrap_err();
        assert!(e.contains("the file format has no place"), "{e}");
    }
    let e = board("Ω1", "bad_new").unwrap_err();
    assert!(e.contains("pad designator \"Ω1\""), "{e}");
}
