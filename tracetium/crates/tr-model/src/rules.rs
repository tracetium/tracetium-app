//! Design rules (v0: the kinds geometry, routing and outputs need). Scopes are kept as parsed simple forms; anything
//! the model cannot parse stays as [`Scope::Query`] with the raw query text (RefEDA query language) so writers can
//! round-trip it and checkers can report "not evaluated".

use crate::ids::RuleId;
use crate::layer::Layer;
use crate::pcb::ConnectStyle;
use crate::units::{Angle, Coord};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    All,
    Net(String),
    NetClass(String),
    DiffPair(String),
    DiffPairClass(String),
    Layer(Layer),
    Component(String),
    /// Unparsed query (RefEDA query language text).
    Query(String),
}

/// Min / preferred / max triple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range3 {
    pub min: Coord,
    pub preferred: Coord,
    pub max: Coord,
}

impl Range3 {
    pub fn fixed(v: Coord) -> Range3 {
        Range3 {
            min: v,
            preferred: v,
            max: v,
        }
    }
}

/// [`RuleKind::PolygonConnectFull`] from JSON. A document written before every kind had its own spoke angle has one
/// `relief_angle`, which was the angle of all kinds.
mod connect_json {
    use super::*;
    use serde::Deserializer;

    #[derive(Deserialize)]
    struct Stored {
        th_pad: ConnectStyle,
        smd_pad: ConnectStyle,
        via: ConnectStyle,
        #[serde(alias = "relief_angle")]
        th_pad_angle: Angle,
        smd_pad_angle: Option<Angle>,
        via_angle: Option<Angle>,
        th_pad_auto: Option<Coord>,
        smd_pad_auto: Option<Coord>,
        via_auto: Option<Coord>,
    }

    type Fields = (
        ConnectStyle,
        ConnectStyle,
        ConnectStyle,
        Angle,
        Angle,
        Angle,
        Option<Coord>,
        Option<Coord>,
        Option<Coord>,
    );

    /// The fields in the order of the variant.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Fields, D::Error> {
        let s = Stored::deserialize(d)?;
        Ok((
            s.th_pad,
            s.smd_pad,
            s.via,
            s.th_pad_angle,
            s.smd_pad_angle.unwrap_or(s.th_pad_angle),
            s.via_angle.unwrap_or(s.th_pad_angle),
            s.th_pad_auto,
            s.smd_pad_auto,
            s.via_auto,
        ))
    }
}

