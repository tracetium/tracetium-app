//! Q-284 – solder mask "From Hole Edge" in the records: pad geometry byte 125 and via byte 258, the rule key
//! SOLDERMASKFROMHOLE (measured in the reference tool 26.10.1).
use crate::pad_via_mask_records::{
    edit_pad, edit_via, i32_at, pad_at, pad_id, read, streams, via_id, with_stream, Tmp, HOLE_PAD,
    PADS, SMD_PAD, VIAS,
};
use crate::paste_switch::{with_paste, FULL};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::units::mil;
use tr_model::{Expansion, Side};

const FROM_HOLE: Expansion = Expansion::FromHole(5 * tr_model::units::UNITS_PER_MIL);

/// A full geometry block of pad `k` with solder value, mode and the switch.
fn with_pad(file: &[u8], k: usize, (value, mode, switch): (i32, u8, u8)) -> Vec<u8> {
    let file = with_paste(file, k, (0, 1, 1));
    with_stream(&file, PADS, |d| {
        let g = pad_at(d, k);
        d[g + 90..g + 94].copy_from_slice(&value.to_le_bytes());
        d[g + 121..g + 125].copy_from_slice(&value.to_le_bytes());
        (d[g + 102], d[g + 125]) = (mode, switch);
    })
}

fn with_via(file: &[u8], (value, mode, switch): (i32, u8, u8)) -> Vec<u8> {
    with_stream(file, VIAS, |d| {
        d[5 + 54..5 + 58].copy_from_slice(&value.to_le_bytes());
        d[5 + 242..5 + 246].copy_from_slice(&value.to_le_bytes());
        (d[5 + 66], d[5 + 258]) = (mode, switch);
    })
}

/// (value, mode, bottom value, switch) in the file.
fn pad_bytes(file: &[u8], k: usize) -> (i32, u8, i32, u8) {
    let d = &streams(file)[PADS];
    let g = &d[pad_at(d, k)..];
    (i32_at(g, 90), g[102], i32_at(g, 121), g[125])
}
fn via_bytes(file: &[u8]) -> (i32, u8, i32, u8) {
    let d = &streams(file)[VIAS][5..];
    (i32_at(d, 54), d[66], i32_at(d, 242), d[258])
}

fn pad_mask(file: &[u8], k: usize) -> Expansion {
    let b = read(file);
    b.pad(pad_id(&b, k)).unwrap().solder_mask
}
fn via_mask(file: &[u8]) -> Expansion {
    let b = read(file);
    b.via(via_id(&b)).unwrap().solder_mask
}

#[test]
fn the_switch_is_read_with_a_manual_value_only() {
    assert_eq!(FROM_HOLE, Expansion::FromHole(mil(5.0)));
    let t = Tmp::new("hole_read");
    let sample = t.sample();
    for (mode, switch, want) in [
        (2, 1, FROM_HOLE),
        (2, 0, Expansion::Manual(mil(5.0))),
        (1, 1, Expansion::FromRules),
    ] {
        let set = (50_000, mode, switch);
        assert_eq!(pad_mask(&with_pad(&sample, HOLE_PAD, set), HOLE_PAD), want);
        assert_eq!(via_mask(&with_via(&sample, set)), want);
    }
}

#[test]
fn a_changed_mask_sets_the_switch_to_what_the_model_says() {
    let t = Tmp::new("hole_write");
    let sample = t.sample();
    let from = with_via(&with_pad(&sample, HOLE_PAD, (50_000, 2, 1)), (50_000, 2, 1));
    let edge = with_via(&with_pad(&sample, HOLE_PAD, (50_000, 2, 0)), (50_000, 2, 0));
    for (file, new, want) in [
        // another value from the hole edge; from the hole edge to the pad edge and back
        (
            &from,
            Expansion::FromHole(-mil(5.0)),
            (-50_000, 2, -50_000, 1),
        ),
        (&from, Expansion::Manual(mil(5.0)), (50_000, 2, 50_000, 0)),
        (&edge, FROM_HOLE, (50_000, 2, 50_000, 1)),
    ] {
        let b = edit_pad(file, HOLE_PAD, |p| p.solder_mask = new);
        let out = t.save(&b, file).unwrap();
        assert_eq!(
            (pad_bytes(&out, HOLE_PAD), pad_mask(&out, HOLE_PAD)),
            (want, new)
        );
        let b = edit_via(file, |v| v.solder_mask = new);
        let out = t.save(&b, file).unwrap();
        assert_eq!((via_bytes(&out), via_mask(&out)), (want, new));
    }
    // no opening and back to the rules: off
    for new in [Expansion::None, Expansion::FromRules] {
        let b = edit_pad(&from, HOLE_PAD, |p| p.solder_mask = new);
        assert_eq!(pad_bytes(&t.save(&b, &from).unwrap(), HOLE_PAD).3, 0);
        let b = edit_via(&from, |v| v.solder_mask = new);
        assert_eq!(via_bytes(&t.save(&b, &from).unwrap()).3, 0);
    }
    // another change leaves the record's mask alone
    let b = edit_pad(&from, HOLE_PAD, |p| p.paste_mask = Expansion::Manual(0));
    let out = t.save(&b, &from).unwrap();
    assert_eq!(pad_bytes(&out, HOLE_PAD), (50_000, 2, 50_000, 1));
}

