//! Solder-mask / paste expansion and plane parameter resolution. Everything that tr-model resolves itself is
//! delegated to it so outputs and DRC agree: pad openings per side (`Board::mask_expansion_on` /
//! `paste_expansion_on`, since 0.6.0 – MODEL_REQUESTS #19), via mask openings per side
//! (`Board::via_mask_expansion_on`), plane connections (`Board::plane_connection_pad` / `_via`, since 0.5.0 – #16)
//! and plane pull-back (`Stackup::plane_pullback`). Only the plane clearance (anti-pad gap) has no model resolver
//! and is resolved here with `tr_model::rules::resolve`.

use std::borrow::Cow;
use tr_model::rules::{resolve, ObjCtx};
use tr_model::{Board, Coord, Layer, NetId, RuleKind, Side};

/// tr-model's defaults when no rule matches (RefEDA's out-of-the-box values: mask 4 mil, paste 0) – used by tests.
pub const DEFAULT_MASK: Coord = 4 * tr_model::units::UNITS_PER_MIL;
pub const DEFAULT_PASTE: Coord = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    Solder,
    Paste,
}

/// Mask (`Mask::Solder`) or paste (`Mask::Paste`) growth of a pad on `side`: `None` = no opening (tented / no
/// paste). Delegates to tr-model (rules scoped by net / class / diff pair / component / query, layer-scoped rules
/// match the side's mask / paste or outer copper layer; defaults 4 mil / 0).
pub fn pad_expansion(board: &Board, p: &tr_model::Pad, which: Mask, side: Side) -> Option<Coord> {
    match which {
        Mask::Solder => board.mask_expansion_on(p, side),
        Mask::Paste => board.paste_expansion_on(p, side),
    }
}

/// The opening of a pad on `side`: the pad whose land is opened (its own, or its hole for a solder mask that counts from
/// the hole edge) and the growth of that land.
pub fn pad_opening<'a>(
    board: &Board,
    p: &'a tr_model::Pad,
    which: Mask,
    side: Side,
) -> Option<(Cow<'a, tr_model::Pad>, Coord)> {
    match which {
        Mask::Solder => board.pad_mask_opening(p, side),
        Mask::Paste => Some((Cow::Borrowed(p), board.paste_expansion_on(p, side)?)),
    }
}

/// Solder-mask growth of a via on `side` (`None` = tented on that side or no opening) – tr-model's resolver.
pub fn via_expansion(board: &Board, v: &tr_model::Via, side: Side) -> Option<Coord> {
    board.via_mask_expansion_on(v, side)
}

/// Rule context of an object (net, its classes / diff pair, layer, component).
fn ctx<'a>(
    board: &'a Board,
    net: Option<NetId>,
    classes: &'a [&'a str],
    component: Option<&'a str>,
    layer: Layer,
) -> ObjCtx<'a> {
    ObjCtx {
        net: board.net_name(net),
        classes,
        layer: Some(layer),
        component,
        diff_pair: net
            .and_then(|n| board.diff_pair_of(n))
            .map(|d| d.name.as_str()),
    }
}

/// Lane default plane clearance (RefEDA's out-of-the-box rule): 20 mil from the hole edge. The relief defaults
/// (10 mil conductors, 4 entries, 10 mil gap, expansion 20 mil) and the 20 mil pull-back live in tr-model now.
pub const DEFAULT_PLANE_CLEARANCE: Coord = 20 * tr_model::units::UNITS_PER_MIL;
/// Spoke angle when the model stores none (`PlaneConnection::relief_angle == None`): spokes at 0° / 90° / …
pub const DEFAULT_RELIEF_ANGLE: tr_model::Angle = 0.0;

