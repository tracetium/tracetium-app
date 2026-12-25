//! What the rules editor can show and change in a rule record, per rule type (since 0.25.0, Q-041 phase 6).
//!
//! Every entry names a record key that was SEEN in files of that rule type (local corpus, 40 kinds; Length / Matched Lengths measured in RefEDA, N-046) – the editor
//! shows a field only when the record carries its key and never adds a key on its own. A key whose value spellings
//! are known only in part is [`FieldKind::Text`] (shown, not editable); [`FieldKind::Choice`] lists exactly the
//! spellings seen. Everything a type's list does not name is shown as a stored key / value pair.

use crate::rule_record::{length_text, parse_length, COMMON_KEYS};
use crate::rule_types::RuleType;
use crate::units::{to_refeda, Coord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A length; written back in the form the record holds (`…mil`, `…mm` or a bare number of 1/10000 mil).
    Length,
    Bool,
    /// A check box whose key the record holds only while it is ticked (`KEY=TRUE`); unticking removes the key
    /// (measured in RefEDA for the Component Clearance boxes, Q-135). Shown even when the key is absent.
    Flag,
    Int,
    Float,
    /// One of the listed spellings (the record's own value is always kept selectable).
    Choice(&'static [&'static str]),
    /// Shown as stored; not editable in this version.
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
}

/// A minimum / preferred / maximum group of a type: the editor refuses min > max and a preferred value outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub min: &'static str,
    pub pref: Option<&'static str>,
    pub max: &'static str,
    pub what: &'static str,
}

macro_rules! f {
    ($key:expr, $label:expr, $kind:expr $(,)?) => {
        Field {
            key: $key,
            label: $label,
            kind: $kind,
        }
    };
}
use FieldKind::{Bool, Flag, Float, Int, Length, Text};

const CONNECT: FieldKind = FieldKind::Choice(&["Relief", "Direct", "NoConnect"]);

const TESTPOINT_STYLE: &[Field] = &[
    f!("MINSIZE", "Min Size", Length),
    f!("PREFEREDSIZE", "Preferred Size", Length),
    f!("MAXSIZE", "Max Size", Length),
    f!("MINHOLESIZE", "Min Hole Size", Length),
    f!("PREFEREDHOLESIZE", "Preferred Hole Size", Length),
    f!("MAXHOLESIZE", "Max Hole Size", Length),
    f!("USEGRID", "Use Grid", Bool),
    f!("TESTPOINTGRID", "Grid", Length),
    f!("GRIDTOLERANCE", "Grid Tolerance", Length),
    f!("ALLOWSIDETOP", "Allow Top Side", Bool),
    f!("ALLOWSIDEBOTTOM", "Allow Bottom Side", Bool),
    f!(
        "TESTPOINTUNDERCOMPONENT",
        "Allow Testpoint Under Component",
        Bool,
    ),
    f!("SIDE", "Side", Text),
];
const TESTPOINT_USAGE: &[Field] = &[
    f!("ALLOWMULTIPLE", "Allow More Testpoints", Bool),
    f!("VALID", "Testpoint", Text),
];
const PASTE: &[Field] = &[
    f!("EXPANSION", "Expansion", Length),
    f!("PERCENT", "Expansion (% of the area)", Float),
];

const MASK: &[Field] = &[
    f!("EXPANSION", "Expansion", Length),
    f!(
        "USESEPARATEEXPANSIONS",
        "Bottom has its own Expansion",
        Bool
    ),
    f!("EXPANSIONBOTTOM", "Expansion Bottom", Length),
    f!("ISTENTINGTOP", "Tented Top", Bool),
    f!("ISTENTINGBOTTOM", "Tented Bottom", Bool),
];

