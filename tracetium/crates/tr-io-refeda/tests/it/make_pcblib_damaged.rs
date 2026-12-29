//! QUEUE Q-493, review PR 210: a damaged board file gives a library with a word about what it could not take – a
//! component placed absurdly far away is left out with the reason instead of overflowing, a 3D model whose data is
//! missing is named instead of the footprint looking complete.
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use tr_io_refeda::pcblib::{self, MadeLibrary};
use tr_io_refeda::{pcbdoc, pcbwrite, sample};
use tr_model::{BoardBuilder, Point};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr_make_pcblib_damaged_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The sample board with C0603M of the sample body library placed as X1, saved.
fn board_with_body(dir: &Path) -> Vec<u8> {
    let lib = dir.join("SampleBody.PcbLib");
    sample::write_sample_body_pcblib(&lib).unwrap();
    let all = pcblib::read_pcblib(&lib).unwrap();
    let f = all.into_iter().find(|f| f.name == "C0603M").unwrap();
    let mut placed = f.placed("SampleBody.PcbLib");
    placed.component.designator = "X1".into();
    placed.component.source = Some(tr_model::SourceLink {
        footprint_library: "SampleBody.PcbLib".into(),
        ..Default::default()
    });
    let path = dir.join("Board.PcbDoc");
    sample::write_sample_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    let (board, _) = pcbdoc::read_pcbdoc_bytes("Board", &template).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_component_copy(&placed.component, &placed.parts);
    b.set_footprint_records(id, placed.records);
    b.translate(id, Point::new(tr_model::mil(1000.0), tr_model::mil(1000.0)));
    pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    std::fs::read(&path).unwrap()
}

/// `file` with the first record of `/Components6/Data` given `key=value`.
fn first_component_with(file: &[u8], key: &str, value: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(file.to_vec())).unwrap();
    let mut d = Vec::new();
    c.open_stream("/Components6/Data")
        .unwrap()
        .read_to_end(&mut d)
        .unwrap();
    let n = u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
    let mut p = tr_io_refeda::records::parse_props(&d[4..4 + n]);
    p.0.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    p.0.push((key.into(), value.into()));
    let mut text = Vec::new();
    for (k, v) in p.0 {
        text.extend_from_slice(format!("|{k}={v}").as_bytes());
    }
    text.push(0);
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend(text);
    out.extend_from_slice(&d[4 + n..]);
    c.create_stream("/Components6/Data")
        .unwrap()
        .write_all(&out)
        .unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The reason in the result: a library with the footprint left out, or no library at all when nothing else is left.
fn far_reason(r: tr_io_refeda::Result<MadeLibrary>) -> String {
    match r {
        Ok(made) => made.left_out.join("; "),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_component_absurdly_far_away_is_left_out_with_the_reason() {
    let dir = dir("far");
    let target = dir.join("Made.PcbLib");
    let bytes = board_with_body(&dir);
    for x in ["-1e30mil", "1e30mil"] {
        let far = first_component_with(&bytes, "X", x);
        let why = far_reason(pcblib::make_pcblib(&far, &target));
        assert!(why.contains("too far from the origin"), "{x}: {why}");
        let (board, _) = pcbdoc::read_pcbdoc_bytes("Board", &far).unwrap();
        let why = far_reason(pcblib::make_pcblib_of(&board, &far, &target));
        assert!(
            why.contains("too far from the origin"),
            "{x} of the open board: {why}"
        );
    }
    assert!(!target.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_3d_model_without_its_data_is_named() {
    let dir = dir("model");
    let target = dir.join("Made.PcbLib");
    let bytes = board_with_body(&dir);
    let whole = pcblib::make_pcblib(&bytes, &target).unwrap();
    assert!(
        !whole.lost.iter().any(|l| l.contains("3D model")),
        "{:?}",
        whole.lost
    );
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    c.remove_stream("/Models/0").unwrap();
    c.flush().unwrap();
    let damaged = c.into_inner().into_inner();
    let made = pcblib::make_pcblib(&damaged, &target).unwrap();
    let said = |m: &MadeLibrary| {
        m.lost.iter().any(|l| {
            l.contains("3D model") && l.contains("of C0603M") && l.contains("not in the board file")
        })
    };
    assert!(said(&made), "{:?}", made.lost);
    let (board, _) = pcbdoc::read_pcbdoc_bytes("Board", &damaged).unwrap();
    let made = pcblib::make_pcblib_of(&board, &damaged, &target).unwrap();
    assert!(said(&made), "open board: {:?}", made.lost);
    let _ = std::fs::remove_dir_all(&dir);
}
