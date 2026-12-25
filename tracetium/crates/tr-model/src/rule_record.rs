//! Rule records of the reference file format (`Rules6`: ordered `KEY=VALUE` pairs) → the typed rule view, and the
//! value texts the setters write back (since 0.23.0, Q-041 phase 2). Key names and value forms are the ones measured
//! on the local corpus (40 rule kinds, 286 records); a kind without a corpus sample stays [`RuleKind::Other`].

use crate::layer::{Layer, Side, Stackup};
use crate::pcb::ConnectStyle;
use crate::rules::{NetScope, Range3, RuleKind, Scope};
use crate::units::{mil, mm, read_refeda, to_refeda, Coord, MAX_REFEDA};

/// Length text of a record: `12.5mil`, `0.2mm`, or a bare number in 1/10000 mil. Unreadable text and a
/// length no file can hold ([`MAX_REFEDA`]) = 0.
pub fn parse_length(s: &str) -> Coord {
    read_length(s).unwrap_or(0)
}

/// [`parse_length`]; `None` = unreadable text or a length no file can hold.
pub fn read_length(s: &str) -> Option<Coord> {
    let t = s.trim();
    let number = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let c = if let Some(v) = t.strip_suffix("mil") {
        mil(number(v)?)
    } else if let Some(v) = t.strip_suffix("mm") {
        mm(number(v)?)
    } else {
        read_refeda(t.parse().ok()?)?
    };
    // `unsigned_abs`: a number far too large ends at the limits of 64 bits
    (c.unsigned_abs() <= MAX_REFEDA as u64).then_some(c)
}

/// Length as the records write it: mils with up to four decimals, trailing zeros dropped (`5.9055mil`, `10mil`).
pub fn length_text(c: Coord) -> String {
    let u = to_refeda(c); // 1e-4 mil
    let a = u.unsigned_abs();
    let (i, f) = (a / 10_000, a % 10_000);
    let mut s = if f == 0 {
        format!("{i}")
    } else {
        format!("{i}.{}", format!("{f:04}").trim_end_matches('0'))
    };
    if u < 0 {
        s.insert(0, '-');
    }
    s.push_str("mil");
    s
}

/// `TRUE` / `FALSE` as the records write booleans.
pub fn bool_text(v: bool) -> &'static str {
    if v {
        "TRUE"
    } else {
        "FALSE"
    }
}

/// Simple scope forms → model scopes; everything else stays a raw query (evaluated by [`crate::query`]).
pub fn parse_scope(q: &str, stack: &Stackup) -> Scope {
    let q = q.trim();
    if q.eq_ignore_ascii_case("All") {
        return Scope::All;
    }
    let arg = |f: &str| -> Option<String> {
        let rest = q.strip_prefix(f)?.strip_prefix("('")?.strip_suffix("')")?;
        (!rest.contains('\'')).then(|| rest.to_string())
    };
    if let Some(n) = arg("InNet") {
        return Scope::Net(n);
    }
    if let Some(n) = arg("InNetClass") {
        return Scope::NetClass(n);
    }
    if let Some(n) = arg("InDifferentialPair") {
        return Scope::DiffPair(n);
    }
    if let Some(n) = arg("InDifferentialPairClass") {
        return Scope::DiffPairClass(n);
    }
    if let Some(n) = arg("InComponent") {
        return Scope::Component(n);
    }
    if let Some(n) = arg("OnLayer") {
        let n_copper = stack.copper_count();
        let all = (0..n_copper).map(Layer::Copper).chain([
            Layer::Overlay(Side::Top),
            Layer::Overlay(Side::Bottom),
            Layer::SolderMask(Side::Top),
            Layer::SolderMask(Side::Bottom),
            Layer::Paste(Side::Top),
            Layer::Paste(Side::Bottom),
            Layer::KeepOut,
            Layer::MultiLayer,
        ]);
        for l in all {
            if stack.layer_name(l).eq_ignore_ascii_case(&n)
                || l.default_name(n_copper).eq_ignore_ascii_case(&n)
            {
                return Scope::Layer(l);
            }
        }
    }
    Scope::Query(q.to_string())
}

/// Read access to one record.
#[derive(Clone, Copy)]
pub struct Rec<'a>(pub &'a [(String, String)]);

