//! Manual paste of a through-hole pad (Q-284): it is on only when the switch byte of the pad's record says so. The
//! readings below were measured in the reference tool 26.10.1 on a board with one pad per switch value.
use crate::pad_via_mask_records::{
    edit_pad, i32_at, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::units::mil;
use tr_model::{BoardBuilder, Expansion, Point};

/// Length of the tool's own geometry block; the sample's have 103 bytes.
const FULL: usize = 202;
const NO_VALUE: i32 = -999_990_000;

/// The sample with pad `k` given a full geometry block: paste value, mode byte, switch byte.
fn with_paste(file: &[u8], k: usize, (value, mode, switch): (i32, u8, u8)) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        d.splice(g + 103..g + 103, [0; FULL - 103]);
        d[g - 4..g].copy_from_slice(&(FULL as u32).to_le_bytes());
        d[g + 86..g + 90].copy_from_slice(&value.to_le_bytes());
        (d[g + 101], d[g + 185]) = (mode, switch);
    })
}

/// (length, paste value, mode byte, switch byte or `None`) of pad `k`.
fn paste(file: &[u8], k: usize) -> (usize, i32, u8, Option<u8>) {
    let d = &streams(file)[PADS];
    let g = pad_at(d, k);
    let n = usize::try_from(i32_at(d, g - 4)).unwrap();
    let block = &d[g..g + n];
    (n, i32_at(d, g + 86), d[g + 101], block.get(185).copied())
}

fn paste_mask(file: &[u8], k: usize) -> Expansion {
    let b = read(file);
    b.pad(pad_id(&b, k)).unwrap().paste_mask
}

#[test]
fn the_switch_turns_a_manual_paste_on_and_says_whether_its_value_counts() {
    let t = Tmp::new("th_read");
    let sample = t.sample();
    // the values with paste on one side at least and a value that counts, resp. with 0 instead of the value
    let own = [8, 10, 11, 16, 18, 19, 24, 26, 27];
    let zero = [9, 12, 13, 14, 15, 17, 20, 21, 22, 23, 25, 28, 29, 30, 31];
    for switch in 0..32u8 {
        let file = with_paste(&sample, HOLE_PAD, (10_000, 2, switch));
        let want = if own.contains(&switch) {
            Expansion::Manual(mil(1.0))
        } else if zero.contains(&switch) {
            Expansion::Manual(0)
        } else {
            assert!(switch < 8);
            Expansion::None
        };
        assert_eq!(paste_mask(&file, HOLE_PAD), want, "switch {switch}");
        // one side only: said, not hidden
        let skipped = read_pcbdoc_bytes("t", &file).unwrap().1.skipped;
        let one = skipped.iter().any(|s| s.contains("on one side only"));
        assert_eq!(one, (8..24).contains(&switch), "switch {switch}");
        // the rules decide otherwise
        let file = with_paste(&sample, HOLE_PAD, (10_000, 1, switch));
        assert_eq!(paste_mask(&file, HOLE_PAD), Expansion::FromRules);
    }
}

#[test]
fn a_manual_paste_in_a_record_without_the_switch_is_off() {
    let t = Tmp::new("th_short");
    let file = with_stream(&t.sample(), PADS, |d| {
        for k in [HOLE_PAD, SMD_PAD] {
            let g = pad_at(d, k);
            d[g + 86..g + 90].copy_from_slice(&10_000i32.to_le_bytes());
            d[g + 101] = 2;
        }
    });
    assert_eq!(paste_mask(&file, HOLE_PAD), Expansion::None);
    // a surface pad needs no switch
    assert_eq!(paste_mask(&file, SMD_PAD), Expansion::Manual(mil(1.0)));
}

