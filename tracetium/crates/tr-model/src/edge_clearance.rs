//! The values of a Board Outline Clearance rule: one per object kind, separately for the outline and for a cut-out.
//!
//! Measured in RefEDA 26.10.1: a kind without a cell in `OBJECTCLEARANCES` takes `GENERICCLEARANCE`, `GAP` has no
//! effect, and 0 switches the check off for that kind, also for an object that lies outside the board or in a
//! cut-out. The sides of the outline and of a cut-out are `OutlineEdge` and `CutoutEdge`; the edges of a cavity and of
//! a split of the board (`CavityEdge`, `SplitBarrior`, `SplitContinuation`) are not checked here.
//! UNVERIFIED: that poured copper takes the cell `Poly` (in the check and when a polygon is poured) and that the
//! copper of a plane layer does; how a record of an older version without `GENERICCLEARANCE` is read.

use crate::rule_fields::{clearance_cell, clearance_generic};
use crate::rules::{Rule, RuleKind};
use crate::units::Coord;

/// What an object has to keep from the board edge; `None` = its kind is not checked against that edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeGaps {
    pub outline: Option<Coord>,
    pub cutout: Option<Coord>,
}

impl EdgeGaps {
    /// The same distance from every edge.
    pub fn both(gap: Coord) -> EdgeGaps {
        EdgeGaps {
            outline: Some(gap),
            cutout: Some(gap),
        }
    }

    /// The larger of the two distances (0 when neither edge is checked).
    pub fn max(&self) -> Coord {
        self.outline.max(self.cutout).unwrap_or(0)
    }
}

/// Does the record of the rule hold values per object kind? A rule made in code or read from another format has one
/// distance for copper only.
pub fn has_edge_matrix(rule: &Rule) -> bool {
    matches!(rule.kind, RuleKind::BoardOutlineClearance { .. })
        && rule.raw.iter().any(|(k, _)| {
            k.eq_ignore_ascii_case("GENERICCLEARANCE") || k.eq_ignore_ascii_case("OBJECTCLEARANCES")
        })
}

/// The distances a Board Outline Clearance rule asks of an object of `kind`, named as in rule queries ("Pad",
/// "SMDPad", "Polygon" …) or as in the record ("THPad", "Poly"); `None` = kind unknown, the value for all kinds.
/// Not a Board Outline Clearance rule: nothing is checked.
pub fn edge_gaps(rule: &Rule, kind: Option<&str>) -> EdgeGaps {
    let RuleKind::BoardOutlineClearance { gap } = rule.kind else {
        return EdgeGaps {
            outline: None,
            cutout: None,
        };
    };
    if !has_edge_matrix(rule) {
        return EdgeGaps::both(gap);
    }
    let value = |edge: &str| {
        let v = match kind {
            None => clearance_generic(&rule.raw),
            Some("Pad") => clearance_cell(&rule.raw, "THPad", edge),
            Some("Polygon") => clearance_cell(&rule.raw, "Poly", edge),
            Some(k) => clearance_cell(&rule.raw, k, edge),
        };
        (v > 0).then_some(v)
    };
    EdgeGaps {
        outline: value("OutlineEdge"),
        cutout: value("CutoutEdge"),
    }
}

/// Every kind of object that has values of its own in the record.
const KINDS: [&str; 9] = [
    "Arc", "Track", "SMDPad", "THPad", "Via", "Fill", "Poly", "Region", "Text",
];

/// The largest distance the rule asks of any kind of object from any edge.
pub fn largest_edge_gap(rule: &Rule) -> Coord {
    let kinds = KINDS.iter().map(|k| edge_gaps(rule, Some(k)).max());
    kinds.max().unwrap_or(0)
}