impl<'a> Rec<'a> {
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
    fn len(&self, key: &str) -> Coord {
        parse_length(self.get(key).unwrap_or("0"))
    }
    fn flag(&self, key: &str) -> bool {
        self.get(key)
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
    }
    fn text(&self, key: &str) -> String {
        self.get(key).unwrap_or("").to_string()
    }
    fn num<T: std::str::FromStr + Default>(&self, key: &str) -> T {
        self.get(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or_default()
    }
    /// A number > 0 and at most `max`; `None` = the key is missing, unreadable or out of that range.
    fn limit(&self, key: &str, max: f64) -> Option<f64> {
        let v: f64 = self.get(key)?.trim().parse().ok()?;
        (v > 0.0 && v <= max).then_some(v)
    }
    fn r3(&self, min: &str, pref: &str, max: &str) -> Range3 {
        Range3 {
            min: self.len(min),
            preferred: self.len(pref),
            max: self.len(max),
        }
    }
}

/// Everything the model derives from one rule record.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleView {
    pub name: String,
    pub enabled: bool,
    pub priority: u32,
    pub scope1: Scope,
    pub scope2: Scope,
    pub comment: String,
    pub unique_id: String,
    pub net_scope: NetScope,
    pub kind: RuleKind,
    /// SolderMaskExpansion only: tenting (top, bottom) – ISTENTINGTOP; ISTENTINGBOTTOM when present, else the top
    /// value (a rule with only ISTENTINGTOP=TRUE tents both sides, =FALSE neither – reference observation).
    pub tenting: Option<(bool, bool)>,
    /// Extra view kinds generated next to `kind` (see [`crate::Rule::derived_from`]).
    pub extras: Vec<RuleKind>,
}

/// The value of a connect rule for one object kind. `<prefix>.<key>` (the per-kind form of the corpus rules) wins; a
/// rule written in the reference's simple form carries the keys WITHOUT a prefix (its own default PolygonConnect rule
/// on a fresh board) – then every kind uses those.
fn per_kind<'a>(p: Rec<'a>, prefix: &str, key: &str) -> Option<&'a str> {
    p.get(&format!("{prefix}.{key}")).or_else(|| p.get(key))
}

/// Connect style of one object kind (see [`per_kind`]).
fn connect(p: Rec, prefix: &str, style_key: &str, gap_key: &str) -> ConnectStyle {
    let get = |k: &str| per_kind(p, prefix, k);
    let len = |k: &str| parse_length(get(k).unwrap_or("0"));
    match get(style_key)
        .unwrap_or("Relief")
        .to_ascii_lowercase()
        .as_str()
    {
        "direct" => ConnectStyle::Direct,
        "noconnect" | "no connect" => ConnectStyle::NoConnect,
        _ => ConnectStyle::Relief {
            conductor_width: len("RELIEFCONDUCTORWIDTH"),
            entries: get("RELIEFENTRIES")
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(4)
                .clamp(0, 255) as u8,
            air_gap: len(gap_key),
        },
    }
}

/// `OBJECTCLEARANCES=ClearanceObj_<A>-ClearanceObj_<B>:<gap 1/10000 mil>;…` → pairs. A gap that no file can hold (a
/// damaged value) gives no pair, so the general clearance of the rule holds for it.
fn clearance_objects(p: Rec) -> Option<RuleKind> {
    let pairs = crate::rule_fields::clearance_cells(p.0);
    (!pairs.is_empty()).then_some(RuleKind::ClearanceObjects { pairs })
}

/// Layer prefixes of per-layer keys `<LAYER>_<suffix>` in record order (each once).
fn layer_prefixes(p: Rec, suffixes: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (k, _) in p.0 {
        let Some((layer, suffix)) = k.rsplit_once('_') else {
            continue;
        };
        if suffixes.iter().any(|s| s.eq_ignore_ascii_case(suffix))
            && !layer.is_empty()
            && !out.iter().any(|l| l.eq_ignore_ascii_case(layer))
        {
            out.push(layer.to_string());
        }
    }
    out
}

