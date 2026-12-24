//! Paste and solder mask of a through-hole pad, read per side from its geometry block.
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
