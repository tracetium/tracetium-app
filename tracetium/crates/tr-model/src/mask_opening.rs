//! The solder-mask opening of a pad or via with the option From Hole Edge (Q-284): the outline of the hole grown by
//! the value, whatever the size and the shape of the copper. Measured in the reference tool 26.10.1 for round and
//! square holes and slots of pads and for vias; each side is on its own.
use crate::{
    Board, Coord, Expansion, HoleKind, Pad, PadShape, PadShapeKind, PadStack, Point, Rule,
    RuleKind, Side, Via,
};
use std::borrow::Cow;

impl Rule {
    /// A `SolderMaskExpansion` rule that counts from the hole edge (`SOLDERMASKFROMHOLE=TRUE`; off = no such key).
    pub fn mask_from_hole(&self) -> bool {
        self.param("SOLDERMASKFROMHOLE")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
    }
}

impl Board {
    /// Whether the solder-mask opening of `pad` on `side` counts from the hole edge, by its own setting or its rule.
    pub fn pad_mask_from_hole(&self, pad: &Pad, side: Side) -> bool {
        match pad.solder_mask {
            Expansion::FromHole(_) => true,
            Expansion::FromRules => self
                .pad_mask_rule_on(pad, side)
                .is_some_and(Rule::mask_from_hole),
            _ => false,
        }
    }

    /// Growth of the opening of an object with the setting `own`, and whether it counts from the hole edge; the rule is
    /// looked up at most once. Values as [`Board::mask_expansion_on`].
    fn mask_growth<'r>(
        own: Expansion,
        rule: impl FnOnce() -> Option<&'r Rule>,
    ) -> Option<(Coord, bool)> {
        match own {
            Expansion::Manual(v) => Some((v, false)),
            Expansion::FromHole(v) => Some((v, true)),
            Expansion::None => None,
            Expansion::FromRules => {
                let rule = rule();
                let grow = match rule.map(|r| &r.kind) {
                    Some(RuleKind::SolderMaskExpansion { expansion }) => *expansion,
                    _ => crate::units::mil(4.0),
                };
                Some((grow, rule.is_some_and(Rule::mask_from_hole)))
            }
        }
    }

    /// The solder-mask opening of a pad on one side: the pad whose land is opened, and the growth of that land; `None`
    /// = no opening. The land is the pad's own (borrowed) or, from the hole edge, its hole (a pad with the shape and
    /// the place of the hole). A pad without a hole keeps its own land. As for [`Board::mask_expansion_on`] the
    /// caller asks only for the sides the pad has.
    pub fn pad_mask_opening<'a>(&self, pad: &'a Pad, side: Side) -> Option<(Cow<'a, Pad>, Coord)> {
        let (grow, from_hole) =
            Self::mask_growth(pad.solder_mask, || self.pad_mask_rule_on(pad, side))?;
        let land = match from_hole {
            true => hole_land(pad).map_or(Cow::Borrowed(pad), Cow::Owned),
            false => Cow::Borrowed(pad),
        };
        Some((land, grow))
    }

    /// The solder-mask opening of a via on one side, like [`Board::pad_mask_opening`].
    pub fn via_mask_opening<'a>(&self, via: &'a Via, side: Side) -> Option<(Cow<'a, Via>, Coord)> {
        let tented = match side {
            Side::Top => via.tented_top,
            Side::Bottom => via.tented_bottom,
        };
        if tented {
            return None;
        }
        let (grow, from_hole) =
            Self::mask_growth(via.solder_mask, || self.via_mask_rule_on(via, side))?;
        let land = if from_hole {
            Cow::Owned(Via {
                diameter: via.hole,
                per_layer: Default::default(),
                ..via.clone()
            })
        } else {
            Cow::Borrowed(via)
        };
        Some((land, grow))
    }

    /// How far the opening reaches past the copper of the pad at least, along the pad's own axes (negative = mask on
    /// the copper). For an opening that counts from the pad edge this is the expansion itself.
    pub fn least_mask_growth(&self, pad: &Pad, side: Side) -> Option<Coord> {
        let opening = self.pad_mask_opening(pad, side)?;
        Some(self.mask_growth_past(pad, side, &opening))
    }

    /// [`Board::least_mask_growth`] of the `opening` that [`Board::pad_mask_opening`] gave for `pad`.
    pub fn mask_growth_past(
        &self,
        pad: &Pad,
        side: Side,
        opening: &(Cow<'_, Pad>, Coord),
    ) -> Coord {
        let (land, grow) = (&opening.0, opening.1);
        let index = match side {
            Side::Top => 0,
            Side::Bottom => self.copper_count().saturating_sub(1),
        };
        let (Cow::Owned(_), Some(hole), Some(copper)) =
            (land, &pad.hole, pad.shape_on(index, self.copper_count()))
        else {
            return grow;
        };
        let r = hole.diameter / 2;
        let (hx, hy) = match hole.kind {
            HoleKind::Slot { length, rotation } => {
                let half = (length / 2 - r).max(0) as f64;
                let (s, c) = rotation.to_radians().sin_cos();
                (
                    (half * c.abs()).round() as Coord + r,
                    (half * s.abs()).round() as Coord + r,
                )
            }
            _ => (r, r),
        };
        let (cx, cy, at) = copper.half_extent();
        let off = hole.offset - at;
        grow + (hx - off.x.abs() - cx).min(hy - off.y.abs() - cy)
    }
}

/// `pad` with the outline of its hole as its land on every layer; `None` = no hole through the board.
fn hole_land(pad: &Pad) -> Option<Pad> {
    let hole = pad.hole.filter(|h| h.diameter > 0)?;
    let PadStack::Through { .. } = pad.stack else {
        return None;
    };
    let (kind, size_x, turn) = match hole.kind {
        HoleKind::Round => (PadShapeKind::Round, hole.diameter, 0.0),
        HoleKind::Square => (PadShapeKind::Rect, hole.diameter, 0.0),
        HoleKind::Slot { length, rotation } => {
            (PadShapeKind::Round, length.max(hole.diameter), rotation)
        }
    };
    let shape = PadShape::Simple {
        kind,
        size_x,
        size_y: hole.diameter,
        offset: Point::ORIGIN,
    };
    let mut land = pad.clone();
    land.position = (pad.position + hole.offset).rotated(pad.position, pad.rotation);
    land.rotation = pad.rotation + turn;
    if let PadStack::Through {
        top,
        mid,
        bottom,
        per_layer,
        ..
    } = &mut land.stack
    {
        (*top, *mid, *bottom) = (shape.clone(), shape.clone(), shape);
        per_layer.clear();
    }
    Some(land)
}
