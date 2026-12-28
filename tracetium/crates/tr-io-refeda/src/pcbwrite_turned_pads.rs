//! The record a pasted pad is copied from when the pad was turned or taken to the other side of the board on the way
//! (Q-479): a pad of the file that becomes the new one by the same move. The record is moved like the pads of a turned
//! or flipped component ([`super::patch_record`]), so everything the model does not show comes along.
//! A child module of `pcbwrite` (G23 split).

use super::Xf;
use tr_model::{Board, BoardBuilder, ComponentParts, Pad, Point, Side};

/// Is the record of `q` a source for the new pad `p`, the turn left out?
pub(super) fn alike(q: &Pad, p: &Pad) -> bool {
    q.stack == p.stack
        && q.hole == p.hole
        && q.solder_mask == p.solder_mask
        && q.paste_mask == p.paste_mask
        && q.clearance == p.clearance
        && (q.connect, q.connect_detail) == (p.connect, p.connect_detail)
        && q.layer_connects == p.layer_connects
        && !q.flags.keepout
}

/// A pad of the file that `p` is a turned or flipped copy of, and the move of its record. The pads of the file are
/// compared by their own solder-mask setting (a pad closed by the rule is "from the rules", like `p`). `usable`: may the
/// record of the pad be copied?
pub(super) fn source<'a>(
    p: &Pad,
    orig: &'a Board,
    usable: impl Fn(&Pad) -> bool,
) -> Option<(&'a Pad, Xf)> {
    let own: Vec<Pad> = (orig.pads().iter())
        .filter(|q| usable(q))
        .map(|q| super::masks::own_pad(orig, q))
        .collect();
    let (q, xf) = source_in(p, &own, orig.copper_count())?;
    Some((orig.pad(q.id)?, xf))
}

fn source_in<'a>(p: &Pad, pads: &'a [Pad], copper: u8) -> Option<(&'a Pad, Xf)> {
    let turn = |q: &Pad, now: &Pad, mirror| Xf {
        pivot: q.position,
        theta: tr_model::units::norm_deg(p.rotation - now.rotation),
        mirror,
        ..Xf::shift(Point::ORIGIN)
    };
    let fits = |now: &Pad| alike(now, p) && now.mask_sides() == p.mask_sides();
    if let Some(q) = pads.iter().find(|q| fits(q)) {
        return Some((q, turn(q, q, None)));
    }
    // the settings that a flip leaves alone sort out most pads
    let candidates: Vec<&Pad> = (pads.iter())
        .filter(|q| {
            q.solder_mask == p.solder_mask
                && q.paste_mask == p.paste_mask
                && q.clearance == p.clearance
                && q.hole.is_some() == p.hole.is_some()
        })
        .collect();
    let flipped = flipped(&candidates, copper)?;
    (candidates.into_iter().zip(&flipped))
        .find(|(_, now)| fits(now))
        .map(|(q, now)| (q, turn(q, now, Some(q.position.x))))
}

/// The pads on the other side, as the flip of a component leaves them.
fn flipped(pads: &[&Pad], copper: u8) -> Option<Vec<Pad>> {
    let mut b = BoardBuilder::new(copper, 0);
    let holder = b.add_component("", "", Point::ORIGIN, 0.0, Side::Top);
    let holder = b.board().component(holder)?.clone();
    let parts = ComponentParts {
        pads: pads.iter().map(|p| (*p).clone()).collect(),
        ..ComponentParts::default()
    };
    let id = b.add_component_copy(&holder, &parts);
    b.flip_component(id, 0);
    let out = b.board().component_parts(id).pads;
    (out.len() == pads.len()).then_some(out)
}
