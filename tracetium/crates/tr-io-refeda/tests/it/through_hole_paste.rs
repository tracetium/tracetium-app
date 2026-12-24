//! Manual paste of a through-hole pad (Q-284): it is on only when the switch byte of the pad's record says so. The
//! readings below were measured in the reference tool 26.10.1 on a board with one pad per switch value.
use crate::pad_via_mask_records::{
    edit_pad, i32_at, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use crate::paste_switch::{paste, with_paste, FULL, NO_VALUE};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::units::mil;
use tr_model::{BoardBuilder, Expansion, Point};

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

/// `file` with a copy of pad `k`, saved: the copy is the last pad.
fn with_copy(t: &Tmp, file: &[u8], k: usize) -> (Vec<u8>, usize) {
    try_copy(t, file, k).unwrap()
}

fn try_copy(t: &Tmp, file: &[u8], k: usize) -> Result<(Vec<u8>, usize), String> {
    let mut b = BoardBuilder::from_board(read(file));
    let like = b.board().pad(pad_id(b.board(), k)).unwrap().clone();
    b.add_pad_like(&like, like.position + Point::mil(300.0, 0.0), "9");
    let last = b.board().pads().iter().count() - 1;
    Ok((t.save(&b.build(), file)?, last))
}

/// Pad `k` with a manual paste of 1 mil and solder mask of 2 mil: (paste switch, tenting bits, bottom solder value of
/// its own).
fn with_sides(file: &[u8], k: usize, (switch, tented, own): (u8, u8, Option<i32>)) -> Vec<u8> {
    with_stream(&with_paste(file, k, (10_000, 2, switch)), PADS, |d| {
        let g = pad_at(d, k);
        d[g + 90..g + 94].copy_from_slice(&20_000i32.to_le_bytes());
        d[g + 102] = 2;
        d[g + 1] = (d[g + 1] & !0x60) | tented;
        d[g + 120] = own.is_some().into();
        d[g + 121..g + 125].copy_from_slice(&own.unwrap_or(20_000).to_le_bytes());
    })
}

/// Two pads the model holds as equal, the first with paste or solder opening on one side only: a copy of the second
/// must not get the record of the first.
#[test]
fn a_copied_pad_does_not_lose_one_side_to_an_equal_pad_before_it() {
    let t = Tmp::new("th_copy");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    for first in [
        (11, 0, None),
        (19, 0, None),
        (27, 0x20, None),
        (27, 0x40, None),
        (27, 0, Some(0)),
    ] {
        let file = with_sides(&sample, HOLE_PAD, first);
        let file = with_sides(&file, twin, (27, 0, None));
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

/// A bottom value of its own that equals the top one is no difference: such a pad is the source, not the one with paste
/// on top only that stands before it.
#[test]
fn an_equal_bottom_value_of_its_own_keeps_both_sides_of_a_copy() {
    let t = Tmp::new("th_copy_equal");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    let file = with_sides(&sample, HOLE_PAD, (11, 0, None));
    let file = with_sides(&file, twin, (27, 0, Some(20_000)));
    let (out, last) = with_copy(&t, &file, twin);
    assert_eq!(paste(&out, last), (FULL, 10_000, 2, Some(27)));
}

/// Only pads whose sides differ, each in its own way: which one was copied is not known, so nothing is saved
/// (`Tmp::save` checks that the file stays). Pads that differ alike are a source.
#[test]
fn a_copy_whose_sides_are_not_known_is_refused() {
    let t = Tmp::new("th_copy_refused");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    let with = |a, b| with_sides(&with_sides(&sample, HOLE_PAD, a), twin, b);
    for (a, b) in [
        ((11, 0, None), (19, 0, None)),
        ((11, 0, None), (27, 0, Some(0))),
        ((27, 0, Some(5_000)), (27, 0, Some(0))),
        ((11, 0, None), (11, 0x40, None)),
    ] {
        for k in [HOLE_PAD, twin] {
            let e = try_copy(&t, &with(a, b), k).unwrap_err();
            assert!(
                e.contains("new pad 9") && e.contains("top and bottom"),
                "{e}"
            );
        }
    }
    let alike = with((11, 0, None), (11, 0, None));
    let (out, last) = with_copy(&t, &alike, twin);
    assert_eq!(paste(&out, last), (FULL, 10_000, 2, Some(11)));
}

/// Lengthened records get an id: the same edit always gives the same file, two pads never the same id.
#[test]
fn the_same_edit_gives_the_same_bytes() {
    let t = Tmp::new("th_same_bytes");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    let mut b = BoardBuilder::from_board(read(&sample));
    for k in [HOLE_PAD, twin] {
        let id = pad_id(b.board(), k);
        b.pad_mut(id).unwrap().paste_mask = Expansion::Manual(mil(1.0));
    }
    let b = b.build();
    let out = t.save(&b, &sample).unwrap();
    // the container around the streams holds the time of each save
    assert_eq!(streams(&out), streams(&t.save(&b, &sample).unwrap()));
    let d = &streams(&out)[PADS];
    let id = |k| {
        let g = pad_at(d, k) + 126;
        d[g..g + 16].to_vec()
    };
    assert_ne!(id(HOLE_PAD), id(twin));
    assert_eq!(
        (id(twin)[7] >> 4, id(twin)[8] >> 6),
        (4, 2),
        "a random-form id"
    );
}