fn testpoint_style(p: Rec, assembly: bool) -> RuleKind {
    RuleKind::TestpointStyle {
        assembly,
        size: p.r3("MINSIZE", "PREFEREDSIZE", "MAXSIZE"),
        hole: p.r3("MINHOLESIZE", "PREFEREDHOLESIZE", "MAXHOLESIZE"),
        grid: p.len("TESTPOINTGRID"),
        use_grid: p.flag("USEGRID"),
        grid_tolerance: p.len("GRIDTOLERANCE"),
        allow_top: p.flag("ALLOWSIDETOP"),
        allow_bottom: p.flag("ALLOWSIDEBOTTOM"),
        under_component: p.flag("TESTPOINTUNDERCOMPONENT"),
    }
}

/// Keys every rule record carries (rule head + primitive head) – not parameters of a kind.
pub const COMMON_KEYS: [&str; 18] = [
    "SELECTION",
    "LAYER",
    "LOCKED",
    "POLYGONOUTLINE",
    "USERROUTED",
    "KEEPOUT",
    "UNIONINDEX",
    "RULEKIND",
    "NETSCOPE",
    "LAYERKIND",
    "SCOPE1EXPRESSION",
    "SCOPE2EXPRESSION",
    "NAME",
    "ENABLED",
    "PRIORITY",
    "COMMENT",
    "UNIQUEID",
    "DEFINEDBYLOGICALDOCUMENT",
];

