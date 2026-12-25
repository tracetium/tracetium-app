//! Project options of the comparator and the ECO generator (QUEUE Q-104, P-sch-pcb-0112 … 0114, -0129, -0200): what
//! the project file says about which differences are found, which change orders are made and how nets are matched.
//!
//! File facts (corpus project files – nothing else assumed):
//! * `[Difference Levels]` `Type<n>=<level>` – the Comparator tab; `[Modification Levels]` `Type<n>=<level>` – the ECO
//!   Generation tab. `<n>` = the ordinal of the difference kind / modification kind in the published SDK lists
//!   (ExtraComponent = 1, ExtraNet = 2 …; RemoveNode = 1 … AddComponent = 13 …). The files hold more keys than the
//!   2013 list has kinds (95 / 171 against 43 / 78): newer kinds are appended – UNVERIFIED that none moved.
//!   Levels: 0 = Ignore Differences, 1 = Find Differences / Generate Change Orders, 2 = Find Differences, case
//!   sensitive (third mode of the text comparisons). A missing key = 1.
//! * `[Comparison Options]` `ComparisonOptions<i>=Kind=Net|MinPercent=75|MinMatch=3|ShowMatch=0|UseName=-1|InclAllRules=0`
//!   per object kind (Net, Net Class, Component Class, Rule, Differential Pair, Structure Class). `UseName` -1 =
//!   after member matching, 0 = never; `ShowMatch` 0 = never, -1 = for unmatched objects (only 0 seen – UNVERIFIED).
//! * `[Design]` `PinSwapBy_Netlabel`, `PinSwapBy_Pin`, `PushECOToAnnotationFile` (1 in every corpus project).
//!
//! Pure: reads project text only; writing is the editor's (tr-ui `projopts`), key by key.
//!
//! Licence: MIT OR Apache-2.0.

use crate::compare::{DiffType, SheetProp};
use crate::sync::{ChangeKind, ClassKind};
use std::collections::BTreeMap;

/// Group of a comparison type in the Comparator tab.
pub const CATEGORIES: [&str; 4] = [
    "Components",
    "Nets",
    "Structure Classes",
    "Differential Pairs",
];

/// A comparison type the Comparator tab lists: (ordinal in the file, name, category index, text comparison).
pub const DIFF_TYPES: [(u32, &str, usize, bool); 15] = [
    (1, "Extra Components", 0, false),
    (13, "Different Designators", 0, true),
    (14, "Different Footprints", 0, true),
    (15, "Different Comments", 0, true),
    (22, "Changed Parameter Values", 0, true),
    (2, "Extra Nets", 1, false),
    (3, "Extra Pins In Nets", 1, false),
    (17, "Changed Net Names", 1, true),
    (4, "Extra Component Classes", 2, false),
    (5, "Extra Net Classes", 2, false),
    (7, "Extra Component Class Members", 2, false),
    (8, "Extra Net Class Members", 2, false),
    (31, "Extra Differential Pairs", 3, false),
    (32, "Changed Differential Pair Positive Nets", 3, false),
    (33, "Changed Differential Pair Negative Nets", 3, false),
];

/// A modification type the ECO Generation tab lists: (ordinal in the file, name, source comparison type).
pub const ECO_TYPES: [(u32, &str, u32); 24] = [
    (13, "Add Components", 1),
    (7, "Remove Components", 1),
    (10, "Change Component Designators", 13),
    (8, "Change Component Footprints", 14),
    (46, "Add Component Implementations", 14),
    (9, "Change Component Comments", 15),
    (39, "Change Parameter Values", 22),
    (15, "Add Nets", 2),
    (6, "Remove Nets", 2),
    (14, "Change Net Names", 17),
    (16, "Add Pins To Nets", 3),
    (1, "Remove Pins From Nets", 3),
    (52, "Swap Pins", 3),
    (62, "Change Sub Part", 3),
    (26, "Add Component Classes", 4),
    (27, "Add Net Classes", 5),
    (30, "Add Component Class Members", 7),
    (31, "Add Net Class Members", 8),
    (2, "Remove Component Class Members", 7),
    (3, "Remove Net Class Members", 8),
    (28, "Add Differential Pairs", 31),
    (19, "Remove Differential Pairs", 31),
    (23, "Change Differential Pair Positive Nets", 32),
    (24, "Change Differential Pair Negative Nets", 33),
];

/// Name of a comparison type by its ordinal.
pub fn diff_name(n: u32) -> &'static str {
    DIFF_TYPES
        .iter()
        .find(|t| t.0 == n)
        .map(|t| t.1)
        .unwrap_or("?")
}

/// Name of a modification type by its ordinal.
pub fn eco_name(n: u32) -> &'static str {
    ECO_TYPES
        .iter()
        .find(|t| t.0 == n)
        .map(|t| t.1)
        .unwrap_or("?")
}

/// Levels of the two lists (missing key = 1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncLevels {
    pub diff: BTreeMap<u32, u8>,
    pub eco: BTreeMap<u32, u8>,
}

