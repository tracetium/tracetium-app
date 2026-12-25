//! A free pad whose solder mask is closed on one side goes to the other side of the board (Edit › Move › Flip
//! Selection): the closed side goes with it, also where nothing else about the pad changes.
use crate::pad_via_mask_records::{pad_at, pad_id, read, with_stream, Tmp, HOLE_PAD, PADS};
use tr_model::{BoardBuilder, Side};

/// Tenting bits of a pad record: top, bottom.
const CLOSED: [(u8, Side); 2] = [(0x20, Side::Top), (0x40, Side::Bottom)];

#[test]
fn a_mask_closed_on_one_side_is_closed_on_the_other_after_a_flip() {
    let t = Tmp::new("flip");
    // turned by 90 or 270 degrees, a pad looks the same from both sides; by 0 it does not
    for angle in [0.0f64, 90.0, 270.0] {
        for (bit, side) in CLOSED {
            let file = with_stream(&t.sample(), PADS, |d| {
                let g = pad_at(d, HOLE_PAD);
                d[g + 1] = (d[g + 1] & !0x60) | bit;
                d[g + 52..g + 60].copy_from_slice(&angle.to_le_bytes());
                d[g + 90..g + 94].copy_from_slice(&(-30_000i32).to_le_bytes());
                d[g + 102] = 2;
            });
            let board = read(&file);
            let id = pad_id(&board, HOLE_PAD);
            let pad = board.pad(id).unwrap();
            assert_eq!((pad.rotation, pad.mask_sides().tented), (angle, Some(side)));
            let mut b = BoardBuilder::from_board(board.clone());
            b.flip_object(id.into(), pad.position.x);
            let flipped = b.build();
            let back = read(&t.save(&flipped, &file).unwrap());
            let now = back.pads().iter().nth(HOLE_PAD).unwrap();
            assert_eq!(
                now.mask_sides().tented,
                Some(side.flip()),
                "{angle} {side:?}"
            );
            assert_eq!(now.rotation, flipped.pad(id).unwrap().rotation);
            // the second flip gives the file back
            let mut b = BoardBuilder::from_board(back);
            b.flip_object(id.into(), pad.position.x);
            let saved = t.save(&flipped, &file).unwrap();
            assert_eq!(
                read(&t.save(&b.build(), &saved).unwrap()).pads(),
                board.pads()
            );
        }
    }
}