/// Typed kind of a record. `layer_keys` = the board's table of routing-layer keys (`TOP LAYER_V5` …) → copper index
/// (see [`crate::Board::rule_layer_keys`]); without it a RoutingLayers rule reads as "all layers".
pub fn kind_of(raw: &[(String, String)], layer_keys: &[(String, u8)]) -> RuleKind {
    let p = Rec(raw);
    match p.get("RULEKIND").unwrap_or("") {
        // GAP has no effect in RefEDA either (measured), it writes the same value into both when it saves
        "Clearance" => RuleKind::Clearance {
            gap: crate::rule_fields::clearance_generic(raw),
        },
        "Width" => RuleKind::Width {
            width: p.r3("MINLIMIT", "PREFEREDWIDTH", "MAXLIMIT"),
        },
        "RoutingVias" => RuleKind::ViaStyle {
            diameter: p.r3("MINWIDTH", "WIDTH", "MAXWIDTH"),
            hole: p.r3("MINHOLEWIDTH", "HOLEWIDTH", "MAXHOLEWIDTH"),
        },
        "DiffPairsRouting" => RuleKind::DiffPair {
            width: p.r3(
                "TOPLAYER_MINWIDTH",
                "TOPLAYER_PREFWIDTH",
                "TOPLAYER_MAXWIDTH",
            ),
            gap: p.r3("MINLIMIT", "MOSTFREQGAP", "MAXLIMIT"),
            max_uncoupled: p.len("MAXUNCOUPLEDLENGTH"),
        },
        "RoutingLayers" => {
            // allowed = every known copper layer whose key is TRUE; all allowed (or no table) = empty = all
            let known: Vec<(u8, bool)> = layer_keys
                .iter()
                .filter_map(|(k, i)| {
                    p.get(k)
                        .map(|v| (*i, v.trim().eq_ignore_ascii_case("TRUE")))
                })
                .collect();
            let mut layers: Vec<u8> = if known.iter().all(|(_, on)| *on) {
                Vec::new()
            } else {
                known
                    .iter()
                    .filter(|(_, on)| *on)
                    .map(|(i, _)| *i)
                    .collect()
            };
            layers.sort_unstable();
            RuleKind::RoutingLayers { layers }
        }
        "PolygonConnect" => RuleKind::PolygonConnect {
            style: connect(p, "THPAD", "CONNECTSTYLE", "AIRGAPWIDTH"),
        },
        "PlaneConnect" => RuleKind::PlaneConnect {
            style: connect(p, "PAD", "PLANECONNECTSTYLE", "RELIEFAIRGAP"),
        },
        "PlaneClearance" => RuleKind::PlaneClearance {
            gap: p.len("CLEARANCE"),
        },
        "SolderMaskExpansion" => RuleKind::SolderMaskExpansion {
            expansion: p.len("EXPANSION"),
        },
        "PasteMaskExpansion" => RuleKind::PasteMaskExpansion {
            expansion: p.len("EXPANSION"),
        },
        "HoleSize" => {
            // ABSOLUTEVALUES absent = absolute (the only form the corpus has is TRUE)
            if p.get("ABSOLUTEVALUES")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("FALSE"))
            {
                RuleKind::HoleSizePercent {
                    min: p.num("MINPERCENT"),
                    max: p.num("MAXPERCENT"),
                }
            } else {
                RuleKind::HoleSize {
                    min: p.len("MINLIMIT"),
                    max: p.len("MAXLIMIT"),
                }
            }
        }
        "HoleToHoleClearance" => RuleKind::HoleToHoleClearance { gap: p.len("GAP") },
        "MinimumAnnularRing" => RuleKind::MinAnnularRing {
            ring: p.len("MINIMUMRING"),
        },
        // GAP has no effect in RefEDA; the values per object kind stay in the record ([`crate::edge_clearance`])
        "BoardOutlineClearance" => RuleKind::BoardOutlineClearance {
            gap: crate::rule_fields::clearance_generic(raw),
        },
        "SilkToSolderMaskClearance" => RuleKind::SilkToSolderMask {
            gap: p.len("MINSILKSCREENTOMASKGAP"),
        },
        "ShortCircuit" => RuleKind::ShortCircuit {
            allowed: p.flag("ALLOWED"),
        },
        "UnRoutedNet" => RuleKind::UnRoutedNet {
            check_bad_connections: p.flag("CHECKBADCONNECTIONS"),
        },
        "UnConnectedPin" => RuleKind::UnConnectedPin,
        "UnpouredPolygon" => RuleKind::ModifiedPolygon,
        "ViasUnderSMD" => RuleKind::ViasUnderSmd {
            allowed: p.flag("ALLOWED"),
        },
        // measured in RefEDA (N-046, rules_zoo.PcbDoc: DEF_3 MINLIMIT / MAXLIMIT, ML_TOL_123 TOLERANCE=123mil)
        "Length" => RuleKind::Length {
            min: p.len("MINLIMIT"),
            max: p.len("MAXLIMIT"),
        },
        "MatchedLengths" => RuleKind::MatchedLengths {
            tolerance: p.len("TOLERANCE"),
        },
        "NetAntennae" => RuleKind::NetAntennae {
            tolerance: p.len("NETANTENNAETOLERANCE"),
        },
        "SilkToSilkClearance" => RuleKind::SilkToSilk {
            gap: p.len("SILKTOSILKCLEARANCE"),
        },
        "SilkToBoardRegionClearance" => RuleKind::SilkToBoardRegion,
        "MinimumSolderMaskSliver" => RuleKind::MinSolderMaskSliver {
            width: p.len("MINSOLDERMASKWIDTH"),
        },
        "ComponentClearance" => RuleKind::ComponentClearance {
            gap: p.len("GAP"),
            vertical_gap: p.len("VERTICALGAP"),
            mode: p.num("COLLISIONCHECKMODE"),
            show_distances: p.flag("SHOWDISTANCES"),
        },
        "Height" => RuleKind::Height {
            height: p.r3("MINHEIGHT", "PREFHEIGHT", "MAXHEIGHT"),
        },
        "LayerPairs" => RuleKind::LayerPairs {
            enforce: p.flag("ENFORCE"),
        },
        "SMDToCorner" => RuleKind::SmdToCorner {
            distance: p.len("DISTANCE"),
        },
        "SMDToPlane" => RuleKind::SmdToPlane {
            distance: p.len("DISTANCE"),
        },
        "SMDEntry" => RuleKind::SmdEntry {
            any_angle: p.flag("ANYANGLE"),
            corner: p.flag("CORNER"),
            side: p.flag("SIDE"),
        },
        "RoutingCorners" => RuleKind::RoutingCorners {
            style: p.text("CORNERSTYLE"),
            min_setback: p.len("MINSETBACK"),
            max_setback: p.len("MAXSETBACK"),
        },
        "RoutingPriority" => RuleKind::RoutingPriority {
            priority: p.num("ROUTINGPRIORITY"),
        },
        "RoutingTopology" => RuleKind::RoutingTopology {
            topology: p.text("TOPOLOGY"),
        },
        "FanoutControl" => RuleKind::FanoutControl {
            style: p.text("FANOUTSTYLE"),
            direction: p.text("FANOUTDIRECTION"),
            bga_direction: p.text("BGADIR"),
            via_mode: p.text("BGAVIAMODE"),
            via_grid: p.len("VIAGRID"),
        },
        "Creepage" => RuleKind::Creepage {
            distance: p.len("CHECKDISTANCE"),
        },
        "SupplyNets" => RuleKind::SupplyNets {
            voltage: p.num("VOLTAGE"),
        },
        "FabricationTestpoint" => testpoint_style(p, false),
        "AssemblyTestpoint" => testpoint_style(p, true),
        k @ ("FabricationTestPointUsage" | "AssemblyTestPointUsage") => RuleKind::TestpointUsage {
            assembly: k.starts_with("Assembly"),
            valid: p.get("VALID").and_then(|v| v.trim().parse().ok()),
            allow_multiple: p.flag("ALLOWMULTIPLE"),
        },
        // keys measured in RefEDA (rules_zoo.PcbDoc DEF_21 / DEF_47, Q-299); a record whose limit cannot be read stays
        // `Other` (kept, never checked against a made-up limit)
        "AcuteAngle" if p.limit("MINIMUM", 180.0).is_some() => RuleKind::AcuteAngle {
            min_angle_deg: p.limit("MINIMUM", 180.0).unwrap_or_default(),
            tracks_only: p.flag("CHECKTRACKSONLY"),
        },
        "SMDNeckDown" if p.limit("PERCENT", f64::MAX).is_some() => RuleKind::SmdNeckDown {
            percent: p.limit("PERCENT", f64::MAX).unwrap_or_default(),
        },
        other => RuleKind::Other {
            kind: other.to_string(),
            params: raw
                .iter()
                .filter(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "RULEKIND"
                            | "NAME"
                            | "ENABLED"
                            | "PRIORITY"
                            | "SCOPE1EXPRESSION"
                            | "SCOPE2EXPRESSION"
                    )
                })
                .cloned()
                .collect(),
        },
    }
}