/// The typed fields of a rule type, in the order the editor shows them. Empty = no typed field (a type without
/// parameters, or one whose keys are not known).
pub fn fields(ty: &RuleType) -> &'static [Field] {
    use RuleType as T;
    match ty {
        T::Clearance => &[
            // GAP / GENERICCLEARANCE / OBJECTCLEARANCES are the editor's clearance form
            f!(
                "IGNOREPADTOPADCLEARANCEINFOOTPRINT",
                "Ignore Pad to Pad clearances within a footprint",
                Bool,
            ),
        ],
        T::Width => &[
            f!("MINLIMIT", "Min Width", Length),
            f!("PREFEREDWIDTH", "Preferred Width", Length),
            f!("MAXLIMIT", "Max Width", Length),
            f!("MINIMP", "Min Impedance", Text),
            f!("FAVIMP", "Preferred Impedance", Text),
            f!("MAXIMP", "Max Impedance", Text),
        ],
        T::RoutingVias => &[
            f!("MINWIDTH", "Min Via Diameter", Length),
            f!("WIDTH", "Preferred Via Diameter", Length),
            f!("MAXWIDTH", "Max Via Diameter", Length),
            f!("MINHOLEWIDTH", "Min Via Hole Size", Length),
            f!("HOLEWIDTH", "Preferred Via Hole Size", Length),
            f!("MAXHOLEWIDTH", "Max Via Hole Size", Length),
            f!("VIASTYLE", "Via Style", Text),
        ],
        T::DiffPairsRouting => &[
            f!("MINLIMIT", "Min Gap", Length),
            f!("MOSTFREQGAP", "Preferred Gap", Length),
            f!("MAXLIMIT", "Max Gap", Length),
            f!("MAXUNCOUPLEDLENGTH", "Max Uncoupled Length", Length),
            f!("IMPEDANCEPROFILEDRIVEN", "Use Impedance Profile", Text),
        ],
        T::HoleSize => &[
            f!(
                "ABSOLUTEVALUES",
                "Absolute values (off = percent of the pad size)",
                Bool
            ),
            f!("MINLIMIT", "Min Hole Size", Length),
            f!("MAXLIMIT", "Max Hole Size", Length),
            f!("MINPERCENT", "Min Percent", Float),
            f!("MAXPERCENT", "Max Percent", Float),
        ],
        T::HoleToHoleClearance => &[
            f!("GAP", "Hole To Hole Clearance", Length),
            f!("ALLOWSTACKEDMICROVIAS", "Allow Stacked Micro Vias", Bool),
        ],
        T::MinimumAnnularRing => &[f!("MINIMUMRING", "Minimum Annular Ring", Length)],
        T::ShortCircuit => &[f!("ALLOWED", "Allow Short Circuit", Bool)],
        T::UnRoutedNet => &[f!(
            "CHECKBADCONNECTIONS",
            "Check for incomplete connections",
            Bool,
        )],
        T::ViasUnderSmd => &[f!("ALLOWED", "Allow Vias under SMD Pads", Bool)],
        T::NetAntennae => &[f!("NETANTENNAETOLERANCE", "Net Antennae Tolerance", Length)],
        // Length / Matched Lengths: keys measured in RefEDA (N-046, rules_zoo.PcbDoc), not in the corpus; the labels
        // of the Matched Lengths check boxes are OUR words for the keys (the reference dialog texts are UNVERIFIED)
        T::Length => &[
            f!("MINLIMIT", "Minimum", Length),
            f!("MAXLIMIT", "Maximum", Length),
        ],
        T::MatchedLengths => &[
            f!("TOLERANCE", "Tolerance", Length),
            f!(
                "CHECKNETSINDIFFPAIR",
                "Check nets within a differential pair",
                Bool
            ),
            f!(
                "CHECKDIFFPAIRVSDIFFPAIR",
                "Check differential pair vs differential pair",
                Bool
            ),
            f!("CHECKXSIGNALS", "Check xSignals", Bool),
            f!("CHECKOTHERS", "Check other nets", Bool),
        ],
        T::SilkToSilkClearance => &[f!("SILKTOSILKCLEARANCE", "Silk To Silk Clearance", Length)],
        T::SilkToSolderMaskClearance => &[
            f!(
                "MINSILKSCREENTOMASKGAP",
                "Silk To Solder Mask Clearance",
                Length,
            ),
            f!(
                "CLEARANCETOEXPOSEDCOPPER",
                "Check clearance to exposed copper",
                Bool,
            ),
        ],
        T::MinimumSolderMaskSliver => &[f!(
            "MINSOLDERMASKWIDTH",
            "Minimum Solder Mask Sliver",
            Length,
        )],
        T::ComponentClearance => &[
            f!("GAP", "Minimum Horizontal Clearance", Length),
            f!("VERTICALGAP", "Minimum Vertical Clearance", Length),
            f!("SHOWDISTANCES", "Show actual violation distances", Bool),
            f!("COLLISIONCHECKMODE", "Collision Check Mode", Text),
            f!(
                "DONOTCHECKWITHOUT3DBODY",
                "Do not check components without 3D body",
                Flag,
            ),
            f!(
                "CHECKCOMPONENTBOUNDARY",
                "Check clearance by component boundary",
                Flag,
            ),
        ],
        T::Height => &[
            f!("MINHEIGHT", "Minimum", Length),
            f!("PREFHEIGHT", "Preferred", Length),
            f!("MAXHEIGHT", "Maximum", Length),
        ],
        T::LayerPairs => &[f!("ENFORCE", "Enforce layer pairs settings", Bool)],
        T::PlaneClearance => &[f!("CLEARANCE", "Clearance", Length)],
        T::SolderMaskExpansion => MASK,
        T::PasteMaskExpansion => PASTE,
        T::SmdToCorner | T::SmdToPlane => &[f!("DISTANCE", "Distance", Length)],
        T::SmdEntry => &[
            f!("ANYANGLE", "Any Angle", Bool),
            f!("CORNER", "Corner", Bool),
            f!("SIDE", "Side", Bool),
        ],
        T::RoutingCorners => &[
            f!("CORNERSTYLE", "Style", Text),
            f!("MINSETBACK", "Setback", Length),
            f!("MAXSETBACK", "to", Length),
        ],
        T::RoutingPriority => &[f!("ROUTINGPRIORITY", "Routing Priority", Int)],
        T::RoutingTopology => &[f!("TOPOLOGY", "Topology", Text)],
        T::FanoutControl => &[
            f!("FANOUTSTYLE", "Fanout Style", Text),
            f!("FANOUTDIRECTION", "Fanout Direction", Text),
            f!("BGADIR", "Direction From Pad", Text),
            f!("BGAVIAMODE", "Via Placement Mode", Text),
            f!("VIAGRID", "Via Grid", Length),
        ],
        T::Creepage => &[f!("CHECKDISTANCE", "Creepage Distance", Length)],
        // Q-299: keys and default spellings of the factory records measured in RefEDA (`rule_factory`, DEF_1 / 5 /
        // 18 / 21 / 47), no corpus sample; the labels are OUR words. MINIMUM is stored as ` 6.00000000000000E+0001`
        // – only that spelling is measured, so it is shown, not edited.
        T::ParallelSegment => &[f!("GAP", "Gap", Length), f!("LIMIT", "Limit", Length)],
        T::DaisyChainStubLength => &[f!("LIMIT", "Max Stub Length", Length)],
        T::MaximumViaCount => &[f!("LIMIT", "Max Via Count", Int)],
        T::AcuteAngle => &[
            f!("MINIMUM", "Minimum Angle", Text),
            f!("CHECKTRACKSONLY", "Check Tracks Only", Bool),
        ],
        T::SmdNeckDown => &[f!("PERCENT", "Neck-Down (%)", Float)],
        T::SupplyNets => &[f!("VOLTAGE", "Voltage", Float)],
        T::FabricationTestpoint | T::AssemblyTestpoint => TESTPOINT_STYLE,
        T::FabricationTestPointUsage | T::AssemblyTestPointUsage => TESTPOINT_USAGE,
        // per object kind: `<prefix>.<key>` (see `prefixes`), or the bare key of the simple form
        T::PolygonConnect => &[
            f!("CONNECTSTYLE", "Connect Style", CONNECT),
            f!("RELIEFCONDUCTORWIDTH", "Conductor Width", Length),
            f!("RELIEFENTRIES", "Conductors", Int),
            f!("AIRGAPWIDTH", "Air Gap Width", Length),
            f!("POLYGONRELIEFANGLE", "Rotation", Text),
            // keys a rule holds once Conductors Auto was set in the reference (Q-438)
            f!("CONDUCTORBYPADEDGE", "Conductors Auto", Bool),
            f!("ENABLEMINDISTANCE", "Use Min Distance", Bool),
            f!("MINDISTANCE", "Min Distance", Length),
        ],
        T::PlaneConnect => &[
            f!("PLANECONNECTSTYLE", "Connect Style", CONNECT),
            f!("RELIEFCONDUCTORWIDTH", "Conductor Width", Length),
            f!("RELIEFENTRIES", "Conductors", Int),
            f!("RELIEFAIRGAP", "Air-Gap", Length),
            f!("RELIEFEXPANSION", "Expansion", Length),
        ],
        _ => &[],
    }
}

