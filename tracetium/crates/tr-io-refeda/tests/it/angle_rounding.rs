//! A component turned step by step is saved although its angles end in other last digits than one turn by the whole
//! angle gives (the writer used to refuse the board: "other change: arcs"). An angle that really changed is refused.

use super::circle_turn::{save, temp_file, with_circle};
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{snap_component_to_file_grid, write_pcbdoc};
use tr_model::{mil, Board, BoardBuilder, ComponentId, Point};

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("t", bytes).unwrap().0
}

fn part(board: &Board) -> ComponentId {
    board.components().iter().next().unwrap().id
}

/// The sample with a component standing at `deg`, its second arc running from `start` to `end`.
fn standing(deg: f64, start: f64, end: f64) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(with_circle())).unwrap();
    let mut data = Vec::new();
    let mut stream = file.open_stream("/Arcs6/Data").unwrap();
    stream.read_to_end(&mut data).unwrap();
    drop(stream);
    let second = 5 + u32::from_le_bytes(data[1..5].try_into().unwrap()) as usize;
    data[second + 30..second + 38].copy_from_slice(&start.to_le_bytes());
    data[second + 38..second + 46].copy_from_slice(&end.to_le_bytes());
    let mut stream = file.create_stream("/Arcs6/Data").unwrap();
    stream.write_all(&data).unwrap();
    drop(stream);
    file.flush().unwrap();
    let bytes = file.into_inner().into_inner();
    let board = read(&bytes);
    let id = part(&board);
    let at = board.component(id).unwrap().position;
    let mut b = BoardBuilder::from_board(board);
    b.rotate_component(id, at, deg);
    snap_component_to_file_grid(&mut b, id);
    save("standing", &b.build(), &bytes)
}

fn quarter(board: Board, id: ComponentId) -> Board {
    let at = board.component(id).unwrap().position;
    let mut b = BoardBuilder::from_board(board);
    assert!(b.rotate_component(id, at, 90.0));
    b.build()
}

/// Rotation of the component and both ends of its second arc.
fn angles(board: &Board, id: ComponentId) -> [f64; 3] {
    let arc = &board.component_parts(id).arcs[1];
    let rotation = board.component(id).unwrap().rotation;
    [rotation, arc.start_angle, arc.end_angle]
}

fn close(found: [f64; 3], expected: [f64; 3]) {
    for (a, b) in found.iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{found:?}, expected {expected:?}");
    }
}

#[test]
fn a_component_at_tenths_of_a_degree_is_saved_after_every_quarter_turn() {
    let cases = [
        (308.8, 100.1, 200.2, [38.8, 138.9, 239.0]),
        (47.2, 0.1, 318.150_133, [137.2, 137.3, 95.350_133]),
        (
            137.2,
            340.226_117,
            318.150_133,
            [227.2, 207.426_117, 185.350_133],
        ),
    ];
    for (deg, start, end, first) in cases {
        let bytes = standing(deg, start, end);
        let mut board = read(&bytes);
        let id = part(&board);
        for k in 0..5 {
            board = quarter(board, id);
            let again = read(&save("quarter", &board, &bytes));
            let expected = first.map(|a| (a + 90.0 * f64::from(k)) % 360.0);
            close(angles(&again, id), expected);
        }
    }
}

#[test]
fn a_turned_copy_is_saved_as_a_copy() {
    for (deg, start, end) in [(308.8, 0.1, 318.150_133), (137.2, 340.226_117, 200.2)] {
        let bytes = standing(deg, start, end);
        let board = read(&bytes);
        let id = part(&board);
        let source = board.component(id).unwrap().clone();
        let mut b = BoardBuilder::from_board(board.clone());
        let copy = b.add_component_copy(&source, &board.component_parts(id));
        b.translate(copy, Point::new(mil(800.0), 0));
        let mut board = b.build();
        for _ in 0..3 {
            board = quarter(board, copy);
            let again = read(&save("copy", &board, &bytes));
            let last = again.components().iter().last().unwrap().id;
            close(angles(&again, last), angles(&board, copy));
        }
    }
}

#[test]
fn an_angle_that_really_changed_is_refused() {
    let bytes = standing(47.2, 100.1, 200.2);
    let path = temp_file("refused");
    let refused = |b: BoardBuilder, what: &str| {
        let e = write_pcbdoc(&b.build(), &bytes, &path).unwrap_err();
        assert!(e.to_string().contains(what), "{e}");
        assert!(!path.exists());
    };
    for by in [0.001, 0.000_001, 0.000_000_01] {
        let board = quarter(read(&bytes), part(&read(&bytes)));
        let parts = board.component_parts(part(&board));
        let mut b = BoardBuilder::from_board(board.clone());
        b.arc_mut(parts.arcs[1].id).unwrap().end_angle += by;
        refused(b, "other change: arcs");
        let mut b = BoardBuilder::from_board(board);
        b.pad_mut(parts.pads[0].id).unwrap().rotation += by;
        refused(b, "other change: pads");
    }
}