fn is_true(v: &str) -> bool {
    v.trim().eq_ignore_ascii_case("TRUE")
}

/// Options of a polygon connect rule the pour does not follow, as texts for the Messages line of the file. Min
/// Distance belongs to Conductors Auto; what it does to a fixed number of conductors is not measured.
pub fn ignored_connect_options(raw: &[(String, String)]) -> Vec<&'static str> {
    let p = Rec(raw);
    if p.get("RULEKIND") != Some("PolygonConnect") || p.get("ENABLED").is_some_and(|v| !is_true(v))
    {
        return Vec::new();
    }
    let on = |prefix: &str, key: &str| per_kind(p, prefix, key).is_some_and(is_true);
    let ignored = ["THPAD", "SMDPAD", "VIA"]
        .iter()
        .any(|k| on(k, "ENABLEMINDISTANCE") && !on(k, "CONDUCTORBYPADEDGE"));
    let text = "polygon connect rule: Min Distance without Conductors Auto is not followed";
    ignored.then_some(text).into_iter().collect()
}

/// The extra view kinds of a record (see [`crate::Rule::derived_from`]).
pub fn extras_of(raw: &[(String, String)]) -> Vec<RuleKind> {
    let p = Rec(raw);
    let mut out = Vec::new();
    match p.get("RULEKIND").unwrap_or("") {
        "PolygonConnect" => {
            let angle = |prefix: &str| {
                per_kind(p, prefix, "POLYGONRELIEFANGLE")
                    .and_then(|v| v.split_whitespace().next()?.parse().ok())
                    .filter(|a: &f64| a.is_finite())
                    .unwrap_or(90.0)
            };
            let on = |prefix: &str, key: &str| per_kind(p, prefix, key).is_some_and(is_true);
            let auto = |prefix: &str| {
                on(prefix, "CONDUCTORBYPADEDGE").then(|| {
                    if on(prefix, "ENABLEMINDISTANCE") {
                        per_kind(p, prefix, "MINDISTANCE").map_or(0, |v| parse_length(v).max(0))
                    } else {
                        0
                    }
                })
            };
            out.push(RuleKind::PolygonConnectFull {
                th_pad: connect(p, "THPAD", "CONNECTSTYLE", "AIRGAPWIDTH"),
                smd_pad: connect(p, "SMDPAD", "CONNECTSTYLE", "AIRGAPWIDTH"),
                via: connect(p, "VIA", "CONNECTSTYLE", "AIRGAPWIDTH"),
                th_pad_angle: angle("THPAD"),
                smd_pad_angle: angle("SMDPAD"),
                via_angle: angle("VIA"),
                th_pad_auto: auto("THPAD"),
                smd_pad_auto: auto("SMDPAD"),
                via_auto: auto("VIA"),
            });
        }
        "PlaneConnect" => {
            // no angle key exists in the corpus files → `None` unless a `PAD.RELIEFANGLE` key appears (UNVERIFIED)
            let exp = |prefix: &str| {
                per_kind(p, prefix, "RELIEFEXPANSION").map_or(mil(20.0), parse_length)
            };
            out.push(RuleKind::PlaneConnectFull {
                pad: connect(p, "PAD", "PLANECONNECTSTYLE", "RELIEFAIRGAP"),
                via: connect(p, "VIA", "PLANECONNECTSTYLE", "RELIEFAIRGAP"),
                pad_expansion: exp("PAD"),
                via_expansion: exp("VIA"),
                relief_angle: p
                    .get("PAD.RELIEFANGLE")
                    .and_then(|v| v.split_whitespace().next()?.parse().ok()),
            });
        }
        "Clearance" => out.extend(clearance_objects(p)),
        "Width" => {
            let layers: Vec<(String, Range3)> =
                layer_prefixes(p, &["MINWIDTH", "PREFWIDTH", "MAXWIDTH"])
                    .into_iter()
                    .map(|l| {
                        let k = |s: &str| format!("{l}_{s}");
                        let r = p.r3(&k("MINWIDTH"), &k("PREFWIDTH"), &k("MAXWIDTH"));
                        (l, r)
                    })
                    .collect();
            if !layers.is_empty() {
                out.push(RuleKind::WidthLayers { layers });
            }
        }
        "DiffPairsRouting" => {
            let layers: Vec<(String, Range3, Range3)> = layer_prefixes(
                p,
                &[
                    "MINWIDTH",
                    "PREFWIDTH",
                    "MAXWIDTH",
                    "MINGAP",
                    "PREFGAP",
                    "MAXGAP",
                ],
            )
            .into_iter()
            .map(|l| {
                let k = |s: &str| format!("{l}_{s}");
                let w = p.r3(&k("MINWIDTH"), &k("PREFWIDTH"), &k("MAXWIDTH"));
                let g = p.r3(&k("MINGAP"), &k("PREFGAP"), &k("MAXGAP"));
                (l, w, g)
            })
            .collect();
            if !layers.is_empty() {
                out.push(RuleKind::DiffPairLayers { layers });
            }
        }
        _ => {}
    }
    out
}

