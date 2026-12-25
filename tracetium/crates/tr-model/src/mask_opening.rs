//! What the mask rules give a pad or via on one side, and its solder-mask opening with the option From Hole Edge (Q-284): the outline of the hole grown by
//! the value, whatever the size and the shape of the copper. Measured in the reference tool 26.10.1 for round and
//! square holes and slots of pads and for vias; each side is on its own.
use crate::rule_record::parse_length;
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

    /// The value of a `SolderMaskExpansion` rule for one side, also when the rule closes that side. The bottom has a
    /// value of its own only with `USESEPARATEEXPANSIONS=TRUE` (measured in RefEDA 26.10.1).
    pub fn mask_value_on(&self, side: Side) -> Coord {
        let RuleKind::SolderMaskExpansion { expansion } = self.kind else {
            return DEFAULT_MASK;
        };
        let separate = (self.param("USESEPARATEEXPANSIONS"))
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"));
        let own = self
            .param("EXPANSIONBOTTOM")
            .filter(|_| separate && side == Side::Bottom);
        own.map_or(expansion, parse_length)
    }

    /// The growth of the openings on one side; `None` = the rule closes the side, for every pad and via (measured).
    fn mask_growth_on(&self, side: Side) -> Option<Coord> {
        let (top, bottom) = self.tenting.unwrap_or_default();
        let closed = match side {
            Side::Top => top,
            Side::Bottom => bottom,
        };
        (!closed).then(|| self.mask_value_on(side))
    }

    /// `PERCENT` of a `PasteMaskExpansion` rule: how much larger (or, negative, smaller) the AREA of the opening is than
    /// the pad. RefEDA ignores `EXPANSION` in a rule that has it (measured).
    pub fn paste_percent(&self) -> Option<f64> {
        let v: f64 = self.param("PERCENT")?.trim().parse().ok()?;
        (matches!(self.kind, RuleKind::PasteMaskExpansion { .. }) && v.is_finite()).then_some(v)
    }
}

/// Solder-mask growth without a rule (the default of RefEDA).
pub const DEFAULT_MASK: Coord = 4 * crate::units::UNITS_PER_MIL;

/// How far the outline of `land` moves on every side for an opening with `percent` more area than the land; `None` = no
/// area is left. Corners keep their share of the shorter side, as RefEDA counts them (measured for rectangles, circles,
/// ovals, octagons and rounded rectangles; a hole in the pad is not taken off). UNVERIFIED: lands with single corners cut,
/// and shapes of their own, which count as their bounding rectangle here.
fn percent_offset(land: &PadShape, percent: f64) -> Option<Coord> {
    let (hx, hy, _) = land.half_extent();
    let (w, h) = (2.0 * hx as f64, 2.0 * hy as f64);
    let (short, long) = (w.min(h), w.max(h));
    // the corners take `cut` x short² off the rectangle
    let round = |share: f64| (4.0 - std::f64::consts::PI) * (share / 2.0).powi(2);
    let cut = match land {
        PadShape::Simple { kind, .. } => match kind {
            PadShapeKind::Round => round(1.0),
            PadShapeKind::Rect => 0.0,
            PadShapeKind::RoundedRect { radius_pct } => {
                round(f64::from((*radius_pct).min(100)) / 100.0)
            }
            PadShapeKind::Octagon => 2.0 * (1.0 - std::f64::consts::FRAC_1_SQRT_2).powi(2),
            PadShapeKind::Chamfered {
                chamfer_pct,
                corners,
            } => {
                let leg = f64::from((*chamfer_pct).min(100)) / 200.0;
                f64::from((corners & 0b1111).count_ones()) * leg * leg / 2.0
            }
        },
        PadShape::Custom { .. } => 0.0,
    };
    let area = (w * h - cut * short * short) * (1.0 + percent.min(MAX_PERCENT) / 100.0);
    if area <= 0.0 {
        return None;
    }
    // (1 - cut) s² + (long - short) s = area, s = the shorter side of the opening
    let (a, b) = (1.0 - cut, long - short);
    let side = ((b * b + 4.0 * a * area).sqrt() - b) / (2.0 * a);
    Some(((side - short) / 2.0).round() as Coord)
}

/// No opening is more than this much larger than its pad (a damaged value).
const MAX_PERCENT: f64 = 10_000.0;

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
    pub(crate) fn mask_growth<'r>(
        own: Expansion,
        side: Side,
        rule: impl FnOnce() -> Option<&'r Rule>,
    ) -> Option<(Coord, bool)> {
        match own {
            Expansion::Manual(v) => Some((v, false)),
            Expansion::FromHole(v) => Some((v, true)),
            Expansion::None => None,
            Expansion::FromRules => {
                let rule = rule();
                let grow = match rule {
                    Some(r) => r.mask_growth_on(side)?,
                    None => DEFAULT_MASK,
                };
                Some((grow, rule.is_some_and(Rule::mask_from_hole)))
            }
        }
    }

    /// Paste opening growth of a pad on one side (since 0.6.0), see [`Board::mask_expansion_on`]; layer scopes are
    /// evaluated with the side's paste layer or outer copper layer. A rule in percent gives every pad a growth of its own.
    /// `None` = no opening. Default 0.
    pub fn paste_expansion_on(&self, pad: &Pad, side: Side) -> Option<Coord> {
        match pad.paste_mask {
            Expansion::Manual(v) | Expansion::FromHole(v) => return Some(v),
            Expansion::None => return None,
            Expansion::FromRules => {}
        }
        let comp = pad.component.and_then(|c| self.component(c));
        let comp = comp.map(|c| c.designator.as_str());
        let Some(rule) = self.side_rule_kind(pad.net, comp, side, false, "Pad") else {
            return Some(0);
        };
        let index = match side {
            Side::Top => 0,
            Side::Bottom => self.copper_count().saturating_sub(1),
        };
        let land = pad.shape_on(index, self.copper_count());
        match (rule.paste_percent(), land, &rule.kind) {
            (Some(percent), Some(land), _) => percent_offset(land, percent),
            (None, _, RuleKind::PasteMaskExpansion { expansion }) => Some(*expansion),
            _ => Some(0),
        }
    }

    /// The solder-mask opening of a pad on one side: the pad whose land is opened, and the growth of that land; `None`
    /// = no opening. The land is the pad's own (borrowed) or, from the hole edge, its hole (a pad with the shape and
    /// the place of the hole). A pad without a hole keeps its own land. As for [`Board::mask_expansion_on`] the
    /// caller asks only for the sides the pad has.
    pub fn pad_mask_opening<'a>(&self, pad: &'a Pad, side: Side) -> Option<(Cow<'a, Pad>, Coord)> {
        let (grow, from_hole) =
            Self::mask_growth(pad.solder_mask, side, || self.pad_mask_rule_on(pad, side))?;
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
            Self::mask_growth(via.solder_mask, side, || self.via_mask_rule_on(via, side))?;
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
