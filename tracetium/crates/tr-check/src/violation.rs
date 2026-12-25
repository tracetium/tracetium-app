//! One violation type for every check (spec Q-041 §3.4). Violations are session state: they are not stored in the
//! board file. The message text is built once, in own wording, in millimetres.

use tr_model::{Coord, Layer, ObjectId, Point, Rect, RuleId, RuleType};

/// What was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ViolationKind {
    /// Two touching objects of different nets.
    Short,
    Clearance,
    /// Copper too close to (or on) a keep-out primitive – reported under the Clearance rule type.
    Keepout,
    BoardEdge,
    /// A net in more than one piece.
    UnroutedNet,
    UnconnectedPin,
    /// A polygon pour without poured copper.
    UnpouredPolygon,
    Width,
    RoutingLayer,
    ViaStyle,
    HoleSize,
    HoleToHole,
    AnnularRing,
    Height,
    /// Report option: pour copper thinner than the polygon's minimum.
    Neck,
    /// Report option: a thermal relief with fewer connected spokes than asked.
    StarvedThermal,
    /// A stub of routed copper that ends open (spec Q-052).
    NetAntenna,
    SmdToCorner,
    SmdEntry,
    SmdToPlane,
    SilkToMask,
    SilkToSilk,
    MaskSliver,
    ComponentClearance,
    /// A net of a differential pair that runs too long without its partner.
    UncoupledLength,
    /// A track / arc of a differential pair outside the rule's pair width (QUEUE Q-107).
    PairWidth,
    /// Copper of the two nets of a differential pair closer than the rule's minimum gap (QUEUE Q-107).
    PairGap,
    /// Two tracks of a net that meet at a sharper angle than the rule allows (spec Q-052 §4.6).
    AcuteAngle,
    /// A track on an SMD pad that is wider than the rule's share of the pad width (spec Q-052 §4.10).
    SmdNeckDown,
    /// Report option "Report Drilled SMT Pads": a surface-mount pad with a hole (QUEUE Q-074).
    DrilledSmtPad,
    /// Report option "Report Multilayer Pads with 0 size Hole": a through (multilayer) pad without a hole (Q-074).
    ZeroHolePad,
    /// Report option "Report Broken Planes": a piece of a plane net's copper on a plane layer that is cut off from
    /// the rest of that net's plane copper and still holds connections (Q-074).
    BrokenPlane,
    /// Report option "Report Dead Copper larger than": copper that is connected to nothing (a pour or plane island
    /// touching no other copper of its net) or copper without a net, including every piece of a plane layer that
    /// has no plane net (Q-074, Q-287).
    DeadCopper,
    /// A 3D body that the file puts on the other side of the board than its component (Q-493).
    BodySide,
    /// A manufacturability finding that no rule type covers (DFM check, QUEUE Q-118): hole aspect ratio, solder
    /// mask opening, silkscreen line width and text height.
    Manufacturing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    /// The rule type the violation is counted under; `None` = a report option (necks, starved thermals).
    pub rule_type: Option<RuleType>,
    /// The rule that set the limit, when the rule set could name it.
    pub rule: Option<RuleId>,
    pub rule_name: String,
    pub detail: ViolationKind,
    pub layer: Option<Layer>,
    /// The board objects involved (0–2; a net in pieces lists one object per piece).
    pub objects: Vec<ObjectId>,
    /// One text per involved thing, in message order (also for things without an object id: the board outline).
    pub object_text: Vec<String>,
    /// Names of the nets involved.
    pub nets: Vec<String>,
    pub actual: Option<Coord>,
    pub required: Option<Coord>,
    /// Marker location.
    pub at: Point,
    /// What a jump should show.
    pub bbox: Rect,
    pub severity: Severity,
    pub message: String,
    /// The distance line of the marker: the closest points of the two objects (Component Clearance with the rule's
    /// "Show actual violation distances" on – QUEUE Q-107); `None` = a marker without a line.
    pub line: Option<(Point, Point)>,
}

/// Format `v` with `dp` decimals, normalizing `-0.000...` to `0.000...`.
pub(crate) fn fmt_f64_dp(v: f64, dp: usize) -> String {
    let s = format!("{v:.dp$}");
    if let Some(rest) = s.strip_prefix('-') {
        if rest.bytes().all(|b| b == b'0' || b == b'.') {
            return rest.to_string();
        }
    }
    s
}

fn fmt_mm_dp(c: Coord, dp: usize) -> String {
    format!("{} mm", fmt_f64_dp(tr_model::units::to_mm(c), dp))
}