/// Spoke angle of plane reliefs whose rule stores none, for the plane geometry and the plane Gerber alike: spokes at
/// 45 / 135 / 225 / 315°, two at 45 / 225°, on the board axes whatever the pad's rotation (measured on 44 reliefs in
/// RefEDA's Gerber output, Q-438; 0° before).
pub const PLANE_RELIEF_ANGLE: Angle = 45.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RuleKind {
    /// Copper-to-copper clearance between scope 1 and scope 2 objects.
    Clearance {
        gap: Coord,
    },
    Width {
        width: Range3,
    },
    ViaStyle {
        diameter: Range3,
        hole: Range3,
    },
    DiffPair {
        width: Range3,
        gap: Range3,
        max_uncoupled: Coord,
    },
    /// Which copper layers routing may use (empty = all).
    RoutingLayers {
        layers: Vec<u8>,
    },
    PolygonConnect {
        style: ConnectStyle,
    },
    PlaneConnect {
        style: ConnectStyle,
    },
    PlaneClearance {
        gap: Coord,
    },
    SolderMaskExpansion {
        expansion: Coord,
    },
    PasteMaskExpansion {
        expansion: Coord,
    },
    HoleSize {
        min: Coord,
        max: Coord,
    },
    HoleToHoleClearance {
        gap: Coord,
    },
    MinAnnularRing {
        ring: Coord,
    },
    BoardOutlineClearance {
        gap: Coord,
    },
    SilkToSolderMask {
        gap: Coord,
    },
    /// Polygon connect per object kind (since 0.4.0). Readers emit it NEXT TO `PolygonConnect { style }` (= the
    /// through-hole pad style) from the same rule, so code that only knows `PolygonConnect` keeps working.
    #[serde(deserialize_with = "connect_json::deserialize")]
    PolygonConnectFull {
        th_pad: ConnectStyle,
        smd_pad: ConnectStyle,
        via: ConnectStyle,
        /// Spoke angles in degrees, one per object kind (RefEDA offers 45, 90 and 135 and stores one for each).
        th_pad_angle: Angle,
        smd_pad_angle: Angle,
        via_angle: Angle,
        /// Conductors Auto per object kind: one conductor in the middle of every edge of the land instead of the
        /// style's `entries` at the angle. The value is the Min Distance between conductors, 0 = none.
        th_pad_auto: Option<Coord>,
        smd_pad_auto: Option<Coord>,
        via_auto: Option<Coord>,
    },
    /// Plane connect per object kind (since 0.5.0, LOUT request 16). Readers emit it NEXT TO `PlaneConnect { style }`
    /// (= the pad style) from the same rule. `*_expansion` = RefEDA "relief expansion": distance from the hole /
    /// land edge to the INNER edge of the air gap. `relief_angle`: `None` = the file stores no spoke angle;
    /// consumers then use [`PLANE_RELIEF_ANGLE`].
    PlaneConnectFull {
        pad: ConnectStyle,
        via: ConnectStyle,
        pad_expansion: Coord,
        via_expansion: Coord,
        relief_angle: Option<Angle>,
    },
    /// Net length limits (since 0.4.0).
    Length {
        min: Coord,
        max: Coord,
    },
    /// Matched net lengths within `tolerance` (since 0.4.0).
    MatchedLengths {
        tolerance: Coord,
    },
    // ---- since 0.23.0 (Q-041 phase 2): typed views of the remaining file kinds; every other key stays in `Rule::raw`
    /// `ALLOWED`: the scoped nets may short.
    ShortCircuit {
        allowed: bool,
    },
    UnRoutedNet {
        check_bad_connections: bool,
    },
    UnConnectedPin,
    /// File kind `UnpouredPolygon` (display name "Modified Polygon").
    ModifiedPolygon,
    ViasUnderSmd {
        allowed: bool,
    },
    NetAntennae {
        tolerance: Coord,
    },
    SilkToSilk {
        gap: Coord,
    },
    SilkToBoardRegion,
    MinSolderMaskSliver {
        width: Coord,
    },
    /// `mode` = the file's COLLISIONCHECKMODE number (meaning of the values UNVERIFIED).
    ComponentClearance {
        gap: Coord,
        vertical_gap: Coord,
        mode: i32,
        show_distances: bool,
    },
    Height {
        height: Range3,
    },
    LayerPairs {
        enforce: bool,
    },
    SmdToCorner {
        distance: Coord,
    },
    SmdToPlane {
        distance: Coord,
    },
    SmdEntry {
        any_angle: bool,
        corner: bool,
        side: bool,
    },
    /// Acute Angle (`MINIMUM`, `CHECKTRACKSONLY`; read from files since Q-431). A record without a readable limit stays
    /// [`RuleKind::Other`].
    /// `min_angle_deg`: the smallest angle allowed between two pieces of copper that meet; `tracks_only`: only
    /// track-to-track corners are looked at.
    AcuteAngle {
        min_angle_deg: f64,
        tracks_only: bool,
    },
    /// SMD Neck-Down (`PERCENT`; read from files since Q-431, like [`RuleKind::AcuteAngle`]): the largest allowed
    /// track width on an SMD pad in percent of the pad's shorter side.
    SmdNeckDown {
        percent: f64,
    },
    /// `style` as the file writes it (corpus: "45-Degree").
    RoutingCorners {
        style: String,
        min_setback: Coord,
        max_setback: Coord,
    },
    RoutingPriority {
        priority: u32,
    },
    /// `topology` as the file writes it (corpus: "Shortest").
    RoutingTopology {
        topology: String,
    },
    /// Texts as the file writes them (corpus: style "Auto", direction "Alternating" / "OutThenIn", BGA direction
    /// "Out", via mode "Centered").
    FanoutControl {
        style: String,
        direction: String,
        bga_direction: String,
        via_mode: String,
        via_grid: Coord,
    },
    Creepage {
        distance: Coord,
    },
    SupplyNets {
        voltage: f64,
    },
    /// Fabrication (`assembly: false`) or assembly testpoint style.
    TestpointStyle {
        assembly: bool,
        size: Range3,
        hole: Range3,
        grid: Coord,
        use_grid: bool,
        grid_tolerance: Coord,
        allow_top: bool,
        allow_bottom: bool,
        under_component: bool,
    },
    /// Fabrication / assembly testpoint usage; `valid` = the file's VALID number (meaning UNVERIFIED), `None` when
    /// the record has no such key (the corpus assembly-usage rules).
    TestpointUsage {
        assembly: bool,
        valid: Option<i32>,
        allow_multiple: bool,
    },
    /// Hole size limits in percent of the pad size (`ABSOLUTEVALUES=FALSE`; `HoleSize` holds the absolute form).
    HoleSizePercent {
        min: f64,
        max: f64,
    },
    /// Per-layer widths of a Width rule: `(layer key, widths)` for every layer the record carries, layer key as the
    /// file writes it ("TOPLAYER", "MIDLAYER3" …). Read as an EXTRA rule next to its `Width` (like
    /// `ClearanceObjects`; kind name "WidthLayers", so it never answers a plain width query).
    WidthLayers {
        layers: Vec<(String, Range3)>,
    },
    /// Per-layer width / gap table of a DiffPairsRouting rule (an EXTRA rule next to its `DiffPair`; kind name
    /// "DiffPairLayers"). A gap value the record does not carry is 0.
    DiffPairLayers {
        layers: Vec<(String, Range3, Range3)>,
    },
    /// Any other RefEDA/KiCad rule kept for round trips: kind name + raw key/values.
    /// The per object-kind table of a RefEDA clearance rule (`OBJECTCLEARANCES`): `(kind a, kind b, gap)` for every
    /// pair stored in the file, kinds as RefEDA names them – "Arc", "Track", "SMDPad", "THPad", "Via", "Fill", "Poly",
    /// "Region", "Text", "Hole". Read as an EXTRA rule next to its `Clearance` (same name, priority and scopes; kind
    /// name "ClearanceObjects", so it never answers a plain clearance query). A pair's gap replaces the rule's `gap`
    /// for that pair of object kinds – e.g. polygon to hole 0.25 mm in a 0.15 mm rule (corpus, R20261102T2207).
    ClearanceObjects {
        pairs: Vec<(String, String, Coord)>,
    },
    Other {
        kind: String,
        params: Vec<(String, String)>,
    },
}