/// Object-kind prefixes of a type whose fields are stored once per kind as `<prefix>.<key>`: `(prefix, title)`.
pub fn prefixes(ty: &RuleType) -> &'static [(&'static str, &'static str)] {
    match ty {
        RuleType::PolygonConnect => &[
            ("THPAD", "Through-hole pads"),
            ("SMDPAD", "SMD pads"),
            ("VIA", "Vias"),
        ],
        RuleType::PlaneConnect => &[("PAD", "Pads"), ("VIA", "Vias")],
        _ => &[],
    }
}

/// Minimum / preferred / maximum groups of a type.
pub fn ranges(ty: &RuleType) -> &'static [Range] {
    use RuleType as T;
    macro_rules! r {
        ($min:expr, $pref:expr, $max:expr, $what:expr $(,)?) => {
            Range {
                min: $min,
                pref: $pref,
                max: $max,
                what: $what,
            }
        };
    }
    match ty {
        T::Width => &[r!("MINLIMIT", Some("PREFEREDWIDTH"), "MAXLIMIT", "Width")],
        T::RoutingVias => &[
            r!("MINWIDTH", Some("WIDTH"), "MAXWIDTH", "Via Diameter"),
            r!(
                "MINHOLEWIDTH",
                Some("HOLEWIDTH"),
                "MAXHOLEWIDTH",
                "Via Hole Size",
            ),
        ],
        T::DiffPairsRouting => &[r!("MINLIMIT", Some("MOSTFREQGAP"), "MAXLIMIT", "Gap")],
        T::HoleSize => &[r!("MINLIMIT", None, "MAXLIMIT", "Hole Size")],
        T::Length => &[r!("MINLIMIT", None, "MAXLIMIT", "Length")],
        T::Height => &[r!("MINHEIGHT", Some("PREFHEIGHT"), "MAXHEIGHT", "Height")],
        T::RoutingCorners => &[r!("MINSETBACK", None, "MAXSETBACK", "Setback")],
        T::FabricationTestpoint | T::AssemblyTestpoint => &[
            r!("MINSIZE", Some("PREFEREDSIZE"), "MAXSIZE", "Size"),
            r!(
                "MINHOLESIZE",
                Some("PREFEREDHOLESIZE"),
                "MAXHOLESIZE",
                "Hole Size",
            ),
        ],
        _ => &[],
    }
}

/// Suffixes of the per-layer keys `<LAYER>_<suffix>` of a type: `(suffix, column title)`.
pub fn layer_columns(ty: &RuleType) -> &'static [(&'static str, &'static str)] {
    match ty {
        RuleType::Width => &[
            ("MINWIDTH", "Min Width"),
            ("PREFWIDTH", "Preferred Width"),
            ("MAXWIDTH", "Max Width"),
        ],
        RuleType::DiffPairsRouting => &[
            ("MINWIDTH", "Min Width"),
            ("PREFWIDTH", "Preferred Width"),
            ("MAXWIDTH", "Max Width"),
            ("MINGAP", "Min Gap"),
            ("PREFGAP", "Preferred Gap"),
            ("MAXGAP", "Max Gap"),
        ],
        _ => &[],
    }
}