#[test]
fn a_short_record_grows_to_the_full_block_when_its_pad_gets_a_manual_paste() {
    let t = Tmp::new("th_grow");
    let file = t.sample();
    assert_eq!(paste(&file, HOLE_PAD).0, 103);
    let b = edit_pad(&file, HOLE_PAD, |p| {
        p.paste_mask = Expansion::Manual(mil(1.0))
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(paste(&out, HOLE_PAD), (FULL, 10_000, 2, Some(27)));
    assert_eq!(paste_mask(&out, HOLE_PAD), Expansion::Manual(mil(1.0)));
    // only this record changed, and of its old bytes only the paste
    let (a, z) = (&streams(&file)[PADS], &streams(&out)[PADS]);
    let g = pad_at(a, HOLE_PAD);
    assert_eq!(a.len() + FULL - 103, z.len());
    assert_eq!(a[..g - 4], z[..g - 4]);
    assert_eq!(a[g + 103..], z[g + FULL..], "the records after it");
    let diff: Vec<_> = (0..103).filter(|i| a[g + i] != z[g + i]).collect();
    assert!(diff.iter().all(|i| (86..90).contains(i) || *i == 101));
    // the solder mask stays one value for both sides
    assert_eq!((z[g + 120], i32_at(z, g + 121)), (0, i32_at(a, g + 90)));

    // off again, and back to the rules
    let b = edit_pad(&out, HOLE_PAD, |p| p.paste_mask = Expansion::None);
    let off = t.save(&b, &out).unwrap();
    let (n, value, mode, switch) = paste(&off, HOLE_PAD);
    assert_eq!((n, mode, switch), (FULL, 2, Some(1)));
    assert!((value - NO_VALUE).abs() <= 1, "{value}");
    let b = edit_pad(&out, HOLE_PAD, |p| p.paste_mask = Expansion::FromRules);
    let ruled = t.save(&b, &out).unwrap();
    assert_eq!(paste(&ruled, HOLE_PAD), (FULL, 0, 1, Some(1)));

    // no other change makes a record longer
    let b = edit_pad(&file, HOLE_PAD, |p| {
        p.solder_mask = Expansion::Manual(mil(2.0))
    });
    assert_eq!(paste(&t.save(&b, &file).unwrap(), HOLE_PAD).0, 103);
}

#[test]
fn a_new_value_keeps_the_side_the_paste_is_on() {
    let t = Tmp::new("th_sides");
    let sample = t.sample();
    // (switch before, after): top only, bottom only as the tool writes it – its value would be lost there –, both,
    // and off, which turns both sides on
    for (before, after) in [(11, 11), (17, 19), (27, 27), (1, 27), (15, 11)] {
        let file = with_paste(&sample, HOLE_PAD, (NO_VALUE, 2, before));
        let b = edit_pad(&file, HOLE_PAD, |p| {
            p.paste_mask = Expansion::Manual(mil(2.0))
        });
        let out = t.save(&b, &file).unwrap();
        assert_eq!(
            paste(&out, HOLE_PAD),
            (FULL, 20_000, 2, Some(after)),
            "from {before}"
        );
        assert_eq!(paste_mask(&out, HOLE_PAD), Expansion::Manual(mil(2.0)));
    }
}

#[test]
fn paste_on_one_side_goes_to_the_other_side_with_a_flipped_part() {
    let t = Tmp::new("th_flip");
    for (before, after) in [(11, 19), (19, 11), (27, 27), (1, 1)] {
        let file = with_paste(&t.sample(), HOLE_PAD, (10_000, 2, before));
        // the pad belongs to the part of the first pad
        let file = with_stream(&file, PADS, |d| {
            let (from, to) = (pad_at(d, 0) + 7, pad_at(d, HOLE_PAD) + 7);
            d.copy_within(from..from + 2, to);
        });
        let mut b = BoardBuilder::from_board(read(&file));
        let part = b.board().components().iter().next().unwrap().clone();
        assert!(b.flip_component(part.id, part.position.x));
        let out = t.save(&b.build(), &file).unwrap();
        let switch = Some(after);
        assert_eq!(paste(&out, HOLE_PAD), (FULL, 10_000, 2, switch), "{before}");
    }
}

#[test]
fn a_surface_pad_gets_the_switch_the_tool_writes() {
    let t = Tmp::new("smd_switch");
    let sample = t.sample();
    let on = Expansion::Manual(mil(1.0));
    for (before, new, after) in [
        ((-10_000, 1, 3), on, (10_000, 3)),
        ((NO_VALUE, 2, 1), on, (10_000, 3)),
        ((10_000, 2, 3), Expansion::None, (NO_VALUE, 1)),
    ] {
        let file = with_paste(&sample, SMD_PAD, before);
        let b = edit_pad(&file, SMD_PAD, |p| p.paste_mask = new);
        let (n, value, mode, switch) = paste(&t.save(&b, &file).unwrap(), SMD_PAD);
        assert_eq!((n, mode, switch), (FULL, 2, Some(after.1)), "{before:?}");
        assert!((value - after.0).abs() <= 1, "{value}");
    }
}

/// `file` with a copy of pad `k`, saved: the copy is the last pad.
fn with_copy(t: &Tmp, file: &[u8], k: usize) -> (Vec<u8>, usize) {
    let mut b = BoardBuilder::from_board(read(file));
    let like = b.board().pad(pad_id(b.board(), k)).unwrap().clone();
    b.add_pad_like(&like, like.position + Point::mil(300.0, 0.0), "9");
    let last = b.board().pads().iter().count() - 1;
    (t.save(&b.build(), file).unwrap(), last)
}

/// Two pads the model holds as equal, the first with paste or solder opening on one side only: a copy of the second
/// must not get the record of the first.
#[test]
fn a_copied_pad_does_not_lose_one_side_to_an_equal_pad_before_it() {
    let t = Tmp::new("th_copy");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    // (paste switch, tenting bits, own solder value for the bottom side) of the first pad
    for first in [
        (11, 0, 0),
        (19, 0, 0),
        (27, 0x20, 0),
        (27, 0x40, 0),
        (27, 0, 1),
    ] {
        let mut file = sample.clone();
        for (k, (switch, tented, own)) in [(HOLE_PAD, first), (twin, (27, 0, 0))] {
            file = with_paste(&file, k, (10_000, 2, switch));
            file = with_stream(&file, PADS, |d| {
                let g = pad_at(d, k);
                d[g + 90..g + 94].copy_from_slice(&20_000i32.to_le_bytes());
                d[g + 102] = 2;
                d[g + 1] = (d[g + 1] & !0x60) | tented;
                d[g + 120] = own;
            });
        }
        let (out, last) = with_copy(&t, &file, twin);
        assert_eq!(paste(&out, last), (FULL, 10_000, 2, Some(27)), "{first:?}");
        let d = &streams(&out)[PADS];
        let g = pad_at(d, last);
        assert_eq!((d[g + 1] & 0x60, d[g + 120]), (0, 0), "{first:?}");
    }
    // when no other record fits, the one-sided one is still a source
    let file = with_paste(&t.sample(), HOLE_PAD, (10_000, 2, 11));
    let (out, last) = with_copy(&t, &file, HOLE_PAD);
    assert_eq!(paste(&out, last), (FULL, 10_000, 2, Some(11)));
}