/// Resolved plane connection of one pad or via (since 0.5.0) – see [`crate::Board::plane_connection_pad`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlaneConnection {
    pub style: ConnectStyle,
    /// Relief expansion: hole / land edge → inner edge of the air gap.
    pub expansion: Coord,
    /// Spoke angle when the file stores one (`None` = not stored, UNVERIFIED reference default).
    pub relief_angle: Option<Angle>,
}

impl RuleKind {
    pub fn name(&self) -> &str {
        match self {
            RuleKind::Clearance { .. } => "Clearance",
            RuleKind::Width { .. } => "Width",
            RuleKind::ViaStyle { .. } => "RoutingVias",
            RuleKind::DiffPair { .. } => "DiffPairsRouting",
            RuleKind::RoutingLayers { .. } => "RoutingLayers",
            RuleKind::PolygonConnect { .. } => "PolygonConnect",
            RuleKind::PolygonConnectFull { .. } => "PolygonConnect",
            RuleKind::PlaneConnectFull { .. } => "PlaneConnect",
            RuleKind::Length { .. } => "Length",
            RuleKind::MatchedLengths { .. } => "MatchedLengths",
            RuleKind::PlaneConnect { .. } => "PlaneConnect",
            RuleKind::PlaneClearance { .. } => "PlaneClearance",
            RuleKind::SolderMaskExpansion { .. } => "SolderMaskExpansion",
            RuleKind::PasteMaskExpansion { .. } => "PasteMaskExpansion",
            RuleKind::HoleSize { .. } => "HoleSize",
            RuleKind::HoleToHoleClearance { .. } => "HoleToHoleClearance",
            RuleKind::MinAnnularRing { .. } => "MinimumAnnularRing",
            RuleKind::BoardOutlineClearance { .. } => "BoardOutlineClearance",
            RuleKind::SilkToSolderMask { .. } => "SilkToSolderMaskClearance",
            RuleKind::ClearanceObjects { .. } => "ClearanceObjects",
            RuleKind::ShortCircuit { .. } => "ShortCircuit",
            RuleKind::UnRoutedNet { .. } => "UnRoutedNet",
            RuleKind::UnConnectedPin => "UnConnectedPin",
            RuleKind::ModifiedPolygon => "UnpouredPolygon",
            RuleKind::ViasUnderSmd { .. } => "ViasUnderSMD",
            RuleKind::NetAntennae { .. } => "NetAntennae",
            RuleKind::SilkToSilk { .. } => "SilkToSilkClearance",
            RuleKind::SilkToBoardRegion => "SilkToBoardRegionClearance",
            RuleKind::MinSolderMaskSliver { .. } => "MinimumSolderMaskSliver",
            RuleKind::ComponentClearance { .. } => "ComponentClearance",
            RuleKind::Height { .. } => "Height",
            RuleKind::LayerPairs { .. } => "LayerPairs",
            RuleKind::SmdToCorner { .. } => "SMDToCorner",
            RuleKind::SmdToPlane { .. } => "SMDToPlane",
            RuleKind::SmdEntry { .. } => "SMDEntry",
            RuleKind::AcuteAngle { .. } => "AcuteAngle",
            RuleKind::SmdNeckDown { .. } => "SMDNeckDown",
            RuleKind::RoutingCorners { .. } => "RoutingCorners",
            RuleKind::RoutingPriority { .. } => "RoutingPriority",
            RuleKind::RoutingTopology { .. } => "RoutingTopology",
            RuleKind::FanoutControl { .. } => "FanoutControl",
            RuleKind::Creepage { .. } => "Creepage",
            RuleKind::SupplyNets { .. } => "SupplyNets",
            RuleKind::TestpointStyle {
                assembly: false, ..
            } => "FabricationTestpoint",
            RuleKind::TestpointStyle { assembly: true, .. } => "AssemblyTestpoint",
            RuleKind::TestpointUsage {
                assembly: false, ..
            } => "FabricationTestPointUsage",
            RuleKind::TestpointUsage { assembly: true, .. } => "AssemblyTestPointUsage",
            RuleKind::HoleSizePercent { .. } => "HoleSize",
            RuleKind::WidthLayers { .. } => "WidthLayers",
            RuleKind::DiffPairLayers { .. } => "DiffPairLayers",
            RuleKind::Other { kind, .. } => kind,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: RuleId,
    pub name: String,
    pub enabled: bool,
    /// 1 = highest priority (RefEDA convention).
    pub priority: u32,
    pub scope1: Scope,
    /// Second scope for binary rules (clearance); `Scope::All` for unary rules.
    pub scope2: Scope,
    pub kind: RuleKind,
    pub comment: String,
    /// SolderMaskExpansion rules only: tenting of vias (and "from rule" pads) on the top / bottom side – RefEDA
    /// ISTENTINGTOP / ISTENTINGBOTTOM (bottom = top when absent). `None` = not a mask rule or not read (since 0.17.0).
    #[serde(default)]
    pub tenting: Option<(bool, bool)>,
    /// `UNIQUEID` of the file record (since 0.23.0; empty = not from a file / not assigned yet).
    #[serde(default)]
    pub unique_id: String,
    /// `NETSCOPE` of the file record (since 0.23.0).
    #[serde(default)]
    pub net_scope: NetScope,
    /// The source record, key / value pairs in file order, untouched keys included (since 0.23.0). It is the truth
    /// for saving: `kind` and the other fields are the typed VIEW of it, refreshed by the `BoardBuilder` rule
    /// setters. Empty = a rule that did not come from a reference file (import, tests): the board
    /// writer makes a record for a clearance (or board edge) rule between all objects and refuses to save any other one (Q-281).
    #[serde(default)]
    pub raw: Vec<(String, String)>,
    /// Ordinal in front of the file record (= [`crate::rule_types::RuleTypeInfo::ordinal`] on the corpus).
    #[serde(default)]
    pub ordinal: Option<u16>,
    /// `Some(primary)` = an EXTRA view rule (`PolygonConnectFull`, `PlaneConnectFull`, `ClearanceObjects`,
    /// `WidthLayers`, `DiffPairLayers`) generated from the record of rule `primary`; it has no record of its own, is
    /// never saved and is not listed in the rules editor (since 0.23.0).
    #[serde(default)]
    pub derived_from: Option<RuleId>,
}

/// Which net relation a rule applies to (`NETSCOPE`; since 0.23.0). The corpus has `AnyNet` and `DifferentNets`;
/// `SameNet` is the third documented value, anything else is kept as text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetScope {
    /// Not from a file record.
    #[default]
    Unspecified,
    DifferentNets,
    SameNet,
    AnyNet,
    Other(String),
}

impl NetScope {
    pub fn from_text(s: &str) -> NetScope {
        match s {
            "DifferentNets" => NetScope::DifferentNets,
            "SameNet" => NetScope::SameNet,
            "AnyNet" => NetScope::AnyNet,
            o => NetScope::Other(o.to_string()),
        }
    }
}

impl Rule {
    /// The rule's type in the catalogue: from the record's `RULEKIND` when it has one, else from the typed kind.
    pub fn rule_type(&self) -> crate::rule_types::RuleType {
        crate::rule_types::RuleType::from_kind(self.param("RULEKIND").unwrap_or(self.kind.name()))
    }
    /// Value of a record key (ASCII case-insensitive, like the file readers).
    pub fn param(&self, key: &str) -> Option<&str> {
        self.raw
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
    /// Scope text as the file stores it (`n` = 1 or 2); `None` for a rule without a record.
    pub fn scope_text(&self, n: u8) -> Option<&str> {
        self.param(if n == 2 {
            "SCOPE2EXPRESSION"
        } else {
            "SCOPE1EXPRESSION"
        })
    }
    /// An extra view rule without a record of its own (see [`Rule::derived_from`]).
    pub fn is_derived(&self) -> bool {
        self.derived_from.is_some()
    }
}

/// What the resolver knows about an object when matching scopes.
#[derive(Debug, Clone, Copy, Default)]
pub struct ObjCtx<'a> {
    pub net: Option<&'a str>,
    pub classes: &'a [&'a str],
    pub layer: Option<Layer>,
    pub component: Option<&'a str>,
    pub diff_pair: Option<&'a str>,
}

