//! A pad whose copper stands beside its hole ("Copper Offset"), as measured in the reference tool on 36 pads: the file
//! holds one shift in the axes of the pad, in two tables of 32 values, x and y, in the per-layer block.
use crate::pad_via_mask_records::{
    edit_pad, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_model::units::{mil, UNITS_PER_MIL};
use tr_model::{BoardBuilder, PadShape, PadStack, Point};

const X: usize = 275;
const Y: usize = 403;

/// `file` with a per-layer block of `len` bytes for pad `k`; entry i of the tables holds `shift(i)`, in 1/10000 mil.
fn with_table(file: &[u8], k: usize, len: usize, shift: impl Fn(usize) -> (i32, i32)) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        let len_at = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
        let per = g + len_at(g - 4);
        let mut block = vec![0u8; len];
        for i in 0..32 {
            let (x, y) = shift(i);
            for (at, v) in [(X + 4 * i, x), (Y + 4 * i, y)] {
                if let Some(b) = block.get_mut(at..at + 4) {
                    b.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        let old = per..per + 4 + len_at(per);
        d.splice(old, (len as u32).to_le_bytes().into_iter().chain(block));
    })
}

fn with_shift(file: &[u8], k: usize, (x, y): (i32, i32)) -> Vec<u8> {
    with_table(file, k, 651, |_| (x * 10_000, y * 10_000))
}

/// The 32 shifts of pad record `k`, in 1/10000 mil.
fn table(file: &[u8], k: usize) -> Vec<(i32, i32)> {
    let d = streams(file).remove(PADS).unwrap();
    let g = pad_at(&d, k);
    let len = u32::from_le_bytes(d[g - 4..g].try_into().unwrap()) as usize;
    let at = |o: usize| {
        let at = g + len + 4 + o;
        i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    };
    (0..32).map(|i| (at(X + 4 * i), at(Y + 4 * i))).collect()
}

/// The offsets of the shapes of a pad: one of an SMD pad, top, middle and bottom of a pad with a hole.
fn offsets(p: &tr_model::Pad) -> Vec<Point> {
    let of = |s: &PadShape| match s {
        PadShape::Simple { offset, .. } => *offset,
        other => panic!("{other:?}"),
    };
    match &p.stack {
        PadStack::Smd { shape, .. } => vec![of(shape)],
        PadStack::Through {
            top, mid, bottom, ..
        } => vec![of(top), of(mid), of(bottom)],
    }
}

fn mils(x: i64, y: i64) -> Point {
    Point::new(x * UNITS_PER_MIL, y * UNITS_PER_MIL)
}

#[test]
fn the_shift_is_read_for_every_layer_of_any_pad() {
    let t = Tmp::new("shift-read");
    let sample = t.sample();
    for (x, y) in [(15, 7), (-12, 9), (11, -6), (-13, -8)] {
        for (k, layers) in [(HOLE_PAD, 3), (SMD_PAD, 1), (0, 1)] {
            let b = read(&with_shift(&sample, k, (x, y)));
            for (i, p) in b.pads().iter().enumerate() {
                let want = if i == k {
                    vec![mils(x.into(), y.into()); layers]
                } else {
                    vec![Point::ORIGIN; offsets(p).len()]
                };
                assert_eq!(offsets(p), want, "pad {i} of {x}/{y} at {k}");
            }
            // the pad stands at its hole, whatever its copper does
            let was = read(&sample);
            let at = |b: &tr_model::Board| b.pad(pad_id(b, k)).unwrap().position;
            assert_eq!(at(&b), at(&was));
        }
    }
}

/// Only the last entry counts; a block that ends inside a table has no shift there, and no value overflows.
#[test]
fn the_last_entry_counts_and_a_short_block_is_no_error() {
    let t = Tmp::new("shift-last");
    let sample = t.sample();
    let first = |file: &[u8]| {
        let b = read(file);
        offsets(b.pad(pad_id(&b, HOLE_PAD)).unwrap())[0]
    };
    let mixed = with_table(&sample, HOLE_PAD, 681, |i| {
        if i == 31 {
            (60_000, -110_000)
        } else {
            (150_000, 70_000)
        }
    });
    assert_eq!(first(&mixed), mils(6, -11));
    for (len, want) in [
        (696, mils(5, 5)),
        (531, mils(5, 5)),
        (530, mils(5, 0)),
        (403, mils(5, 0)),
        (402, Point::ORIGIN),
        (275, Point::ORIGIN),
        (0, Point::ORIGIN),
    ] {
        let file = with_table(&sample, HOLE_PAD, len, |_| (50_000, 50_000));
        assert_eq!(first(&file), want, "{len}");
    }
    let far = with_table(&sample, HOLE_PAD, 651, |_| (i32::MIN, i32::MAX));
    let unit = UNITS_PER_MIL / 10_000;
    let want = Point::new(i64::from(i32::MIN) * unit, i64::from(i32::MAX) * unit);
    assert_eq!(first(&far), want);
}

/// Moving or turning a pad leaves the shift in the file; flipping its part changes the sign of y on every layer.
#[test]
fn a_moved_turned_or_flipped_pad_keeps_its_shift() {
    let t = Tmp::new("shift-save");
    let file = with_shift(&with_shift(&t.sample(), HOLE_PAD, (15, 7)), 0, (-12, 9));
    let moved = edit_pad(&file, HOLE_PAD, |p| {
        p.position = p.position + Point::new(mil(40.0), mil(80.0));
    });
    let saved = t.save(&moved, &file).unwrap();
    assert_eq!(table(&saved, HOLE_PAD), [(150_000, 70_000); 32]);
    assert_eq!(table(&saved, 0), [(-120_000, 90_000); 32]);
    let part = |f: &dyn Fn(&mut BoardBuilder, tr_model::ComponentId) -> bool| {
        let b = read(&file);
        let c = b.pad(pad_id(&b, 0)).unwrap().component.unwrap();
        let mut b = BoardBuilder::from_board(b);
        assert!(f(&mut b, c));
        t.save(&b.build(), &file).unwrap()
    };
    let turned = part(&|b, c| b.rotate_component(c, Point::ORIGIN, 90.0));
    assert_eq!(table(&turned, 0), [(-120_000, 90_000); 32]);
    let flipped = part(&|b, c| b.flip_component(c, 0));
    assert_eq!(table(&flipped, 0), [(-120_000, -90_000); 32]);
    let b = read(&flipped);
    assert_eq!(offsets(b.pad(pad_id(&b, 0)).unwrap()), [mils(-12, -9)]);
    // twice = as it was
    let c = b.pad(pad_id(&b, 0)).unwrap().component.unwrap();
    let mut b = BoardBuilder::from_board(b);
    assert!(b.flip_component(c, 0));
    let back = t.save(&b.build(), &flipped).unwrap();
    assert_eq!(table(&back, 0), [(-120_000, 90_000); 32]);
}

/// The flip changes only a table that lies whole inside the block, the one the reader takes the shift from: a block
/// that ends inside or before the table of y keeps its bytes and its length, and the pad is read as before the save.
#[test]
fn a_flip_stays_inside_a_short_block() {
    let t = Tmp::new("shift-short");
    let sample = t.sample();
    let block = |file: &[u8]| {
        let d = streams(file).remove(PADS).unwrap();
        let g = pad_at(&d, 0);
        let len_at = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
        let per = g + len_at(g - 4);
        d[per + 4..per + 4 + len_at(per)].to_vec()
    };
    for len in [531, 530, 404, 403, 402, 275, 0] {
        let file = with_table(&sample, 0, len, |i| (50_000, 70_000 + i as i32));
        let b = read(&file);
        let c = b.pad(pad_id(&b, 0)).unwrap().component.unwrap();
        let mut b = BoardBuilder::from_board(b);
        assert!(b.flip_component(c, 0));
        let saved = t
            .save(&b.build(), &file)
            .unwrap_or_else(|e| panic!("{len}: {e}"));
        let (was, now) = (block(&file), block(&saved));
        assert_eq!(now.len(), len);
        let ys = |blk: &[u8]| blk.get(Y..).unwrap_or(&[]).to_vec();
        if len == 531 {
            let want: Vec<u8> = (0..32i32)
                .flat_map(|i| (-70_000 - i).to_le_bytes())
                .collect();
            assert_eq!(ys(&now), want);
            let b = read(&saved);
            let unit = UNITS_PER_MIL / 10_000;
            assert_eq!(
                offsets(b.pad(pad_id(&b, 0)).unwrap()),
                [Point::new(50_000 * unit, -70_031 * unit)]
            );
        } else {
            assert_eq!(ys(&now), ys(&was), "{len}");
        }
        // the x of the shift is never touched
        let xs = |blk: &[u8]| blk.get(X..Y.min(blk.len())).unwrap_or(&[]).to_vec();
        assert_eq!(xs(&now), xs(&was), "{len}");
    }
}

/// A y of the shift that has no opposite value (a damaged file) refuses the flip with a message that names the shift;
/// the same value in x, or in a pad that is not flipped, is saved as it is.
#[test]
fn a_shift_without_an_opposite_value_refuses_the_flip() {
    let t = Tmp::new("shift-min");
    let sample = t.sample();
    let flip = |file: &[u8]| {
        let b = read(file);
        let c = b.pad(pad_id(&b, 0)).unwrap().component.unwrap();
        let mut b = BoardBuilder::from_board(b);
        assert!(b.flip_component(c, 0));
        t.save(&b.build(), file)
    };
    for bad in [0, 17, 31] {
        let y = |i: usize| if i == bad { i32::MIN } else { 90_000 };
        let e = flip(&with_table(&sample, 0, 651, |i| (-120_000, y(i)))).unwrap_err();
        assert!(e.contains("copper shift"), "{bad}: {e}");
    }
    let saved = flip(&with_table(&sample, 0, 651, |_| (i32::MIN, i32::MAX))).unwrap();
    assert_eq!(table(&saved, 0), [(i32::MIN, -i32::MAX); 32]);
    let other = with_table(&sample, HOLE_PAD, 651, |_| (0, i32::MIN));
    assert!(flip(&other).is_ok());
}

/// A copy takes the record of the pad it was made from, with its shift; a new pad of the same size without one does not
/// get it; one with a shift no pad of the file has is refused, not written without it.
#[test]
fn a_new_pad_gets_the_shift_it_has_or_is_refused() {
    let t = Tmp::new("shift-copy");
    let file = with_shift(&t.sample(), HOLE_PAD, (15, 7));
    for (shift, written) in [((15, 7), true), ((0, 0), true), ((1, 1), false)] {
        let b = read(&file);
        let of = b.pad(pad_id(&b, HOLE_PAD)).unwrap().clone();
        let mut b = BoardBuilder::from_board(b);
        let PadStack::Through { top, .. } = &of.stack else {
            panic!("a pad with a hole")
        };
        let mut land = top.clone();
        if let PadShape::Simple { offset, .. } = &mut land {
            *offset = mils(shift.0, shift.1);
        }
        let at = of.position + Point::new(mil(120.0), 0);
        let id = b.add_th_pad(None, "9", at, land, of.hole.unwrap(), None);
        let p = b.pad_mut(id).unwrap();
        (p.solder_mask, p.paste_mask) = (of.solder_mask, of.paste_mask);
        let saved = t.save(&b.build(), &file);
        assert_eq!(saved.is_ok(), written, "{shift:?}: {:?}", saved.err());
        if let Ok(saved) = saved {
            let b = read(&saved);
            let new = b.pads().iter().find(|p| p.name == "9").unwrap();
            assert_eq!(offsets(new), [mils(shift.0, shift.1); 3]);
        }
    }
}