fn get<'a>(raw: &'a [(String, String)], key: &str) -> Option<&'a str> {
    raw.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

/// `c` in the form `old` is written in: `…mm` stays millimetres, a bare number stays 1/10000 mil, everything else
/// is mils (the form of the corpus records).
pub fn length_like(old: &str, c: Coord) -> String {
    let t = old.trim();
    if t.ends_with("mm") {
        let s = format!("{:.6}", crate::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    } else if !t.is_empty() && !t.ends_with("mil") && t.parse::<f64>().is_ok() {
        to_refeda(c).to_string()
    } else {
        length_text(c)
    }
}

/// `v` with the number of decimals `old` is written with (`50.0` → `80.0`, `50` → `80`); more decimals when `v`
/// needs them.
pub fn float_like(old: &str, v: f64) -> String {
    let decimals = old.trim().split_once('.').map_or(0, |(_, d)| d.len());
    let fixed = format!("{v:.decimals$}");
    if fixed.parse::<f64>().is_ok_and(|x| (x - v).abs() < 1e-9) {
        fixed
    } else {
        format!("{v}")
    }
}

/// Problems in the values of a record that make the rule invalid (the editor shows the rule red): a minimum above
/// its maximum, a preferred value outside.
pub fn value_issues(ty: &RuleType, raw: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |min: &str, pref: Option<&str>, max: &str, what: &str| {
        let (Some(lo), Some(hi)) = (get(raw, min), get(raw, max)) else {
            return;
        };
        let (lo, hi) = (parse_length(lo), parse_length(hi));
        if lo > hi {
            out.push(format!("Min {what} is above Max {what}"));
            return;
        }
        if let Some(p) = pref.and_then(|k| get(raw, k)).map(parse_length) {
            if p < lo || p > hi {
                out.push(format!("Preferred {what} is outside Min … Max"));
            }
        }
    };
    for r in ranges(ty) {
        check(r.min, r.pref, r.max, r.what);
    }
    // per-layer tables
    let cols = layer_columns(ty);
    if !cols.is_empty() {
        for l in layer_prefixes(raw, cols) {
            let k = |s: &str| format!("{l}_{s}");
            check(
                &k("MINWIDTH"),
                Some(&k("PREFWIDTH")),
                &k("MAXWIDTH"),
                &format!("Width ({l})"),
            );
            if cols.len() > 3 {
                check(
                    &k("MINGAP"),
                    Some(&k("PREFGAP")),
                    &k("MAXGAP"),
                    &format!("Gap ({l})"),
                );
            }
        }
    }
    if *ty == RuleType::HoleSize {
        let n = |k: &str| get(raw, k).and_then(|v| v.trim().parse::<f64>().ok());
        if let (Some(lo), Some(hi)) = (n("MINPERCENT"), n("MAXPERCENT")) {
            if lo > hi {
                out.push("Min Percent is above Max Percent".to_string());
            }
        }
    }
    out
}

/// Layer prefixes of the per-layer keys `<LAYER>_<suffix>` of a record, in record order (each once).
pub fn layer_prefixes(raw: &[(String, String)], columns: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (k, _) in raw {
        let Some((layer, suffix)) = k.rsplit_once('_') else {
            continue;
        };
        if columns.iter().any(|(s, _)| s.eq_ignore_ascii_case(suffix))
            && !layer.is_empty()
            && !out.iter().any(|l| l.eq_ignore_ascii_case(layer))
        {
            out.push(layer.to_string());
        }
    }
    out
}

/// Copper index of a per-layer key prefix (`TOPLAYER`, `MIDLAYER<n>`, `BOTTOMLAYER`) on a board with `copper`
/// copper layers; `None` = a layer the board does not have.
pub fn layer_of_prefix(prefix: &str, copper: u8) -> Option<u8> {
    let p = prefix.to_ascii_uppercase();
    if p == "TOPLAYER" {
        return Some(0);
    }
    if p == "BOTTOMLAYER" {
        return copper.checked_sub(1);
    }
    let n: u8 = p.strip_prefix("MIDLAYER")?.parse().ok()?;
    (n >= 1 && n + 1 < copper).then_some(n)
}

/// Keys of a record that are neither common rule keys nor named by the type's fields, per-layer columns or the
/// clearance form – the editor lists them as stored pairs.
pub fn other_keys<'a>(ty: &RuleType, raw: &'a [(String, String)]) -> Vec<&'a (String, String)> {
    let fl = fields(ty);
    let pre = prefixes(ty);
    let cols = layer_columns(ty);
    let clearance = matches!(ty, RuleType::Clearance | RuleType::BoardOutlineClearance);
    raw.iter()
        .filter(|(k, _)| {
            if COMMON_KEYS.iter().any(|c| c.eq_ignore_ascii_case(k)) {
                return false;
            }
            if clearance
                && ["GAP", "GENERICCLEARANCE", "OBJECTCLEARANCES"]
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(k))
            {
                return false;
            }
            let bare = match k.split_once('.') {
                Some((p, rest)) if pre.iter().any(|(x, _)| x.eq_ignore_ascii_case(p)) => rest,
                _ => k.as_str(),
            };
            if fl.iter().any(|f| f.key.eq_ignore_ascii_case(bare)) {
                return false;
            }
            if let Some((_, suffix)) = k.rsplit_once('_') {
                if cols.iter().any(|(s, _)| s.eq_ignore_ascii_case(suffix)) {
                    return false;
                }
            }
            true
        })
        .collect()
}