#[test]
fn a_record_that_ends_before_the_switch() {
    let t = Tmp::new("hole_short");
    let sample = t.sample();
    // the sample's pads have 103 bytes: the through-hole pad gets the full block
    let b = edit_pad(&sample, HOLE_PAD, |p| p.solder_mask = FROM_HOLE);
    let out = t.save(&b, &sample).unwrap();
    let d = &streams(&out)[PADS];
    assert_eq!(i32_at(d, pad_at(d, HOLE_PAD) - 4), FULL as i32);
    assert_eq!(pad_bytes(&out, HOLE_PAD), (50_000, 2, 50_000, 1));
    assert_eq!(pad_mask(&out, HOLE_PAD), FROM_HOLE);
    // a via record of an older form, and a pad without a hole: refused, the file stays (`Tmp::save` checks it)
    let short = with_stream(&sample, VIAS, |d| {
        d.truncate(5 + 246);
        d[1..5].copy_from_slice(&246u32.to_le_bytes());
    });
    let b = edit_via(&short, |v| v.solder_mask = FROM_HOLE);
    let e = t.save(&b, &short).unwrap_err();
    assert!(e.contains("counts from the hole edge"), "{e}");
    let b = edit_via(&short, |v| v.solder_mask = Expansion::Manual(mil(5.0)));
    t.save(&b, &short).unwrap();
    let full = with_paste(&sample, SMD_PAD, (0, 1, 3));
    let b = edit_pad(&full, SMD_PAD, |p| p.solder_mask = FROM_HOLE);
    let e = t.save(&b, &full).unwrap_err();
    assert!(e.contains("no hole"), "{e}");
}

#[test]
fn a_rule_from_the_hole_edge_is_read_and_unmeasured_pads_are_named() {
    let t = Tmp::new("hole_rule");
    // the sample has no mask rule: one with the measured key is added
    let file = with_stream(&t.sample(), "/Rules6/Data", |d| {
        let text = "|RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All\
                    |SCOPE2EXPRESSION=All|NAME=Mask|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=MASKHOLE\
                    |EXPANSION=0mil|SOLDERMASKFROMHOLE=TRUE\0";
        d.extend(13u16.to_le_bytes());
        d.extend((text.len() as u32).to_le_bytes());
        d.extend(text.as_bytes());
    });
    let (b, stats) = read_pcbdoc_bytes("t", &file).unwrap();
    let hole = b.pad(pad_id(&b, HOLE_PAD)).unwrap();
    assert_eq!(hole.solder_mask, Expansion::FromRules);
    assert!(b.pad_mask_from_hole(hole, Side::Top) && b.pad_mask_from_hole(hole, Side::Bottom));
    let named = |s: &[String]| s.iter().filter(|s| s.contains("hole edge")).count();
    let surface = b.pads().iter().filter(|p| p.is_smd()).count();
    assert!(surface > 0);
    assert_eq!(named(&stats.skipped), surface, "{:?}", stats.skipped);
    let (_, plain) = read_pcbdoc_bytes("t", &t.sample()).unwrap();
    assert_eq!(named(&plain.skipped), 0);
}

/// A copy keeps the switch, and the sides of a pad whose mask counts from the hole edge are compared like any other.
#[test]
fn a_copied_pad_keeps_the_switch_and_its_sides() {
    let t = Tmp::new("hole_copy");
    let on = with_pad(&t.sample(), HOLE_PAD, (50_000, 2, 1));
    for (tented, bottom) in [
        (0, None),
        (0, Some(50_000)),
        (0x40, None),
        (0, Some(-50_000)),
    ] {
        let file = with_stream(&on, PADS, |d| {
            let g = pad_at(d, HOLE_PAD);
            d[g + 1] = (d[g + 1] & !0x60) | tented;
            d[g + 120] = bottom.is_some().into();
            d[g + 121..g + 125].copy_from_slice(&bottom.unwrap_or(50_000i32).to_le_bytes());
        });
        let board = read(&file);
        let pad = board.pad(pad_id(&board, HOLE_PAD)).unwrap().clone();
        let even = pad.mask_sides() == tr_model::MaskSides::default();
        assert_eq!(even, tented == 0 && bottom != Some(-50_000));
        let mut b = tr_model::BoardBuilder::from_board(board);
        b.add_pad_like(&pad, pad.position + tr_model::Point::mil(300.0, 0.0), "9");
        let out = t.save(&b.build(), &file).unwrap();
        let last = read(&out).pads().iter().count() - 1;
        assert_eq!(pad_bytes(&out, last), pad_bytes(&file, HOLE_PAD));
        let copy = read(&out);
        let copy = copy.pads().iter().last().unwrap().clone();
        assert_eq!(
            (copy.solder_mask, copy.mask_sides()),
            (FROM_HOLE, pad.mask_sides())
        );
    }
}

