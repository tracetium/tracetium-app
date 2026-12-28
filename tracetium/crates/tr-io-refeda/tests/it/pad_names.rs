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

/// A new library footprint with a wizard-form SMD pad and a through-hole pad named `smd` / `th`, saved.
fn library(smd: &str, th: &str, tag: &str) -> Result<Vec<u8>, String> {
    use tr_io_refeda::pcblib::{add_pcblib_footprint_from, empty_pcblib_bytes};
    let mut b = BoardBuilder::new(2, 0);
    b.add_smd_pad(
        None,
        smd,
        Point::new(mil(-50.0), 0),
        tr_model::Layer::Copper(0),
        PadShape::rect(mil(40.0), mil(30.0)),
        None,
    );
    b.add_th_pad(
        None,
        th,
        Point::new(mil(100.0), 0),
        PadShape::round(mil(60.0)),
        Hole::round(mil(30.0), true),
        None,
    );
    let dir = std::env::temp_dir().join(format!("tr_pad_lib_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Names.PcbLib");
    let done = add_pcblib_footprint_from(
        &empty_pcblib_bytes().unwrap(),
        "FP",
        "",
        0,
        &b.build(),
        &path,
    )
    .map_err(|e| e.to_string());
    let bytes = std::fs::read(&path).ok();
    let _ = std::fs::remove_dir_all(&dir);
    match done {
        Ok(()) => Ok(bytes.expect("written library")),
        Err(e) => {
            assert!(bytes.is_none(), "{tag}: a refused footprint leaves no file");
            Err(e)
        }
    }
}

/// Q-537: a new library footprint stores its pad designators as Windows-1252 (not Latin-1 with `?` for the rest) and
/// refuses a designator the code page cannot hold by name, on both pad record forms.
#[test]
fn a_new_library_footprint_takes_the_code_page_and_refuses_what_it_lacks() {
    let file = library("Ž1", "€2", "cp").unwrap();
    let back = tr_io_refeda::pcblib::read_pcblib_bytes(&file).unwrap();
    let fp = back.iter().find(|f| f.name == "FP").unwrap();
    let mut names: Vec<String> = fp.board.pads().iter().map(|p| p.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["Ž1", "€2"]);
    for (smd, th, bad) in [("Ω1", "2", "Ω1"), ("1", "ř2", "ř2"), ("1", "a\0", "a\0")] {
        let e = library(smd, th, "bad").unwrap_err();
        assert!(
            e.contains(&format!("pad designator \"{bad}\"")) && e.contains("no place"),
            "{bad:?}: {e}"
        );
    }
}
