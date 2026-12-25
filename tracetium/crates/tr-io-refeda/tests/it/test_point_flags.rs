//! The fabrication test point flags of pads and vias: bit 0x0080 (top) and 0x0100 (bottom) of the head flags, measured in
//! the reference tool 26.10.1. They are read, stay in the file after an edit and go with a copy; a new via does not get
//! them from the via its record is copied from. Turning a part to the other side swaps them. The test points of assembly
//! have two bytes of their own in the record.

use crate::pad_via_mask_records::{pad_at, with_stream, PADS};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Point};

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr_test_points_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The sample board with the head flags of its first pad and of its via set to `flags`.
fn sample(dir: &std::path::Path, flags: u16) -> Vec<u8> {
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let file = std::fs::read(path).unwrap();
    let set = |d: &mut Vec<u8>, at: usize| d[at..at + 2].copy_from_slice(&flags.to_le_bytes());
    let file = with_stream(&file, PADS, |d| {
        let at = pad_at(d, 0) + 1;
        set(d, at);
    });
    with_stream(&file, "/Vias6/Data", |d| set(d, 6))
}

/// (top, bottom) of the first pad and of the first via.
fn points(b: &Board) -> [(bool, bool); 2] {
    let pad = b.pads().iter().next().unwrap().flags;
    let via = b.vias().iter().next().unwrap().flags;
    [pad, via].map(|f| (f.test.top, f.test.bottom))
}

fn saved(edited: &Board, file: &[u8], dir: &std::path::Path) -> Board {
    let out = dir.join("out.PcbDoc");
    write_pcbdoc(edited, file, &out).unwrap();
    read_pcbdoc_bytes("t", &std::fs::read(&out).unwrap())
        .unwrap()
        .0
}

#[test]
fn the_measured_bits_are_the_two_sides() {
    let dir = tmp("read");
    for (flags, want) in [
        (0x000c, (false, false)),
        (0x0088, (true, false)),
        (0x0108, (false, true)),
        (0x0188, (true, true)),
        (0x0008, (false, false)),
    ] {
        let (board, _) = read_pcbdoc_bytes("t", &sample(&dir, flags)).unwrap();
        assert_eq!(points(&board), [want; 2], "{flags:#06x}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_moved_board_keeps_its_test_points() {
    let dir = tmp("move");
    let file = sample(&dir, 0x0088);
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let mut b = BoardBuilder::from_board(board.clone());
    let via = board.vias().iter().next().unwrap().id;
    b.via_mut(via).unwrap().position.x += mil(10.0);
    let back = saved(&b.build(), &file, &dir);
    assert_eq!(points(&back), [(true, false); 2]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Measured on a pad of a part put on the other side: 0x0088 became 0x0108, bytes 118 and 119 of the geometry block went
/// from `01 00` to `00 01`.
#[test]
fn a_part_put_on_the_other_side_takes_its_test_points_along() {
    let dir = tmp("flip");
    let file = sample(&dir, 0x000c);
    // the first pad of the part, long enough for the assembly bytes
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let (k, pad) = board
        .pads()
        .iter()
        .enumerate()
        .find(|(_, p)| p.component.is_some())
        .unwrap();
    let (id, part) = (pad.id, pad.component.unwrap());
    let file = with_stream(&file, PADS, |d| {
        let at = pad_at(d, k);
        let len = u32::from_le_bytes(d[at - 4..at].try_into().unwrap()) as usize;
        if len < 120 {
            d.splice(at + len..at + len, vec![0; 120 - len]);
            d[at - 4..at].copy_from_slice(&120u32.to_le_bytes());
        }
        d[at + 1..at + 3].copy_from_slice(&0x0088u16.to_le_bytes());
        d[at + 118..at + 120].copy_from_slice(&[1, 0]);
    });
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let test = |b: &Board| {
        let t = b.pads().iter().find(|p| p.id == id).unwrap().flags.test;
        [t.top, t.bottom, t.assembly_top, t.assembly_bottom]
    };
    assert_eq!(test(&board), [true, false, true, false]);
    let mut b = BoardBuilder::from_board(board);
    let axis = tr_model::units::mil(500.0);
    assert!(b.flip_component(part, axis));
    let flipped = b.build();
    assert_eq!(test(&flipped), [false, true, false, true]);
    let back = saved(&flipped, &file, &dir);
    assert_eq!(test(&back), [false, true, false, true]);
    let out = std::fs::read(dir.join("out.PcbDoc")).unwrap();
    with_stream(&out, PADS, |d| {
        let at = pad_at(d, k);
        assert_eq!(d[at + 1..at + 3], 0x0108u16.to_le_bytes());
        assert_eq!(d[at + 118..at + 120], [0, 1]);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// The record of a new via or pad is copied from one of the file: the test point is the new object's own.
#[test]
fn new_pads_and_vias_are_saved_with_their_own_test_points() {
    let dir = tmp("new");
    let file = sample(&dir, 0x018c);
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let mut b = BoardBuilder::from_board(board.clone());
    let old = board.vias().iter().next().unwrap().clone();
    let at = |k: f64| Point::new(old.position.x + mil(100.0 * k), old.position.y);
    b.add_via_span(at(1.0), old.diameter, old.hole, old.from, old.to, old.net);
    let marked = b.add_via_span(at(2.0), old.diameter, old.hole, old.from, old.to, old.net);
    b.via_mut(marked).unwrap().flags.test.bottom = true;
    let like = board.pads().iter().next().unwrap().clone();
    let plain = b.add_pad_like(&like, at(3.0), "P1");
    let flags = &mut b.pad_mut(plain).unwrap().flags;
    (flags.test.top, flags.test.bottom) = (false, false);
    b.add_pad_like(&like, at(4.0), "P2");
    let back = saved(&b.build(), &file, &dir);
    let sides = |f: tr_model::PrimFlags| (f.test.top, f.test.bottom);
    let via = |k: f64| {
        back.vias()
            .iter()
            .find(|v| v.position == at(k))
            .unwrap()
            .flags
    };
    let pad = |k: f64| {
        back.pads()
            .iter()
            .find(|p| p.position == at(k))
            .unwrap()
            .flags
    };
    assert_eq!(sides(via(1.0)), (false, false));
    assert_eq!(sides(via(2.0)), (false, true));
    assert_eq!(sides(pad(3.0)), (false, false));
    assert_eq!(sides(pad(4.0)), (true, true));
    let _ = std::fs::remove_dir_all(&dir);
}
