//! Solder mask "From Hole Edge" in the records of pads and vias (Q-284).
use tr_model::{Board, Expansion, HoleKind, Layer, PadStack, Point, Rule, Side};

/// Byte "From Hole Edge" (1 = on) of the pad geometry block and of the via body: the manual solder-mask value counts
/// from the edge of the hole (Q-284, measured in the reference tool 26.10.1). An object that follows the rules has 0
/// there – its rule says it.
pub(crate) const PAD_FROM_HOLE: usize = 125;
pub(crate) const VIA_FROM_HOLE: usize = 258;

/// A manual value with the switch "From Hole Edge" on.
pub(crate) fn from_hole(e: Expansion) -> Expansion {
    match e {
        Expansion::Manual(v) => Expansion::FromHole(v),
        e => e,
    }
}

/// Say which pads have a mask opening "From Hole Edge" that was not measured (Q-284).
pub(crate) fn unmeasured(b: &Board, skipped: &mut Vec<String>) {
    let by_rule = (b.rules().iter()).any(Rule::mask_from_hole);
    for p in b.pads().iter() {
        if !by_rule && !matches!(p.solder_mask, Expansion::FromHole(_)) {
            continue;
        }
        let sides: &[Side] = match p.stack {
            PadStack::Smd {
                layer: Layer::Copper(0),
                ..
            } => &[Side::Top],
            PadStack::Smd { .. } => &[Side::Bottom],
            PadStack::Through { .. } => &[Side::Top, Side::Bottom],
        };
        if !sides.iter().any(|s| b.pad_mask_from_hole(p, *s)) {
            continue;
        }
        let why = match (&p.stack, &p.hole) {
            (PadStack::Through { .. }, Some(h)) if h.offset != Point::ORIGIN => {
                "solder mask from the edge of an offset hole (opening around the hole, not measured)"
            }
            (PadStack::Through { .. }, Some(h))
                if h.kind == HoleKind::Square && p.rotation % 90.0 != 0.0 =>
            {
                "solder mask from the edge of a turned square hole (opening turned with the pad, not measured)"
            }
            (PadStack::Through { .. }, Some(h)) if h.diameter > 0 => continue,
            _ => "solder mask from the hole edge on a pad without a hole (counted from the pad edge, not measured)",
        };
        skipped.push(why.into());
    }
}