/// Plane clearance (anti-pad gap from the hole edge) for an object of `net` on plane layer `layer`.
pub fn plane_clearance(
    board: &Board,
    net: Option<NetId>,
    component: Option<&str>,
    layer: Layer,
) -> Coord {
    let classes: Vec<&str> = net
        .map(|n| board.classes_of(n).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let o = ctx(board, net, &classes, component, layer);
    match resolve(
        board.rules().iter(),
        |k| matches!(k, RuleKind::PlaneClearance { .. }),
        &o,
        None,
    )
    .0
    .map(|r| &r.kind)
    {
        Some(RuleKind::PlaneClearance { gap }) => *gap,
        _ => DEFAULT_PLANE_CLEARANCE,
    }
}

#[cfg(test)]
mod t {
    use super::*;
    use tr_model::{mm, rules::Scope, Side};

    /// Vias follow tr-model's side-aware resolver: tenting per side, `Expansion` variants, rules.
    #[test]
    fn vias_follow_model_resolver() {
        let mut b = Board::builder(2, mm(1.6));
        let gnd = b.net("GND");
        b.add_rule(
            "m",
            1,
            Scope::Net("GND".into()),
            Scope::All,
            RuleKind::SolderMaskExpansion { expansion: mm(0.2) },
        );
        let v1 = b.add_via(tr_model::Point::new(0, 0), mm(0.6), mm(0.3), Some(gnd));
        let v2 = b.add_via(tr_model::Point::new(mm(2.0), 0), mm(0.6), mm(0.3), None);
        let v3 = b.add_via(
            tr_model::Point::new(mm(4.0), 0),
            mm(0.6),
            mm(0.3),
            Some(gnd),
        );
        let v4 = b.add_via(
            tr_model::Point::new(mm(6.0), 0),
            mm(0.6),
            mm(0.3),
            Some(gnd),
        );
        b.via_mut(v1).unwrap().tented_bottom = true;
        b.via_mut(v3).unwrap().solder_mask = tr_model::Expansion::Manual(-5);
        b.via_mut(v4).unwrap().solder_mask = tr_model::Expansion::None;
        let board = b.build();
        let e = |id, s| via_expansion(&board, board.vias().get(id).unwrap(), s);
        assert_eq!(e(v1, Side::Top), Some(mm(0.2)));
        assert_eq!(e(v1, Side::Bottom), None);
        assert_eq!(e(v2, Side::Top), Some(DEFAULT_MASK));
        assert_eq!(e(v3, Side::Bottom), Some(-5));
        assert_eq!(e(v4, Side::Top), None);
    }

    /// A rule scoped to the bottom mask layer opens a through-hole pad differently top / bottom, and the two mask
    /// images follow (MODEL_REQUESTS #19).
    #[test]
    fn layer_scoped_rule_is_side_aware() {
        use crate::gerber::{ApShape, Prim};
        use crate::image::{layer_image, OutLayer};
        use tr_model::{Hole, PadShape, Point};
        let mut b = Board::builder(2, mm(1.6));
        b.add_rule(
            "bot",
            1,
            Scope::Layer(Layer::SolderMask(Side::Bottom)),
            Scope::All,
            RuleKind::SolderMaskExpansion {
                expansion: mm(0.25),
            },
        );
        let p = b.add_th_pad(
            None,
            "1",
            Point::new(0, 0),
            PadShape::round(mm(1.6)),
            Hole::round(mm(0.8), true),
            None,
        );
        let board = b.build();
        let pad = board.pads().get(p).unwrap();
        assert_eq!(
            pad_expansion(&board, pad, Mask::Solder, Side::Top),
            Some(DEFAULT_MASK)
        );
        assert_eq!(
            pad_expansion(&board, pad, Mask::Solder, Side::Bottom),
            Some(mm(0.25))
        );
        let dia = |s| {
            let img = layer_image(&board, OutLayer::Mask(s));
            img.prims
                .iter()
                .find_map(|p| match p {
                    Prim::Flash { ap, .. } => match img.apertures.list[*ap as usize].0 {
                        ApShape::Circle(d) => Some(d),
                        _ => None,
                    },
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(dia(Side::Top), crate::geom::nm(mm(1.6) + 2 * DEFAULT_MASK));
        assert_eq!(dia(Side::Bottom), crate::geom::nm(mm(1.6) + 2 * mm(0.25)));
    }

    /// Pads follow tr-model's resolver (component-scoped and query rules included), and the mask layer image
    /// opens each pad by exactly that amount.
    #[test]
    fn pads_follow_model_resolver() {
        use crate::gerber::{ApShape, Prim};
        use crate::image::{layer_image, OutLayer};
        use tr_model::{PadShape, Point};
        let mut b = Board::builder(2, mm(1.6));
        let gnd = b.net("GND");
        let sig = b.net("SIG");
        b.add_rule(
            "u1",
            1,
            Scope::Component("U1".into()),
            Scope::All,
            RuleKind::SolderMaskExpansion { expansion: mm(0.3) },
        );
        b.add_rule(
            "q",
            2,
            Scope::Query("InNet('GND') or InNet('XX')".into()),
            Scope::All,
            RuleKind::SolderMaskExpansion {
                expansion: mm(0.15),
            },
        );
        b.add_rule(
            "p",
            3,
            Scope::Net("SIG".into()),
            Scope::All,
            RuleKind::PasteMaskExpansion {
                expansion: -mm(0.05),
            },
        );
        let u1 = b.add_component("U1", "FP", Point::new(0, 0), 0.0, Side::Top);
        let top = Layer::Copper(0);
        let sq = PadShape::rect(mm(1.0), mm(1.0));
        let p1 = b.add_smd_pad(Some(u1), "1", Point::new(0, 0), top, sq.clone(), Some(gnd));
        let p2 = b.add_smd_pad(None, "", Point::new(mm(5.0), 0), top, sq.clone(), Some(gnd));
        let p3 = b.add_smd_pad(None, "", Point::new(mm(10.0), 0), top, sq, Some(sig));
        let board = b.build();
        let pad = |id| board.pads().get(id).unwrap();
        let cases = [(p1, mm(0.3)), (p2, mm(0.15)), (p3, DEFAULT_MASK)];
        for (id, want) in cases {
            assert_eq!(
                pad_expansion(&board, pad(id), Mask::Solder, Side::Top),
                Some(want)
            );
            assert_eq!(
                pad_expansion(&board, pad(id), Mask::Solder, Side::Top),
                board.mask_expansion_on(pad(id), Side::Top)
            );
        }
        assert_eq!(
            pad_expansion(&board, pad(p3), Mask::Paste, Side::Top),
            Some(-mm(0.05))
        );
        assert_eq!(
            pad_expansion(&board, pad(p1), Mask::Paste, Side::Top),
            Some(0)
        );
        let img = layer_image(&board, OutLayer::Mask(Side::Top));
        let mut widths: Vec<_> = img
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Flash { ap, .. } => match img.apertures.list[*ap as usize].0 {
                    ApShape::Rect(w, h) if w == h => Some(w),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        widths.sort();
        let nm = |c: Coord| c / 100;
        assert_eq!(
            widths,
            vec![nm(mm(1.0) + 2 * DEFAULT_MASK), nm(mm(1.3)), nm(mm(1.6))]
        );
    }
}