impl SyncLevels {
    pub fn diff_level(&self, n: u32) -> u8 {
        self.diff.get(&n).copied().unwrap_or(1)
    }
    pub fn eco_level(&self, n: u32) -> u8 {
        self.eco.get(&n).copied().unwrap_or(1)
    }
    /// Is modification type `eco` generated? Its source comparison type must be found too.
    pub fn eco_on(&self, eco: u32) -> bool {
        let src = ECO_TYPES.iter().find(|t| t.0 == eco).map(|t| t.2);
        self.eco_level(eco) != 0 && src.is_none_or(|s| self.diff_level(s) != 0)
    }
}

/// Object matching criteria of one object kind (`[Comparison Options]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchCriteria {
    pub kind: String,
    /// Smallest share of common members, percent.
    pub min_percent: u32,
    /// Smallest number of common members.
    pub min_match: u32,
    /// Show Manual Matching Dialog: for unmatched objects (true) / never.
    pub show_match: bool,
    /// Use Name Matching: after member matching (true) / never.
    pub use_name: bool,
    /// Ignore Rules Defined in the PCB Only (kept only – a rule no schematic defined is never listed).
    pub incl_all_rules: bool,
}

/// The kinds of `[Comparison Options]` in file order, with the values the corpus projects carry.
pub const MATCH_KINDS: [(&str, u32, u32, bool); 6] = [
    ("Net", 75, 3, true),
    ("Net Class", 75, 3, true),
    ("Component Class", 75, 3, true),
    ("Rule", 75, 3, true),
    ("Differential Pair", 50, 1, false),
    ("Structure Class", 75, 3, true),
];

impl MatchCriteria {
    /// The line value as the file stores it.
    pub fn line(&self) -> String {
        let b = |v: bool| if v { "-1" } else { "0" };
        format!(
            "Kind={}|MinPercent={}|MinMatch={}|ShowMatch={}|UseName={}|InclAllRules={}",
            self.kind,
            self.min_percent,
            self.min_match,
            b(self.show_match),
            b(self.use_name),
            if self.incl_all_rules { "1" } else { "0" }
        )
    }
    fn parse(v: &str) -> Option<MatchCriteria> {
        let mut m: BTreeMap<String, String> = BTreeMap::new();
        for part in v.split('|') {
            if let Some((k, x)) = part.split_once('=') {
                m.insert(k.trim().to_ascii_lowercase(), x.trim().to_string());
            }
        }
        let kind = m.get("kind")?.clone();
        let num = |k: &str, d: u32| m.get(k).and_then(|x| x.parse().ok()).unwrap_or(d);
        let flag = |k: &str| m.get(k).is_some_and(|x| x != "0" && !x.is_empty());
        Some(MatchCriteria {
            kind,
            min_percent: num("minpercent", 75),
            min_match: num("minmatch", 3),
            show_match: flag("showmatch"),
            use_name: flag("usename"),
            incl_all_rules: flag("inclallrules"),
        })
    }
}

/// Everything of the project file that steers comparing and change orders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSyncOptions {
    pub levels: SyncLevels,
    /// `[Comparison Options]` in file order; empty = the project has no such section (today's defaults apply).
    pub criteria: Vec<MatchCriteria>,
    pub pin_swap_by_label: bool,
    pub pin_swap_by_pin: bool,
    pub push_to_annotation: bool,
}

impl Default for ProjectSyncOptions {
    fn default() -> Self {
        ProjectSyncOptions {
            levels: SyncLevels::default(),
            criteria: Vec::new(),
            pin_swap_by_label: true,
            pin_swap_by_pin: true,
            push_to_annotation: true,
        }
    }
}

/// The `key=value` lines of section `[name]` (first such section; keys as written).
pub fn section<'a>(text: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut found = false;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            inside = !found && sec.eq_ignore_ascii_case(name);
            found |= inside;
            continue;
        }
        if inside {
            if let Some((k, v)) = line.split_once('=') {
                out.push((k.trim(), v.trim()));
            }
        }
    }
    out
}

fn levels_of(text: &str, name: &str) -> BTreeMap<u32, u8> {
    section(text, name)
        .into_iter()
        .filter_map(|(k, v)| {
            let n: u32 = k.strip_prefix("Type")?.parse().ok()?;
            Some((n, v.parse().ok()?))
        })
        .collect()
}

