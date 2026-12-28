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
    let mut b = BoardBuilder::from_board(read(file));
    let like = b.board().pad(pad_id(b.board(), k)).unwrap().clone();
    b.add_pad_like(&like, like.position + Point::mil(300.0, 0.0), "9");
    let last = b.board().pads().iter().count() - 1;
    (t.save(&b.build(), file).unwrap(), last)
}

/// Pad `k` with a manual paste of 1 mil and solder mask of 2 mil: (paste switch, tenting bits, bottom solder value of
/// its own).
fn with_sides(file: &[u8], k: usize, (switch, tented, own): (u8, u8, Option<i32>)) -> Vec<u8> {
    let full = paste(file, k).0 == FULL;
    let file = if full {
        file.to_vec()
    } else {
        with_paste(file, k, (10_000, 2, switch))
    };
    with_stream(&file, PADS, |d| {
        let g = pad_at(d, k);
        d[g + 185] = switch;
        // a full record need not have the paste value yet
        d[g + 86..g + 90].copy_from_slice(&10_000i32.to_le_bytes());
        d[g + 101] = 2;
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

/// What a saved pad has on each side: paste switch, tenting bits, bottom value of its own.
fn sides_of(file: &[u8], k: usize) -> (u8, u8, Option<i32>) {
    let d = &streams(file)[PADS];
    let g = pad_at(d, k);
    let own = (d[g + 120] == 1).then(|| i32_at(d, g + 121));
    (d[g + 185], d[g + 1] & 0x60, own)
}

/// Two pads that differ in the sides of their masks only: a copy of each has what the pad it was made from has,
/// whichever stands first and also when the copy is copied again.
#[test]
fn a_copy_has_the_sides_of_the_pad_it_was_made_from() {
    let t = Tmp::new("th_copy_sides");
    let (sample, twin) = with_copy(&t, &t.sample(), HOLE_PAD);
    for (a, b) in [
        ((11, 0, None), (27, 0, None)),
        ((19, 0, None), (27, 0, None)),
        ((11, 0, None), (19, 0, None)),
        ((11, 0, None), (27, 0, Some(20_000))),
        ((27, 0, Some(5_000)), (27, 0, None)),
        ((27, 0, Some(5_000)), (27, 0, Some(0))),
        ((27, 0, Some(NO_VALUE)), (27, 0, None)),
        ((27, 0x20, None), (27, 0x40, None)),
        ((11, 0, None), (11, 0x40, None)),
    ] {
        for (a, b) in [(a, b), (b, a)] {
            let file = with_sides(&with_sides(&sample, HOLE_PAD, a), twin, b);
            for (k, want) in [(HOLE_PAD, a), (twin, b)] {
                let (out, last) = with_copy(&t, &file, k);
                assert_eq!(sides_of(&out, last), want, "{a:?} {b:?}");
                let (out, last) = with_copy(&t, &out, last);
                assert_eq!(sides_of(&out, last), want, "again {a:?} {b:?}");
            }
        }
    }
    // paste on, but its value does not count (switch 9: 0 on top only, read as such): not the same as closed
    let file = with_sides(
        &with_sides(&sample, HOLE_PAD, (9, 0, None)),
        twin,
        (27, 0, None),
    );
    let file = with_stream(&file, PADS, |d| {
        for (k, v) in [(HOLE_PAD, NO_VALUE), (twin, 0)] {
            let g = pad_at(d, k);
            d[g + 86..g + 90].copy_from_slice(&v.to_le_bytes());
        }
    });
    for (k, want) in [(HOLE_PAD, 9), (twin, 27)] {
        let (out, last) = with_copy(&t, &file, k);
        assert_eq!(sides_of(&out, last).0, want);
    }
}

/// The original is gone or was changed, or the copy comes from another file: with no pad of the same sides in this one
/// nothing is saved (`Tmp::save` checks that the file stays).
#[test]
fn a_copy_whose_sides_the_file_does_not_have_is_refused() {
    let t = Tmp::new("th_copy_refused");
    let from = with_sides(&t.sample(), HOLE_PAD, (11, 0, None));
    let like = read(&from);
    let like = like.pad(pad_id(&like, HOLE_PAD)).unwrap();
    let file = with_sides(&t.sample(), HOLE_PAD, (27, 0, None));
    let mut b = BoardBuilder::from_board(read(&file));
    b.add_pad_like(like, Point::mil(300.0, 100.0), "9");
    let e = t.save(&b.build(), &file).unwrap_err();
    assert!(
        e.contains("pad 9 at 300.0, 100.0 mil") && e.contains("delete the copy"),
        "{e}"
    );
    // cut and pasted in the file it is from: its record is still there
    let mut b = BoardBuilder::from_board(read(&from));
    b.add_pad_like(like, Point::mil(300.0, 100.0), "9");
    b.remove(like.id);
    let out = t.save(&b.build(), &from).unwrap();
    let last = read(&out).pads().iter().count() - 1;
    assert_eq!(sides_of(&out, last), (11, 0, None));
}

/// A new pad that is no copy has equal sides: a pad with paste on one side only is no source for it.
#[test]
fn a_placed_pad_does_not_take_one_sided_masks() {
    let t = Tmp::new("th_placed");
    let file = with_sides(&t.sample(), HOLE_PAD, (11, 0, None));
    let mut b = BoardBuilder::from_board(read(&file));
    let mut like = b.board().pad(pad_id(b.board(), HOLE_PAD)).unwrap().clone();
    like.read_sides = Default::default();
    b.add_pad_like(&like, Point::mil(300.0, 100.0), "9");
    let e = t.save(&b.build(), &file).unwrap_err();
    assert!(e.contains("in the file"), "{e}");
}

/// The sides of a flipped part's pad change with it, so a copy made after the flip is not saved with the old ones.
#[test]
fn a_flip_turns_the_sides_a_copy_gets() {
    let t = Tmp::new("th_flip_copy");
    let file = with_sides(&t.sample(), HOLE_PAD, (11, 0x40, None));
    let file = with_stream(&file, PADS, |d| {
        let (from, to) = (pad_at(d, 0) + 7, pad_at(d, HOLE_PAD) + 7);
        d.copy_within(from..from + 2, to);
    });
    let mut b = BoardBuilder::from_board(read(&file));
    let part = b.board().components().iter().next().unwrap().clone();
    assert!(b.flip_component(part.id, part.position.x));
    let flipped = b.board().pad(pad_id(b.board(), HOLE_PAD)).unwrap().clone();
    let out = t.save(&b.build(), &file).unwrap();
    let again = read(&out);
    let read_back = again.pad(pad_id(&again, HOLE_PAD)).unwrap();
    assert_eq!(read_back.mask_sides(), flipped.mask_sides());
    let (out, last) = with_copy(&t, &out, HOLE_PAD);
    assert_eq!(sides_of(&out, last), (19, 0x20, None));
}

/// The same for a copied part: of two alike parts the one with the same sides is the source.
#[test]
fn a_copied_part_keeps_the_sides_of_its_pads() {
    let t = Tmp::new("th_copy_part");
    let file = with_sides(&t.sample(), HOLE_PAD, (27, 0, None));
    let file = with_stream(&file, PADS, |d| {
        let (from, to) = (pad_at(d, 0) + 7, pad_at(d, HOLE_PAD) + 7);
        d.copy_within(from..from + 2, to);
    });
    // `file` with a copy of the part that owns pad `k`, and the index of that pad's copy
    let copy = |file: &[u8], k: usize, name: &str| {
        let mut b = BoardBuilder::from_board(read(file));
        let pad = b.board().pad(pad_id(b.board(), k)).unwrap().clone();
        let part = b.board().component(pad.component.unwrap()).unwrap().clone();
        let mut parts = b.board().component_parts(part.id);
        for x in &mut parts.texts {
            if x.role == tr_model::TextRole::Designator {
                x.text = name.into();
            }
        }
        let new = b.add_component_copy(&part, &parts);
        b.component_mut(new).unwrap().designator = name.into();
        b.translate(new, Point::mil(0.0, 700.0));
        let at = |p: &tr_model::Pad| p.component == Some(new) && p.hole.is_some();
        let k = b.board().pads().iter().position(at).unwrap();
        (t.save(&b.build(), file).unwrap(), k)
    };
    let (two, second) = copy(&file, HOLE_PAD, "X8");
    assert_eq!(sides_of(&two, second), (27, 0, None));
    let two = with_sides(&two, HOLE_PAD, (11, 0, Some(5_000)));
    for (k, want) in [(HOLE_PAD, (11, 0, Some(5_000))), (second, (27, 0, None))] {
        let (out, last) = copy(&two, k, "X9");
        assert_eq!(sides_of(&out, last), want);
    }
}

/// Lengthened records get an id: the same edit always gives the same content, two lengthened pads different ids.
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