/// A copy of such a pad with a hole of another size has no equal pad in the file; it still counts from its hole edge.
#[test]
fn a_copied_pad_with_another_hole_keeps_the_switch() {
    let t = Tmp::new("hole_copy_size");
    let file = with_pad(&t.sample(), HOLE_PAD, (50_000, 2, 1));
    let board = read(&file);
    let mut pad = board.pad(pad_id(&board, HOLE_PAD)).unwrap().clone();
    assert_eq!(pad.solder_mask, FROM_HOLE);
    let hole = pad.hole.as_mut().unwrap();
    hole.diameter -= mil(4.0);
    let want = hole.diameter;
    let mut b = tr_model::BoardBuilder::from_board(board);
    b.add_pad_like(&pad, pad.position + tr_model::Point::mil(300.0, 0.0), "9");
    let out = read(&t.save(&b.build(), &file).unwrap());
    let copy = out.pads().iter().last().unwrap();
    assert_eq!(copy.solder_mask, FROM_HOLE);
    assert_eq!(copy.hole.as_ref().unwrap().diameter, want);
}

/// A pad with a solder mask of its own on a board and in a footprint that have no such pad: the new record holds it. A
/// surface pad has no hole edge, and a pad whose sides differ needs a record that has them.
#[test]
fn a_new_pad_with_a_mask_of_its_own_needs_no_pattern() {
    let t = Tmp::new("hole_new");
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let lib = tr_io_refeda::pcblib::new_pcblib_bytes("P").unwrap();
    let source = {
        let b = read(&with_pad(&t.sample(), HOLE_PAD, (50_000, 2, 1)));
        b.pad(pad_id(&b, HOLE_PAD)).unwrap().clone()
    };
    let smd = {
        let b = read(&t.sample());
        b.pad(pad_id(&b, SMD_PAD)).unwrap().clone()
    };
    let with = |board: &tr_model::Board, like: &tr_model::Pad, mask| {
        let mut b = tr_model::BoardBuilder::from_board(board.clone());
        let pad = tr_model::Pad {
            solder_mask: mask,
            net: None,
            component: None,
            ..like.clone()
        };
        b.add_pad_like(&pad, tr_model::Point::mil(1500.0, 1500.0), "9");
        b.build()
    };
    let other = Expansion::FromHole(mil(-8.0));
    for (mask, raw) in [
        (FROM_HOLE, (50_000, 2, 50_000, 1)),
        (other, (-80_000, 2, -80_000, 1)),
        (Expansion::Manual(mil(3.0)), (30_000, 2, 30_000, 0)),
    ] {
        let out = t.save(&with(&read(&blank), &source, mask), &blank).unwrap();
        assert_eq!(pad_bytes(&out, 0), raw);
        assert_eq!(pad_mask(&out, 0), mask);

        let path = std::env::temp_dir().join(format!("tr_hole_new_{}.PcbLib", std::process::id()));
        let fp = tr_io_refeda::pcblib::read_pcblib_bytes(&lib)
            .unwrap()
            .remove(0);
        let edited = with(&fp.board, &source, mask);
        tr_io_refeda::pcblib::write_pcblib_footprint(&lib, &fp, &edited, &path).unwrap();
        let back = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let back = tr_io_refeda::pcblib::read_pcblib_bytes(&back).unwrap();
        let pad = back[0].board.pads().iter().next().unwrap();
        assert_eq!((pad.solder_mask, &pad.stack), (mask, &source.stack));
    }
    let manual = Expansion::Manual(mil(3.0));
    let out = t.save(&with(&read(&blank), &smd, manual), &blank).unwrap();
    assert_eq!(pad_mask(&out, 0), manual);
    let no_edge = t.save(&with(&read(&blank), &smd, FROM_HOLE), &blank);
    assert!(no_edge.is_err());
    let mut sided = source.clone();
    sided.read_sides.tented = Some(Side::Top);
    assert!(t
        .save(&with(&read(&blank), &sided, FROM_HOLE), &blank)
        .is_err());
}