/// Does `scope` match the object? `None` = scope cannot be evaluated by the model (raw query).
pub fn scope_matches(scope: &Scope, o: &ObjCtx) -> Option<bool> {
    Some(match scope {
        Scope::All => true,
        Scope::Net(n) => o.net == Some(n.as_str()),
        Scope::NetClass(c) => o.classes.iter().any(|x| x == c),
        Scope::DiffPair(d) => o.diff_pair == Some(d.as_str()),
        Scope::DiffPairClass(_) => return None,
        Scope::Layer(l) => o.layer == Some(*l),
        Scope::Component(c) => o.component == Some(c.as_str()),
        Scope::Query(q) => return eval_query(q, o, None),
    })
}

/// Like [`scope_matches`], with the object kind known ("Pad", "SMDPad", "Via", "Track", "Arc", "Fill", "Region",
/// "Polygon", "Text") for queries such as `IsPad` (since 0.4.0).
pub fn scope_matches_kind(scope: &Scope, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
    match scope {
        Scope::Query(q) => eval_query(q, o, kind),
        s => scope_matches(s, o),
    }
}

/// What a board knows about an object on top of its [`ObjCtx`] (see [`scope_matches_known`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct Known<'a> {
    pub copper_count: Option<u8>,
    /// Name the board gives the layer of the context.
    pub layer_name: Option<&'a str>,
    /// Footprint of the component of the context.
    pub footprint: Option<&'a str>,
    /// Classes of that component and of the differential pair of the context.
    pub component_classes: Option<&'a [&'a str]>,
    pub diff_pair_classes: Option<&'a [&'a str]>,
    /// See [`crate::query::Facts::unlisted_component_classes`].
    pub unlisted_component_classes: &'a [&'a str],
    /// See [`crate::query::Facts::unlisted_diff_pair_classes`].
    pub unlisted_diff_pair_classes: &'a [&'a str],
    /// Names of all copper layers: a through-hole pad is on every one of them.
    pub all_layers: Option<&'a [&'a str]>,
    /// Every via is on all copper layers too; `false` = the board has blind or buried ones, so the layers of a via are
    /// not known.
    pub vias_on_all: bool,
}