// ---- clearance: minimum clearance + the object-kind matrix --------------------------------------------------

/// Object kinds of the clearance matrix, in the order the files list them (rows first; `Hole` is the last column of
/// every stored pair of the corpus).
pub const CLEARANCE_KINDS: [&str; 10] = [
    "Arc", "Track", "SMDPad", "THPad", "Via", "Fill", "Poly", "Region", "Text", "Hole",
];

/// Display names of [`CLEARANCE_KINDS`].
pub const CLEARANCE_KIND_NAMES: [&str; 10] = [
    "Arc", "Track", "SMD Pad", "TH Pad", "Via", "Fill", "Poly", "Region", "Text", "Hole",
];

/// The edges a Board Outline Clearance rule has a value for, per object kind, in the order of the pairs in a file
/// (UNVERIFIED where a kind has values for several edges). `SplitBarrior` is how the files spell it.
pub const EDGE_KINDS: [&str; 5] = [
    "OutlineEdge",
    "CavityEdge",
    "CutoutEdge",
    "SplitBarrior",
    "SplitContinuation",
];
/// Display names of [`EDGE_KINDS`].
pub const EDGE_KIND_NAMES: [&str; 5] = [
    "Outline Edge",
    "Cavity Edge",
    "Cutout Edge",
    "Split Barrier",
    "Split Continuation",
];

/// The stored pairs of `OBJECTCLEARANCES` in file order: `(kind a, kind b, gap)`.
pub fn clearance_cells(raw: &[(String, String)]) -> Vec<(String, String, Coord)> {
    let Some(v) = get(raw, "OBJECTCLEARANCES") else {
        return Vec::new();
    };
    v.split(';')
        .filter_map(|e| {
            let (kinds, gap) = e.trim().rsplit_once(':')?;
            let (a, b) = kinds.split_once('-')?;
            let k = |s: &str| s.trim().strip_prefix("ClearanceObj_").map(str::to_string);
            let g = crate::units::read_refeda(gap.trim().parse().ok()?)?;
            Some((k(a)?, k(b)?, g))
        })
        .collect()
}

/// The rule's clearance for objects without a stored pair: `GENERICCLEARANCE`, or `GAP` when that is missing or no
/// length.
pub fn clearance_generic(raw: &[(String, String)]) -> Coord {
    let length = |key| get(raw, key).and_then(crate::rule_record::read_length);
    length("GENERICCLEARANCE")
        .or_else(|| length("GAP"))
        .unwrap_or(0)
}

/// Says that a clearance rule holds something that is no length: the value for all kinds, where `GAP` stands in, or that
/// of a pair, which then takes the one for all kinds.
pub fn unreadable_clearance(raw: &[(String, String)]) -> Option<&'static str> {
    get(raw, "RULEKIND").filter(|k| ["Clearance", "BoardOutlineClearance"].contains(&k.trim()))?;
    let generic = get(raw, "GENERICCLEARANCE");
    let pairs = get(raw, "OBJECTCLEARANCES").unwrap_or_default();
    let stored = pairs.split(';').filter(|e| !e.trim().is_empty()).count();
    let bad = generic.is_some_and(|v| crate::rule_record::read_length(v).is_none())
        || stored != clearance_cells(raw).len();
    bad.then_some("clearance of a design rule that is no length (the rule's other value used)")
}

/// Clearance between object kinds `a` and `b`: the stored pair (either order), else the generic value.
pub fn clearance_cell(raw: &[(String, String)], a: &str, b: &str) -> Coord {
    clearance_cells(raw)
        .into_iter()
        .find(|(x, y, _)| {
            (x.eq_ignore_ascii_case(a) && y.eq_ignore_ascii_case(b))
                || (x.eq_ignore_ascii_case(b) && y.eq_ignore_ascii_case(a))
        })
        .map_or_else(|| clearance_generic(raw), |c| c.2)
}

fn write_cells(raw: &mut Vec<(String, String)>, cells: &[(String, String, Coord)]) -> bool {
    let text = cells
        .iter()
        .map(|(a, b, g)| format!("ClearanceObj_{a}-ClearanceObj_{b}:{}", to_refeda(*g)))
        .collect::<Vec<_>>()
        .join(";");
    // no pair is one blank, as RefEDA writes it (measured)
    let text = if text.is_empty() { " " } else { &text };
    crate::rule_record::set_key(raw, "OBJECTCLEARANCES", text)
}