/// Millimetres with three decimals: `0.127 mm`.
pub fn mm_text(c: Coord) -> String {
    fmt_mm_dp(c, 3)
}

/// Millimetre texts for a compared pair `(a, b)`, growing decimals (3..=8) until they differ.
pub fn mm_pair(a: Coord, b: Coord) -> (String, String) {
    if a == b {
        return (mm_text(a), mm_text(b));
    }
    for dp in 3..=8 {
        let sa = fmt_mm_dp(a, dp);
        let sb = fmt_mm_dp(b, dp);
        if sa != sb {
            return (sa, sb);
        }
    }
    (fmt_mm_dp(a, 8), fmt_mm_dp(b, 8))
}

/// Float texts for a compared pair `(a, b)`, growing decimals (`min_dp..=max_dp`) until they differ.
pub(crate) fn f64_pair(a: f64, b: f64, min_dp: usize, max_dp: usize) -> (String, String) {
    let max_dp = max_dp.max(min_dp);
    if a == b {
        return (fmt_f64_dp(a, min_dp), fmt_f64_dp(b, min_dp));
    }
    for dp in min_dp..=max_dp {
        let sa = fmt_f64_dp(a, dp);
        let sb = fmt_f64_dp(b, dp);
        if sa != sb {
            return (sa, sb);
        }
    }
    (fmt_f64_dp(a, max_dp), fmt_f64_dp(b, max_dp))
}

/// Format `v` with up to `max_dp` decimals, normalizing `-0.0` to `0` and trimming trailing zeros.
pub(crate) fn fmt_f64_trim(v: f64, max_dp: usize) -> String {
    let mut s = fmt_f64_dp(v, max_dp);
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        s.truncate(trimmed.len());
    }
    s
}

/// Format `(actual, limit)` with compact trimmed `limit` and growing `actual` decimals until rounded texts differ.
pub(crate) fn f64_against_limit(
    actual: f64,
    limit: f64,
    min_dp: usize,
    max_dp: usize,
) -> (String, String) {
    let max_dp = max_dp.max(min_dp);
    let lim_s = fmt_f64_trim(limit, max_dp);
    if actual == limit {
        return (fmt_f64_dp(actual, min_dp), lim_s);
    }
    for dp in min_dp..=max_dp {
        let sa = fmt_f64_dp(actual, dp);
        let sb = fmt_f64_dp(limit, dp);
        if sa != sb {
            return (sa, lim_s);
        }
    }
    (fmt_f64_dp(actual, max_dp), lim_s)
}

