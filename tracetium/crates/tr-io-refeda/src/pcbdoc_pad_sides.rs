//! Paste and solder mask of a through-hole pad, read per side from its geometry block, and the shift of the copper of
//! any pad against its hole.
use super::*;

/// Paste setting of a through-hole pad, `g` = its geometry block of at least 103 bytes. A block too short for the
/// switch has a manual paste switched off (measured on a block of 103 bytes). The model has one paste setting for both
/// sides: a pad with paste on one side only is counted as skipped.
pub(super) fn through_hole_paste(g: &[u8], skipped: &mut Vec<String>) -> tr_model::Expansion {
    let raw = i32_at(g, 86);
    if g[101] != 2 {
        return pad_expansion(raw, g[101]);
    }
    let switch = g.get(PAD_PASTE_SWITCH).copied().unwrap_or(0);
    let (top, bottom) = (switch & PASTE_TOP != 0, switch & PASTE_BOTTOM != 0);
    if !top && !bottom {
        return tr_model::Expansion::None;
    }
    if top != bottom {
        skipped.push(
            "through-hole pad with manual paste on one side only (read as paste on both sides)"
                .into(),
        );
    }
    let counts = switch & 4 == 0 && (switch & 2 != 0 || switch & 1 == 0);
    pad_expansion(if counts { raw } else { 0 }, 2)
}

/// How the manual masks of a through-hole pad differ between its sides; `g` = its geometry block, `p` = the pad with the
/// masks of that block, `tented` = its tenting bits (top, bottom).
pub(super) fn mask_sides(g: &[u8], p: &tr_model::Pad, tented: (bool, bool)) -> tr_model::MaskSides {
    let one = |top: bool, bottom: bool| match (top, bottom) {
        (true, false) => Some(Side::Top),
        (false, true) => Some(Side::Bottom),
        _ => None,
    };
    let switch = g.get(PAD_PASTE_SWITCH).copied().unwrap_or(0);
    let manual = g.get(102) == Some(&2);
    let own = (manual && !tented.1 && g.len() >= PAD_BOTTOM + 5 && g[PAD_BOTTOM] == 1)
        .then(|| pad_expansion(i32_at(g, PAD_BOTTOM + 1), 2))
        .map(|below| match g.get(hole_masks::PAD_FROM_HOLE) {
            Some(1) => hole_masks::from_hole(below),
            _ => below,
        })
        .filter(|below| *below != p.solder_mask);
    tr_model::MaskSides {
        no_paste: one(switch & PASTE_TOP == 0, switch & PASTE_BOTTOM == 0)
            .filter(|_| g.get(101) == Some(&2)),
        tented: one(tented.0, tented.1).filter(|_| manual),
        own_bottom: own.map(|below| (below, p.solder_mask)),
    }
}

/// Start of the two tables of 32 i32 in the per-layer block of a pad that hold the shift of its copper, x and y.
pub(crate) const COPPER_SHIFT: [usize; 2] = [275, 403];
/// Entries of such a table.
pub(crate) const SHIFT_ENTRIES: usize = 32;

/// How far the copper of a pad stands from its hole, in the axes of the pad; `per` = its per-layer block. Measured in
/// the reference tool 26.10.1 on 36 pads (round, rectangular, SMD, all three stack modes, turned and flipped): one
/// shift for all layers, written into every entry of the tables and read from the last one. A block that ends before
/// the tables has none.
pub(super) fn copper_shift(per: &[u8]) -> Point {
    let last = |table: usize| {
        let at = table + 4 * (SHIFT_ENTRIES - 1);
        per.get(at..at + 4)
            .map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let [x, y] = COPPER_SHIFT.map(|t| tr_model::units::from_refeda(last(t).into()));
    Point::new(x, y)
}

/// A flip mirrors the axes of the pad in y: the y of the shift changes its sign in every entry of its table. `per` =
/// the per-layer block alone, as [`copper_shift`] takes it; a table that does not lie whole inside the block is left
/// as it is (the reader takes no shift from it), so no byte after the block is touched. `false` = an entry has no
/// opposite value (`i32::MIN`, only a damaged file).
pub(crate) fn flip_copper_shift(per: &mut [u8]) -> bool {
    let [_, y] = COPPER_SHIFT;
    let Some(table) = per.get_mut(y..y + 4 * SHIFT_ENTRIES) else {
        return true;
    };
    for b in table.chunks_exact_mut(4) {
        let Some(v) = i32::from_le_bytes([b[0], b[1], b[2], b[3]]).checked_neg() else {
            return false;
        };
        b.copy_from_slice(&v.to_le_bytes());
    }
    true
}