/// Set the clearance of one pair of object kinds. A stored pair keeps its place and spelling; a value equal to the
/// generic clearance removes the pair (no file of the corpus stores a pair that equals it). A new pair has the kind
/// that comes first in [`CLEARANCE_KINDS`] first and goes where the files list it (Q-439, measured): row by row
/// through the upper triangle, Arc-Arc, Arc-Track … Arc-Hole, Track-Track …. Returns whether the record changed; a record without
/// the `OBJECTCLEARANCES` key is never changed.
pub fn set_clearance_cell(raw: &mut Vec<(String, String)>, a: &str, b: &str, gap: Coord) -> bool {
    if get(raw, "OBJECTCLEARANCES").is_none() {
        return false;
    }
    let generic = clearance_generic(raw);
    let mut cells = clearance_cells(raw);
    let at = cells.iter().position(|(x, y, _)| {
        (x.eq_ignore_ascii_case(a) && y.eq_ignore_ascii_case(b))
            || (x.eq_ignore_ascii_case(b) && y.eq_ignore_ascii_case(a))
    });
    match at {
        Some(i) if gap == generic => {
            cells.remove(i);
        }
        Some(i) => cells[i].2 = gap,
        None if gap == generic => return false,
        None => {
            let ix = |k: &str| {
                (CLEARANCE_KINDS.iter().chain(&EDGE_KINDS))
                    .position(|c| c.eq_ignore_ascii_case(k))
                    .unwrap_or(usize::MAX)
            };
            let (x, y) = if ix(a) <= ix(b) { (a, b) } else { (b, a) };
            let place = |x: &str, y: &str| (ix(x).min(ix(y)), ix(x).max(ix(y)));
            let new = place(x, y);
            let at = cells
                .iter()
                .position(|(p, q, _)| place(p, q) > new)
                .unwrap_or(cells.len());
            cells.insert(at, (x.to_string(), y.to_string(), gap));
        }
    }
    write_cells(raw, &cells)
}

/// Drop every stored pair: all object kinds use the generic clearance. A record without the key is not changed.
pub fn clear_clearance_cells(raw: &mut Vec<(String, String)>) -> bool {
    !clearance_cells(raw).is_empty() && write_cells(raw, &[])
}

/// Set the rule's minimum clearance: `GAP` and (when the record has it) `GENERICCLEARANCE`, each in its own stored
/// form. Stored pairs keep their values; one that now equals the new value is dropped (see [`set_clearance_cell`]).
pub fn set_clearance_generic(raw: &mut Vec<(String, String)>, gap: Coord) -> bool {
    let mut changed = false;
    for key in ["GAP", "GENERICCLEARANCE"] {
        if let Some(old) = get(raw, key).map(str::to_string) {
            changed |= crate::rule_record::set_key(raw, key, &length_like(&old, gap));
        }
    }
    if get(raw, "OBJECTCLEARANCES").is_some() {
        let cells = clearance_cells(raw);
        let kept: Vec<_> = cells.iter().filter(|c| c.2 != gap).cloned().collect();
        if kept.len() != cells.len() {
            changed |= write_cells(raw, &kept);
        }
    }
    changed
}

// ---- Component Clearance: vertical clearance mode and the key-only check boxes (RefEDA measured, Q-135) -----

/// `VERTICALGAP` of Vertical Clearance Mode "Infinite": RefEDA has no mode key and writes this value.
pub const VERTICAL_INFINITE: &str = "100000mil";
/// `VERTICALGAP` the rule's factory default holds (Specified, 10 mil); taken when Infinite is switched to Specified.
pub const VERTICAL_DEFAULT: &str = "10mil";

/// Vertical Clearance Mode of a Component Clearance record: `VERTICALGAP` ≥ 100000 mil reads as Infinite (only
/// 100000mil was seen; the exact threshold is UNVERIFIED). False when the key is absent.
pub fn vertical_infinite(raw: &[(String, String)]) -> bool {
    get(raw, "VERTICALGAP").is_some_and(|v| parse_length(v) >= crate::units::mil(100_000.0))
}

/// Switch Vertical Clearance Mode: Infinite writes [`VERTICAL_INFINITE`]; Specified writes [`VERTICAL_DEFAULT`] when the
/// record was Infinite and keeps a specified value. Only a record that holds `VERTICALGAP` is changed.
pub fn set_vertical_infinite(raw: &mut Vec<(String, String)>, infinite: bool) -> bool {
    if get(raw, "VERTICALGAP").is_none() || vertical_infinite(raw) == infinite {
        return false;
    }
    let v = if infinite {
        VERTICAL_INFINITE
    } else {
        VERTICAL_DEFAULT
    };
    crate::rule_record::set_key(raw, "VERTICALGAP", v)
}

/// A [`FieldKind::Flag`] box: ticked writes `KEY=TRUE`, unticked removes the key (any spelling of it).
pub fn set_flag(raw: &mut Vec<(String, String)>, key: &str, on: bool) -> bool {
    if on {
        return crate::rule_record::set_key(raw, key, "TRUE");
    }
    let n = raw.len();
    raw.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    raw.len() != n
}