/// Like [`scope_matches_kind`], with the facts of the board: without them a query such as
/// `IsTrack And OnLayer('Bottom Layer')` is not evaluated.
///
/// A through-hole pad or a via lies on Multi-Layer, whatever copper layer the pair is looked at on: `OnLayer` of a
/// copper layer does not select it, `ExistsOnLayer` does.
pub fn scope_matches_known(
    scope: &Scope,
    o: &ObjCtx,
    kind: Option<&str>,
    known: &Known,
) -> Option<bool> {
    let multi = matches!(kind, Some("Pad" | "Via"));
    let mut o = *o;
    if multi {
        o.layer = Some(Layer::MultiLayer);
    }
    let q = match scope {
        Scope::Query(q) => q.clone(),
        Scope::DiffPairClass(c) => {
            format!("InDifferentialPairClass('{}')", c.replace('\'', "''"))
        }
        _ => return scope_matches(scope, &o),
    };
    let multi_name = Layer::MultiLayer.default_name(known.copper_count.unwrap_or(0));
    let e = crate::query::parse(&q).ok()?;
    e.matches(&crate::query::Facts {
        copper_count: known.copper_count,
        layer_name: if multi {
            Some(&multi_name)
        } else {
            known.layer_name
        },
        exists_on: known
            .all_layers
            .filter(|_| kind == Some("Pad") || (multi && known.vias_on_all)),
        footprint: known.footprint,
        component_classes: known.component_classes,
        diff_pair_classes: known.diff_pair_classes,
        unlisted_component_classes: known.unlisted_component_classes,
        unlisted_diff_pair_classes: known.unlisted_diff_pair_classes,
        ..o.facts(kind)
    })
}