impl ProjectSyncOptions {
    pub fn from_prjpcb(text: &str) -> ProjectSyncOptions {
        let design = section(text, "Design");
        let flag = |key: &str| {
            design
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .is_none_or(|(_, v)| *v != "0")
        };
        let criteria = section(text, "Comparison Options")
            .into_iter()
            .filter(|(k, _)| k.starts_with("ComparisonOptions"))
            .filter_map(|(_, v)| MatchCriteria::parse(v))
            .collect();
        ProjectSyncOptions {
            levels: SyncLevels {
                diff: levels_of(text, "Difference Levels"),
                eco: levels_of(text, "Modification Levels"),
            },
            criteria,
            pin_swap_by_label: flag("PinSwapBy_Netlabel"),
            pin_swap_by_pin: flag("PinSwapBy_Pin"),
            push_to_annotation: flag("PushECOToAnnotationFile"),
        }
    }
    /// Criteria of object kind `kind` (`None`: the project has none).
    pub fn criteria_of(&self, kind: &str) -> Option<&MatchCriteria> {
        self.criteria
            .iter()
            .find(|c| c.kind.eq_ignore_ascii_case(kind))
    }
    /// The criteria the Comparator tab shows: the stored ones, else the corpus values (written only when changed).
    pub fn criteria_or_defaults(&self) -> Vec<MatchCriteria> {
        if !self.criteria.is_empty() {
            return self.criteria.clone();
        }
        MATCH_KINDS
            .iter()
            .map(|(k, p, m, n)| MatchCriteria {
                kind: k.to_string(),
                min_percent: *p,
                min_match: *m,
                show_match: false,
                use_name: *n,
                incl_all_rules: false,
            })
            .collect()
    }
}

/// Comparison type (ordinal) of a difference; `class` = the class kind of a class difference. `None` = always found
/// (component links – the reference tool has no such type).
pub fn diff_ordinal(ty: DiffType, class: Option<ClassKind>) -> Option<u32> {
    Some(match ty {
        DiffType::ExtraComponent => 1,
        DiffType::DifferentDesignator => 13,
        DiffType::DifferentFootprint => 14,
        DiffType::DifferentComment => 15,
        DiffType::DifferentParameters => 22,
        DiffType::ExtraNet => 2,
        DiffType::ExtraPinInNet => 3,
        DiffType::ChangedNetName => 17,
        DiffType::ExtraClass => match class? {
            ClassKind::Component => 4,
            ClassKind::Net => 5,
            ClassKind::DiffPair => return None,
        },
        DiffType::ExtraClassMember => match class? {
            ClassKind::Component => 7,
            ClassKind::Net => 8,
            ClassKind::DiffPair => return None,
        },
        DiffType::ExtraDiffPair => 31,
        DiffType::ChangedDiffPair => 32,
        DiffType::ChangedLink => return None,
        // QUEUE Q-303: the ordinals of the rule and room types are not measured – always found
        DiffType::ExtraRule | DiffType::ExtraRoomDefinition | DiffType::ChangedRule => return None,
    })
}

/// The modification type Change Net Name.
pub(crate) const ECO_CHANGE_NET_NAME: u32 = 14;

/// Modification type (ordinal) of a board row; `None` = always generated.
pub fn eco_ordinal(k: &ChangeKind) -> Option<u32> {
    Some(match k {
        ChangeKind::AddComponent { .. } => 13,
        ChangeKind::RemoveComponent { .. } => 7,
        ChangeKind::ChangeFootprint { .. } => 8,
        ChangeKind::ChangeDesignator { .. } => 10,
        ChangeKind::ChangeComment { .. } => 9,
        ChangeKind::ChangeParameters { .. } => 39,
        ChangeKind::UpdateLink { .. } => return None,
        ChangeKind::AddNet { .. } => 15,
        ChangeKind::RemoveNet { .. } => 6,
        ChangeKind::ChangeNetName { .. } => ECO_CHANGE_NET_NAME,
        ChangeKind::AddPinToNet { .. } => 16,
        ChangeKind::RemovePinFromNet { .. } => 1,
        ChangeKind::AddClass { kind, .. } => match kind {
            ClassKind::Component => 26,
            ClassKind::Net => 27,
            ClassKind::DiffPair => return None,
        },
        ChangeKind::AddClassMember { kind, .. } => match kind {
            ClassKind::Component => 30,
            ClassKind::Net => 31,
            ClassKind::DiffPair => return None,
        },
        ChangeKind::RemoveClassMember { kind, .. } => match kind {
            ClassKind::Component => 2,
            ClassKind::Net => 3,
            ClassKind::DiffPair => return None,
        },
        ChangeKind::AddDiffPair { .. } => 28,
        ChangeKind::ChangeDiffPair { .. } => 23,
        ChangeKind::RemoveDiffPair { .. } => 19,
        // QUEUE Q-173: the ordinals of Add Rules / Add Rooms are not measured – always generated
        ChangeKind::AddRoom { .. } | ChangeKind::AddRule { .. } => return None,
    })
}

/// Modification type of a sheet row (`no_model`: a footprint row of a part without a model adds one).
pub fn sheet_eco_ordinal(p: SheetProp, no_model: bool) -> u32 {
    match p {
        SheetProp::Designator | SheetProp::BoardDesignator => 10,
        SheetProp::Comment => 9,
        SheetProp::Footprint if no_model => 46,
        SheetProp::Footprint => 8,
        // Q-134: the net-label way of a pin swap is gated by the same type (OUR rule – no own type is listed)
        SheetProp::SwapPins | SheetProp::SwapLabels => 52,
        SheetProp::SubPart => 62,
        // Q-117: Change Parameter Values, as the board rows (OUR choice – UNVERIFIED for the way back)
        SheetProp::Parameters => 39,
    }
}