impl Violation {
    /// Type name for lists and the report (`Clearance`, `Un-Routed Net`, `Polygon neck` …).
    pub fn type_name(&self) -> &str {
        match (&self.rule_type, self.detail) {
            (Some(t), _) => t.display_name(),
            (None, ViolationKind::Neck) => "Polygon neck",
            (None, ViolationKind::StarvedThermal) => "Starved thermal",
            (None, ViolationKind::DrilledSmtPad) => "Drilled SMT pad",
            (None, ViolationKind::ZeroHolePad) => "Multilayer pad with 0 size hole",
            (None, ViolationKind::BrokenPlane) => "Broken plane",
            (None, ViolationKind::DeadCopper) => "Dead copper",
            (None, ViolationKind::BodySide) => "3D body on the other side",
            (None, ViolationKind::Manufacturing) => "Manufacturing",
            (None, _) => "Check",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::{mil, mm};

    #[test]
    fn mm_pair_matches_mm_text_for_equal_values_including_tie() {
        assert_eq!(mm_text(250_000), "0.003 mm");
        assert_eq!(mm_pair(250_000, 250_000).0, mm_text(250_000));
        assert_eq!(mm_pair(0, 0), ("0.000 mm".into(), "0.000 mm".into()));
    }

    #[test]
    fn mm_pair_keeps_three_decimals_when_sides_already_differ() {
        assert_eq!(
            mm_pair(mm(0.1), mm(0.2)),
            ("0.100 mm".into(), "0.200 mm".into())
        );
    }

    #[test]
    fn mm_pair_grows_decimals_until_sides_differ() {
        assert_eq!(
            mm_pair(mm(1.6), mil(63.0)),
            ("1.6000 mm".into(), "1.6002 mm".into())
        );
        assert_eq!(
            mm_pair(0, 400),
            ("0.000000 mm".into(), "0.000004 mm".into())
        );
        assert_eq!(
            mm_pair(0, 1),
            ("0.00000000 mm".into(), "0.00000001 mm".into())
        );
    }

    #[test]
    fn mm_pair_normalizes_negative_zero_and_grows_for_tiny_negative() {
        assert_eq!(mm_text(-10_000), "0.000 mm");
        assert_eq!(
            mm_pair(-10_000, 0),
            ("-0.0001 mm".into(), "0.0000 mm".into())
        );
    }

    #[test]
    fn f64_pair_covers_min_dp_growth_negative_zero_and_equal_values() {
        assert_eq!(f64_pair(50.0, 45.0, 1, 6), ("50.0".into(), "45.0".into()));
        assert_eq!(
            f64_pair(45.02, 45.0, 1, 6),
            ("45.02".into(), "45.00".into())
        );
        assert_eq!(
            f64_pair(1.000_002, 1.0, 1, 6),
            ("1.000002".into(), "1.000000".into())
        );
        assert_eq!(fmt_f64_dp(-0.0, 1), "0.0");
        assert_eq!(f64_pair(-0.0, 0.0, 1, 6), ("0.0".into(), "0.0".into()));
        assert_eq!(
            f64_pair(-0.001, 0.0, 1, 6),
            ("-0.001".into(), "0.000".into())
        );
        assert_eq!(f64_pair(90.0, 90.0, 1, 6), ("90.0".into(), "90.0".into()));
    }

    #[test]
    fn fmt_f64_trim_removes_trailing_zeros_and_normalizes_negative_zero() {
        assert_eq!(fmt_f64_trim(45.0, 6), "45");
        assert_eq!(fmt_f64_trim(10.0, 2), "10");
        assert_eq!(fmt_f64_trim(7.5, 2), "7.5");
        assert_eq!(fmt_f64_trim(10.25, 6), "10.25");
        assert_eq!(fmt_f64_trim(90.0, 2), "90");
        assert_eq!(fmt_f64_trim(-0.0, 6), "0");
        assert_eq!(fmt_f64_trim(-0.000_000_1, 6), "0");
        assert_eq!(fmt_f64_trim(10.0, 0), "10");
        assert_eq!(fmt_f64_trim(-1.5, 2), "-1.5");
    }

    #[test]
    fn f64_against_limit_keeps_compact_limit_and_grows_actual_precision() {
        assert_eq!(
            f64_against_limit(50.0, 45.0, 1, 6),
            ("50.0".into(), "45".into())
        );
        assert_eq!(
            f64_against_limit(45.02, 45.0, 1, 6),
            ("45.02".into(), "45".into())
        );
        assert_eq!(
            f64_against_limit(44.96, 45.0, 1, 6),
            ("44.96".into(), "45".into())
        );
        assert_eq!(
            f64_against_limit(10.7, 10.0, 1, 6),
            ("10.7".into(), "10".into())
        );
        assert_eq!(
            f64_against_limit(10.04, 10.0, 1, 6),
            ("10.04".into(), "10".into())
        );
        assert_eq!(
            f64_against_limit(7.48, 7.5, 1, 6),
            ("7.48".into(), "7.5".into())
        );
        assert_eq!(
            f64_against_limit(10.251, 10.25, 1, 6),
            ("10.3".into(), "10.25".into())
        );
        assert_eq!(
            f64_against_limit(10.249, 10.25, 1, 6),
            ("10.249".into(), "10.25".into())
        );
        assert_eq!(
            f64_against_limit(10.151, 10.15, 1, 6),
            ("10.151".into(), "10.15".into())
        );
        // Never rounds actual past limit on boundary cases
        assert_eq!(
            f64_against_limit(45.055, 45.06, 1, 6),
            ("45.05".into(), "45.06".into())
        );
        assert_eq!(
            f64_against_limit(45.056, 45.06, 1, 6),
            ("45.056".into(), "45.06".into())
        );
        assert_eq!(
            f64_against_limit(45.06, 45.055, 1, 6),
            ("45.06".into(), "45.055".into())
        );
        assert_eq!(
            f64_against_limit(-0.0, 0.0, 1, 6),
            ("0.0".into(), "0".into())
        );
        assert_eq!(
            f64_against_limit(45.0, 45.0, 1, 6),
            ("45.0".into(), "45".into())
        );
        assert_eq!(
            f64_against_limit(45.000_000_1, 45.0, 1, 6),
            ("45.000000".into(), "45".into())
        );
    }
}