/// The whole typed view of a record.
pub fn view(raw: &[(String, String)], stack: &Stackup, layer_keys: &[(String, u8)]) -> RuleView {
    let p = Rec(raw);
    let kind = kind_of(raw, layer_keys);
    let tenting = matches!(kind, RuleKind::SolderMaskExpansion { .. }).then(|| {
        let top = p.flag("ISTENTINGTOP");
        (
            top,
            p.get("ISTENTINGBOTTOM")
                .map_or(top, |v| v.trim().eq_ignore_ascii_case("TRUE")),
        )
    });
    RuleView {
        name: p.text("NAME"),
        enabled: !p
            .get("ENABLED")
            .is_some_and(|v| v.eq_ignore_ascii_case("FALSE")),
        priority: p
            .get("PRIORITY")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(1)
            .max(1) as u32,
        scope1: parse_scope(p.get("SCOPE1EXPRESSION").unwrap_or("All"), stack),
        scope2: parse_scope(p.get("SCOPE2EXPRESSION").unwrap_or("All"), stack),
        comment: p.text("COMMENT"),
        unique_id: p.text("UNIQUEID"),
        net_scope: p
            .get("NETSCOPE")
            .map_or(NetScope::Unspecified, NetScope::from_text),
        kind,
        tenting,
        extras: extras_of(raw),
    }
}

/// Set `key` in a record: the value is replaced in place (the key keeps its position and spelling), a new key is
/// appended. Returns whether the record changed.
pub fn set_key(raw: &mut Vec<(String, String)>, key: &str, value: &str) -> bool {
    match raw.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
        Some(e) if e.1 == value => false,
        Some(e) => {
            e.1 = value.to_string();
            true
        }
        None => {
            raw.push((key.to_string(), value.to_string()));
            true
        }
    }
}
