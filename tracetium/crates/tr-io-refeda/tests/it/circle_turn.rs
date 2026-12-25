//! A component with a full circle: turned there and back it is saved again (the angles 0 to 360 used to come back as
//! 0 to 0 and the writer refused the board), and in between the circle stays a circle.

use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Arc, Board, BoardBuilder, ComponentId, Layer, Side};

/// A file of this test alone: the tests run side by side.
pub(super) fn temp_file(tag: &str) -> std::path::PathBuf {
    let (process, thread) = (std::process::id(), std::thread::current().id());
    std::env::temp_dir().join(format!("tr_circle_{tag}_{process}_{thread:?}.PcbDoc"))
}

pub(super) fn save(tag: &str, board: &Board, bytes: &[u8]) -> Vec<u8> {
    let path = temp_file(tag);
    write_pcbdoc(board, bytes, &path).unwrap_or_else(|e| panic!("{tag}: {e}"));
    let out = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    out
}

/// The sample board whose first component also owns a full circle and a quarter of one.
pub(super) fn with_circle() -> Vec<u8> {
    let path = temp_file("sample");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert_eq!(board.arcs().iter().count(), 0);
    let at = board.components().iter().next().unwrap().position;
    let mut b = BoardBuilder::from_board(board);
    let silk = Layer::Overlay(Side::Top);
    for (from, to) in [(0.0, 360.0), (20.0, 110.0)] {
        b.add_arc(silk, at, mil(40.0), from, to, mil(8.0), None);
    }
    let bytes = save("start", &b.build(), &bytes);
    // the free arcs become the component's: its number stands 7 bytes into each record
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut data = Vec::new();
    let mut from = file.open_stream("/Arcs6/Data").unwrap();
    from.read_to_end(&mut data).unwrap();
    drop(from);
    let mut start = 0;
    while start < data.len() {
        let len = u32::from_le_bytes(data[start + 1..start + 5].try_into().unwrap());
        data[start + 5 + 7..start + 5 + 9].copy_from_slice(&[0, 0]);
        start += 5 + len as usize;
    }
    let mut to = file.create_stream("/Arcs6/Data").unwrap();
    to.write_all(&data).unwrap();
    drop(to);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// The component with the arcs, its circle and its quarter.
fn arcs(board: &Board) -> (ComponentId, Arc, Arc) {
    let part = board.components().iter().next().unwrap().id;
    let own = board.component_parts(part).arcs;
    assert_eq!(own.len(), 2);
    (part, own[0].clone(), own[1].clone())
}

/// Edits of the component one after another: `None` flips it, a number turns it.
type Steps = &'static [Option<f64>];

#[test]
fn a_component_with_a_circle_is_saved_after_every_turn() {
    let bytes = with_circle();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let (part, circle, quarter) = arcs(&board);
    assert_eq!((circle.start_angle, circle.end_angle), (0.0, 360.0));
    let at = board.component(part).unwrap().position;
    let cases: [(&str, Steps, (f64, f64)); 6] = [
        ("90", &[Some(90.0)], (110.0, 200.0)),
        ("there_and_back", &[Some(90.0), Some(-90.0)], (20.0, 110.0)),
        ("four_quarters", &[Some(90.0); 4], (20.0, 110.0)),
        ("flip", &[None], (70.0, 160.0)),
        ("flip_twice", &[None, None], (20.0, 110.0)),
        ("flip_and_turn", &[None, Some(90.0)], (160.0, 250.0)),
    ];
    for (tag, steps, ends) in cases {
        let mut b = BoardBuilder::from_board(board.clone());
        for step in steps {
            match step {
                Some(deg) => assert!(b.rotate_component(part, at, *deg)),
                None => assert!(b.flip_component(part, at.x)),
            }
        }
        let turned = b.build();
        let (_, now, now_quarter) = arcs(&turned);
        assert_eq!((now.start_angle, now.end_angle), (0.0, 360.0), "{tag}");
        assert_eq!((now_quarter.start_angle, now_quarter.end_angle), ends);
        if steps.len() == 2 && ends == (20.0, 110.0) || steps.len() == 4 {
            assert_eq!((&now, &now_quarter), (&circle, &quarter), "{tag}");
        }
        let (again, _) = read_pcbdoc_bytes("t", &save(tag, &turned, &bytes)).unwrap();
        let (_, saved, saved_quarter) = arcs(&again);
        assert_eq!((saved.start_angle, saved.end_angle), (0.0, 360.0), "{tag}");
        assert_eq!(
            (saved_quarter.start_angle, saved_quarter.end_angle),
            ends,
            "{tag}"
        );
        assert_eq!((saved.center, saved.layer), (now.center, now.layer));
    }
}