/// Evaluate a reference-tool query for an object (since 0.4.0; since 0.22.0 a thin wrapper over [`crate::query`]:
/// full operator grammar, wildcards and variadic name lists). `kind` = "Pad" (through-hole), "SMDPad", "Via", "Track",
/// "Arc", "Fill", "Region", "Polygon", "Text" or `None` when the caller does not know it. `None` = not evaluated
/// (syntax error, unknown keyword, or a fact the context does not carry).
pub fn eval_query(q: &str, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
    let e = crate::query::parse(q).ok()?;
    e.matches(&o.facts(kind))
}

impl<'a> ObjCtx<'a> {
    /// The context as query facts: what `ObjCtx` carries is known, everything else stays unknown.
    pub fn facts(&self, kind: Option<&'a str>) -> crate::query::Facts<'a> {
        crate::query::Facts {
            net: self.net,
            net_classes: self.classes,
            component: self.component,
            diff_pair: self.diff_pair,
            kind,
            layer: self.layer,
            ..Default::default()
        }
    }
}

/// Helper used by `Board::rule_for*`: pick the first enabled rule (by priority) whose scopes match. Rules with raw
/// queries are skipped (counted in `skipped`). Object kinds unknown – kind words (`IsPad`, `IsPoly` …) cannot be
/// evaluated; use [`resolve_kind`] when the kinds are known.
pub fn resolve<'r, F>(
    rules: impl Iterator<Item = &'r Rule>,
    kind_ok: F,
    a: &ObjCtx,
    b: Option<&ObjCtx>,
) -> (Option<&'r Rule>, usize)
where
    F: Fn(&RuleKind) -> bool,
{
    resolve_kind(rules, kind_ok, (a, None), b.map(|b| (b, None)))
}

/// Kind-aware rule resolution (since 0.8.1, LGEO request 20): like [`resolve`], but each object carries its kind
/// (`"Pad"`, `"SMDPad"`, `"Via"`, `"Track"`, `"Arc"`, `"Fill"`, `"Region"`, `"Polygon"`; `None` = unknown) so scopes
/// such as `IsElectrical or IsPoly` (how the reference's own files scope `BoardOutlineClearance`) are evaluated
/// instead of skipped. Same priority order, either-order pair matching and skip counting as [`resolve`].
pub fn resolve_kind<'r, F>(
    rules: impl Iterator<Item = &'r Rule>,
    kind_ok: F,
    a: (&ObjCtx, Option<&str>),
    b: Option<(&ObjCtx, Option<&str>)>,
) -> (Option<&'r Rule>, usize)
where
    F: Fn(&RuleKind) -> bool,
{
    let holds = |s: &Scope, o: (&ObjCtx, Option<&str>)| scope_matches_kind(s, o.0, o.1);
    resolve_scopes(rules, kind_ok, a, b, holds)
}

/// The search of [`resolve_kind`] with the scopes evaluated by `holds` – a caller that knows more about its objects
/// than [`ObjCtx`] carries (the board: layer names, component classes) gives its own.
pub(crate) fn resolve_scopes<'r, F, O: Copy>(
    rules: impl Iterator<Item = &'r Rule>,
    kind_ok: F,
    a: O,
    b: Option<O>,
    holds: impl Fn(&Scope, O) -> Option<bool>,
) -> (Option<&'r Rule>, usize)
where
    F: Fn(&RuleKind) -> bool,
{
    let mut v: Vec<&Rule> = rules.filter(|r| r.enabled && kind_ok(&r.kind)).collect();
    v.sort_by_key(|r| (r.priority, r.id));
    let mut skipped = 0;
    for r in v {
        let m = match b {
            None => holds(&r.scope1, a),
            Some(b) => {
                let ab = holds(&r.scope1, a)
                    .zip(holds(&r.scope2, b))
                    .map(|(x, y)| x && y);
                let ba = holds(&r.scope1, b)
                    .zip(holds(&r.scope2, a))
                    .map(|(x, y)| x && y);
                match (ab, ba) {
                    (Some(x), Some(y)) => Some(x || y),
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    _ => None,
                }
            }
        };
        match m {
            Some(true) => return (Some(r), skipped),
            Some(false) => {}
            None => skipped += 1,
        }
    }
    (None, skipped)
}
