//! A changed paste also sets the paste switch of the pad's record (Q-284): without it the reference tool shows no paste
//! although value and mode are there. Switch values as the tool 26.10.1 writes them (measured).
use crate::pad_via_mask_records::{
    edit_pad, i32_at, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_model::units::mil;
use tr_model::Expansion;

/// Length of the tool's own geometry block; the sample's have 103 bytes.
pub(crate) const FULL: usize = 202;
pub(crate) const NO_VALUE: i32 = -999_990_000;

/// The sample with pad `k` given a full geometry block: paste value, mode byte, switch byte.
pub(crate) fn with_paste(file: &[u8], k: usize, (value, mode, switch): (i32, u8, u8)) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        d.splice(g + 103..g + 103, [0; FULL - 103]);
        d[g - 4..g].copy_from_slice(&(FULL as u32).to_le_bytes());
        d[g + 86..g + 90].copy_from_slice(&value.to_le_bytes());
        (d[g + 101], d[g + 185]) = (mode, switch);
    })
}

/// (length, paste value, mode byte, switch byte or `None`) of pad `k`.
pub(crate) fn paste(file: &[u8], k: usize) -> (usize, i32, u8, Option<u8>) {
    let d = &streams(file)[PADS];
    let g = pad_at(d, k);
    let n = usize::try_from(i32_at(d, g - 4)).unwrap();
    let block = &d[g..g + n];
    (n, i32_at(d, g + 86), d[g + 101], block.get(185).copied())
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
        let b = read(&out);
        let mask = b.pad(pad_id(&b, HOLE_PAD)).unwrap().paste_mask;
        assert_eq!(mask, Expansion::Manual(mil(2.0)));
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

#[test]
fn a_through_hole_pad_loses_the_switch_with_its_paste() {
    let t = Tmp::new("th_off");
    let file = with_paste(&t.sample(), HOLE_PAD, (10_000, 2, 27));
    for (new, mode) in [(Expansion::None, 2), (Expansion::FromRules, 1)] {
        let b = edit_pad(&file, HOLE_PAD, |p| p.paste_mask = new);
        let (n, _, m, switch) = paste(&t.save(&b, &file).unwrap(), HOLE_PAD);
        assert_eq!((n, m, switch), (FULL, mode, Some(1)), "{new:?}");
    }
}