/// The state of a [`FieldKind::Flag`] box: the key is present with `TRUE`.
pub fn flag(raw: &[(String, String)], key: &str) -> bool {
    get(raw, key).is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule_types::RULE_TYPES;
    use crate::units::mil;

    fn rec(s: &str) -> Vec<(String, String)> {
        s.split('|')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn length_keeps_the_stored_form() {
        assert_eq!(length_like("10mil", mil(12.5)), "12.5mil");
        assert_eq!(length_like("0", mil(1.0)), "10000");
        assert_eq!(length_like("250000", mil(2.5)), "25000");
        assert_eq!(length_like("0.2mm", crate::units::mm(0.25)), "0.25mm");
        assert_eq!(length_like("", mil(3.0)), "3mil");
        assert_eq!(float_like("50.0", 80.0), "80.0");
        assert_eq!(float_like("50", 80.0), "80");
        assert_eq!(float_like("50", 12.5), "12.5");
        assert_eq!(float_like("3.300", 5.0), "5.000");
    }

    #[test]
    fn only_verified_types_have_fields_and_keys_are_unique() {
        for t in RULE_TYPES {
            let fl = fields(&t.ty);
            if t.kind.is_none() {
                assert!(fl.is_empty(), "{:?} has no file sample", t.ty);
            }
            let mut keys: Vec<_> = fl.iter().map(|f| f.key).collect();
            keys.sort_unstable();
            let n = keys.len();
            keys.dedup();
            assert_eq!(keys.len(), n, "{:?}", t.ty);
            for r in ranges(&t.ty) {
                for k in [Some(r.min), r.pref, Some(r.max)].into_iter().flatten() {
                    assert!(fl.iter().any(|f| f.key == k), "{:?} {k}", t.ty);
                }
            }
        }
    }

    #[test]
    fn value_issues_name_the_group() {
        let w = rec("RULEKIND=Width|MAXLIMIT=10mil|MINLIMIT=5mil|PREFEREDWIDTH=8mil");
        assert!(value_issues(&RuleType::Width, &w).is_empty());
        let w = rec("RULEKIND=Width|MAXLIMIT=4mil|MINLIMIT=5mil|PREFEREDWIDTH=8mil");
        assert_eq!(
            value_issues(&RuleType::Width, &w),
            ["Min Width is above Max Width"]
        );
        let w = rec("RULEKIND=Width|MAXLIMIT=10mil|MINLIMIT=5mil|PREFEREDWIDTH=12mil|TOPLAYER_MINWIDTH=9mil|TOPLAYER_MAXWIDTH=8mil|TOPLAYER_PREFWIDTH=8mil");
        assert_eq!(
            value_issues(&RuleType::Width, &w),
            [
                "Preferred Width is outside Min … Max",
                "Min Width (TOPLAYER) is above Max Width (TOPLAYER)"
            ]
        );
        let h = rec("RULEKIND=HoleSize|ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=1mil|MAXPERCENT=20|MINPERCENT=80");
        assert_eq!(
            value_issues(&RuleType::HoleSize, &h),
            ["Min Percent is above Max Percent"]
        );
    }

    #[test]
    fn clearance_pairs_keep_place_and_drop_when_generic() {
        let mut r = rec("RULEKIND=Clearance|GAP=6mil|GENERICCLEARANCE=6mil|OBJECTCLEARANCES=ClearanceObj_Arc-ClearanceObj_Hole:100000;ClearanceObj_Track-ClearanceObj_Hole:100000");
        assert_eq!(clearance_generic(&r), mil(6.0));
        assert_eq!(clearance_cell(&r, "Hole", "Track"), mil(10.0));
        assert_eq!(clearance_cell(&r, "Track", "Via"), mil(6.0));
        // an existing pair keeps its place
        assert!(set_clearance_cell(&mut r, "Hole", "Arc", mil(12.0)));
        // a new pair goes to its place in the matrix (Q-439), earlier kind first
        assert!(set_clearance_cell(&mut r, "Via", "Track", mil(8.0)));
        assert_eq!(
            get(&r, "OBJECTCLEARANCES").unwrap(),
            "ClearanceObj_Arc-ClearanceObj_Hole:120000;ClearanceObj_Track-ClearanceObj_Via:80000;ClearanceObj_Track-ClearanceObj_Hole:100000"
        );
        // back to the generic value: the pair is gone; the same again changes nothing
        assert!(set_clearance_cell(&mut r, "Track", "Via", mil(6.0)));
        assert!(!set_clearance_cell(&mut r, "Track", "Via", mil(6.0)));
        assert_eq!(clearance_cells(&r).len(), 2);
        // a new minimum clearance: both keys, and the pair that now equals it is dropped
        assert!(set_clearance_generic(&mut r, mil(10.0)));
        assert_eq!(get(&r, "GAP"), Some("10mil"));
        assert_eq!(get(&r, "GENERICCLEARANCE"), Some("10mil"));
        assert_eq!(
            get(&r, "OBJECTCLEARANCES").unwrap(),
            "ClearanceObj_Arc-ClearanceObj_Hole:120000"
        );
        assert!(clear_clearance_cells(&mut r) && !clear_clearance_cells(&mut r));
        assert_eq!(get(&r, "OBJECTCLEARANCES"), Some(" "));
        assert_eq!(clearance_cell(&r, "Arc", "Hole"), mil(10.0));
        // a record without the key is never given one
        let mut b = rec("RULEKIND=Clearance|GAP=6mil");
        assert!(!clear_clearance_cells(&mut b));
        assert!(!set_clearance_cell(&mut b, "Track", "Via", mil(8.0)));
        assert!(set_clearance_generic(&mut b, mil(7.0)));
        assert_eq!(b.len(), 2);
    }

    /// Q-439 (measured): the pairs are listed row by row through the upper triangle of the matrix, whatever the order
    /// they were typed in; a file that lists its pairs in another order keeps it.
    #[test]
    fn new_clearance_pairs_are_listed_row_by_row() {
        const EMPTY: &str =
            "RULEKIND=Clearance|GAP=10mil|GENERICCLEARANCE=10mil|OBJECTCLEARANCES= ";
        let names = |r: &[(String, String)]| {
            clearance_cells(r)
                .iter()
                .map(|(a, b, _)| format!("{a}-{b}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut r = rec(EMPTY);
        for (a, b) in [
            ("Poly", "THPad"),
            ("Via", "SMDPad"),
            ("Track", "Track"),
            ("Hole", "Arc"),
            ("Via", "Track"),
            ("Track", "Arc"),
            ("Arc", "Arc"),
        ] {
            assert!(set_clearance_cell(&mut r, a, b, mil(11.0)));
        }
        assert_eq!(
            names(&r),
            "Arc-Arc Arc-Track Arc-Hole Track-Track Track-Via SMDPad-Via THPad-Poly"
        );
        assert!(get(&r, "OBJECTCLEARANCES").unwrap().starts_with(
            "ClearanceObj_Arc-ClearanceObj_Arc:110000;ClearanceObj_Arc-ClearanceObj_Track:110000;"
        ));
        // all 55 pairs, typed column by column from the end
        let mut all = rec(EMPTY);
        let mut want = Vec::new();
        for (i, a) in CLEARANCE_KINDS.iter().enumerate() {
            for b in &CLEARANCE_KINDS[i..] {
                want.push(format!("{a}-{b}"));
            }
        }
        for b in (0..10).rev() {
            for a in &CLEARANCE_KINDS[..=b] {
                assert!(set_clearance_cell(
                    &mut all,
                    a,
                    CLEARANCE_KINDS[b],
                    mil(12.0)
                ));
            }
        }
        assert_eq!(names(&all), want.join(" "));
        // pairs of the file stay where they are when a value changes
        let mut odd = rec("RULEKIND=Clearance|GAP=10mil|GENERICCLEARANCE=10mil|OBJECTCLEARANCES=ClearanceObj_Via-ClearanceObj_Hole:80000;ClearanceObj_Track-ClearanceObj_Arc:80000");
        assert!(set_clearance_cell(&mut odd, "Arc", "Track", mil(9.0)));
        assert_eq!(names(&odd), "Via-Hole Track-Arc");
    }

    #[test]
    fn other_keys_are_what_no_field_names() {
        let r = rec("SELECTION=FALSE|RULEKIND=PolygonConnect|NAME=P|THPAD.CONNECTSTYLE=Relief|THPAD.FUTURE=1|VIA.AIRGAPWIDTH=10mil|EXTRA=x");
        let o: Vec<&str> = other_keys(&RuleType::PolygonConnect, &r)
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(o, ["THPAD.FUTURE", "EXTRA"]);
        let w = rec("RULEKIND=Width|MINLIMIT=1mil|MIDLAYER3_MINWIDTH=1mil|ODD_THING=2");
        let o: Vec<&str> = other_keys(&RuleType::Width, &w)
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(o, ["ODD_THING"]);
        assert_eq!(layer_of_prefix("TOPLAYER", 2), Some(0));
        assert_eq!(layer_of_prefix("BOTTOMLAYER", 4), Some(3));
        assert_eq!(layer_of_prefix("MIDLAYER1", 4), Some(1));
        assert_eq!(layer_of_prefix("MIDLAYER3", 4), None);
        assert_eq!(layer_of_prefix("MIDLAYER1", 2), None);
    }

    #[test]
    fn component_clearance_vertical_mode_and_flags_follow_the_measured_keys() {
        // RefEDA Q-135 (reports/refeda-session Item 6f): Infinite = VERTICALGAP=100000mil, boxes = key only when ticked
        let mut r = rec("GAP=10mil|COLLISIONCHECKMODE=3|VERTICALGAP=10mil|SHOWDISTANCES=FALSE");
        assert!(!vertical_infinite(&r));
        assert!(set_vertical_infinite(&mut r, true));
        assert_eq!(get(&r, "VERTICALGAP"), Some("100000mil"));
        assert!(vertical_infinite(&r));
        assert!(!set_vertical_infinite(&mut r, true));
        assert!(set_flag(&mut r, "DONOTCHECKWITHOUT3DBODY", true));
        assert!(set_flag(&mut r, "CHECKCOMPONENTBOUNDARY", true));
        assert!(flag(&r, "DONOTCHECKWITHOUT3DBODY") && flag(&r, "CHECKCOMPONENTBOUNDARY"));
        assert_eq!(get(&r, "COLLISIONCHECKMODE"), Some("3"));
        assert!(set_flag(&mut r, "DONOTCHECKWITHOUT3DBODY", false));
        assert!(!set_flag(&mut r, "DONOTCHECKWITHOUT3DBODY", false));
        assert_eq!(get(&r, "DONOTCHECKWITHOUT3DBODY"), None);
        assert!(set_vertical_infinite(&mut r, false));
        assert_eq!(get(&r, "VERTICALGAP"), Some("10mil"));
        // a specified value is kept when Specified is picked again
        crate::rule_record::set_key(&mut r, "VERTICALGAP", "12mil");
        assert!(!set_vertical_infinite(&mut r, false));
        assert_eq!(get(&r, "VERTICALGAP"), Some("12mil"));
        // a record without the key is never given one
        let mut none = rec("GAP=10mil");
        assert!(!set_vertical_infinite(&mut none, true));
        assert_eq!(none.len(), 1);
    }
}
