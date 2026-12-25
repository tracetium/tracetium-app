//! Project options of the comparator and the ECO generator (QUEUE Q-104, P-sch-pcb-0112 … 0114, -0129, -0200): what
//! the project file says about which differences are found, which change orders are made and how nets are matched.
//!
//! File facts (corpus project files – nothing else assumed):
//! * `[Difference Levels]` `Type<n>=<level>` – the Comparator tab; `[Modification Levels]` `Type<n>=<level>` – the ECO
//!   Generation tab. `<n>` counts from 1 and is measured for every line the two dialogs show (RefEDA 26.10.1: 69 of
//!   the 95 and 127 of the 171 keys a file holds). Our first tables were one lower: a project that ignored Different
//!   Footprints had its comments ignored here and its footprints changed.
//!   Levels: 0 = Ignore Differences, 1 = Find Differences / Generate Change Orders, 2 = Find Differences, case
//!   sensitive (designator, footprint, comment, description, library only). A missing key = 1; another value is kept
//!   and counts as 1.
//! * `[Comparison Options]` `ComparisonOptions<i>=Kind=Net|MinPercent=75|MinMatch=3|ShowMatch=0|UseName=-1|InclAllRules=0`
//!   per object kind (Net, Net Class, Component Class, Rule, Differential Pair, Structure Class). `UseName` -1 =
//!   after member matching, 0 = never; `ShowMatch` 0 = never, -1 = for unmatched objects (only 0 seen – UNVERIFIED).
//! * `[Design]` `PinSwapBy_Netlabel`, `PinSwapBy_Pin`, `PushECOToAnnotationFile` (1 in every corpus project).
//!
//! Pure: reads project text only; writing is the editor's (tr-ui `projopts`), key by key.
//!
//! Licence: MIT OR Apache-2.0.

use crate::compare::{DiffType, SheetProp};
use crate::sync::{ChangeKind, ClassKind, SyncOptions};
use std::collections::BTreeMap;
use tr_model::Board;

/// Group of a comparison type in the Comparator tab.
pub const CATEGORIES: [&str; 4] = [
    "Components",
    "Nets",
    "Structure Classes",
    "Differential Pairs",
];

/// A comparison type the Comparator tab lists: (ordinal in the file, name, category index, text comparison).
pub const DIFF_TYPES: [(u32, &str, usize, bool); 21] = [
    (2, "Extra Components", 0, false),
    (14, "Different Designators", 0, true),
    (15, "Different Footprints", 0, true),
    (16, "Different Comments", 0, true),
    (23, "Changed Parameter Values", 0, false),
    (47, "Different Component Parameters", 0, false),
    (12, "Extra Room Definitions", 0, false),
    (25, "Changed Rule", 0, false),
    (3, "Extra Nets", 1, false),
    (4, "Extra Pins In Nets", 1, false),
    (18, "Changed Net Names", 1, false),
    (11, "Extra Rules", 1, false),
    (5, "Extra Component Classes", 2, false),
    (6, "Extra Net Classes", 2, false),
    (8, "Extra Component Class Members", 2, false),
    (9, "Extra Net Class Members", 2, false),
    (32, "Extra Differential Pairs", 3, false),
    (33, "Changed Differential Pair Positive Nets", 3, false),
    (34, "Changed Differential Pair Negative Nets", 3, false),
    (63, "Extra Differential Pair Classes", 3, false),
    (65, "Extra Differential Pair Class Members", 3, false),
];

/// A modification type the ECO Generation tab lists: (ordinal in the file, name, source comparison type).
pub const ECO_TYPES: [(u32, &str, u32); 30] = [
    (14, "Add Components", 2),
    (8, "Remove Components", 2),
    (11, "Change Component Designators", 14),
    (9, "Change Component Footprints", 15),
    (47, "Add Component Implementations", 15),
    (10, "Change Component Comments", 16),
    (40, "Change Parameter Values", 23),
    (90, "Change Component Parameters", 47),
    (36, "Add Rooms", 12),
    (16, "Add Nets", 3),
    (7, "Remove Nets", 3),
    (15, "Change Net Names", 18),
    (17, "Add Pins To Nets", 4),
    (2, "Remove Pins From Nets", 4),
    (53, "Swap Pins", 4),
    (63, "Change Sub Part", 4),
    (42, "Add Rules", 11),
    (27, "Add Component Classes", 5),
    (28, "Add Net Classes", 6),
    (31, "Add Component Class Members", 8),
    (32, "Add Net Class Members", 9),
    (3, "Remove Component Class Members", 8),
    (4, "Remove Net Class Members", 9),
    (29, "Add Differential Pairs", 32),
    (20, "Remove Differential Pairs", 32),
    (24, "Change Differential Pair Positive Nets", 33),
    (25, "Change Differential Pair Negative Nets", 34),
    (112, "Add Differential Pair Classes", 63),
    (115, "Add Differential Pair Class Members", 65),
    (116, "Remove Differential Pair Class Members", 65),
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
        DiffType::ExtraComponent => 2,
        DiffType::DifferentDesignator => 14,
        DiffType::DifferentFootprint => 15,
        DiffType::DifferentComment => 16,
        DiffType::DifferentParameters => 23,
        DiffType::ExtraNet => 3,
        DiffType::ExtraPinInNet => 4,
        DiffType::ChangedNetName => 18,
        DiffType::ExtraClass => match class? {
            ClassKind::Component => 5,
            ClassKind::Net => 6,
            ClassKind::DiffPair => 63,
        },
        DiffType::ExtraClassMember => match class? {
            ClassKind::Component => 8,
            ClassKind::Net => 9,
            ClassKind::DiffPair => 65,
        },
        DiffType::ExtraDiffPair => 32,
        DiffType::ChangedDiffPair => 33,
        DiffType::ChangedLink => return None,
        DiffType::ExtraRule => 11,
        DiffType::ExtraRoomDefinition => 12,
        DiffType::ChangedRule => 25,
    })
}

/// The modification type Change Net Name.
pub(crate) const ECO_CHANGE_NET_NAME: u32 = 14;

/// Modification type (ordinal) of a board row; `None` = always generated.
pub fn eco_ordinal(k: &ChangeKind) -> Option<u32> {
    Some(match k {
        ChangeKind::AddComponent { .. } => 14,
        ChangeKind::RemoveComponent { .. } => 8,
        ChangeKind::ChangeFootprint { .. } => 9,
        ChangeKind::ChangeDesignator { .. } => 11,
        ChangeKind::ChangeComment { .. } => 10,
        ChangeKind::ChangeParameters { .. } => 40,
        ChangeKind::UpdateLink { .. } => return None,
        ChangeKind::AddNet { .. } => 15,
        ChangeKind::RemoveNet { .. } => 6,
        ChangeKind::ChangeNetName { .. } => ECO_CHANGE_NET_NAME,
        ChangeKind::AddPinToNet { .. } => 16,
        ChangeKind::RemovePinFromNet { .. } => 1,
        ChangeKind::AddClass { kind, .. } => match kind {
            ClassKind::Component => 27,
            ClassKind::Net => 28,
            ClassKind::DiffPair => 112,
        },
        ChangeKind::AddClassMember { kind, .. } => match kind {
            ClassKind::Component => 31,
            ClassKind::Net => 32,
            ClassKind::DiffPair => 115,
        },
        ChangeKind::RemoveClassMember { kind, .. } => match kind {
            ClassKind::Component => 3,
            ClassKind::Net => 4,
            ClassKind::DiffPair => 116,
        },
        ChangeKind::AddDiffPair { .. } => 29,
        ChangeKind::ChangeDiffPair { .. } => 24,
        ChangeKind::RemoveDiffPair { .. } => 20,
        ChangeKind::AddRoom { .. } => 36,
        ChangeKind::AddRule { .. } => 42,
    })
}

/// Every modification type a board row is made of: a pair's changed nets one by one, a parameter list as values and as
/// the component's parameters.
fn eco_types(k: &ChangeKind, board: &Board) -> Vec<u32> {
    match k {
        ChangeKind::ChangeParameters { .. } => vec![40, 90],
        ChangeKind::ChangeDiffPair {
            board: id,
            positive,
            negative,
            ..
        } => {
            let have = |n| board.net(n).map(|x| x.name.as_str());
            let pair = board.diff_pairs().get(*id);
            let mut v = Vec::new();
            if pair.is_none_or(|p| have(p.positive) != Some(positive)) {
                v.push(24);
            }
            if pair.is_none_or(|p| have(p.negative) != Some(negative)) {
                v.push(25);
            }
            v
        }
        _ => eco_ordinal(k).into_iter().collect(),
    }
}

impl SyncLevels {
    /// The first type for which the project does not want the board row `k`.
    pub fn ignored(&self, k: &ChangeKind, board: &Board) -> Option<u32> {
        eco_types(k, board).into_iter().find(|n| !self.eco_on(*n))
    }
    /// Is the comparison behind the board row `k` ignored on the Comparator tab?
    pub fn unseen(&self, k: &ChangeKind, board: &Board) -> bool {
        eco_types(k, board).iter().any(|n| {
            let src = ECO_TYPES.iter().find(|t| t.0 == *n).map(|t| t.2);
            src.is_some_and(|s| self.diff_level(s) == 0)
        })
    }
    /// A designator or footprint that differs in case only: a difference at level 2 (Case Sensitive) only.
    pub fn case_only(&self, k: &ChangeKind) -> bool {
        let (n, from, to) = match k {
            ChangeKind::ChangeDesignator { from, to, .. } => (14, from, to),
            ChangeKind::ChangeFootprint { from, to, .. } => (15, from, to),
            _ => return false,
        };
        self.same_text(n, from, to)
    }
    /// Are two texts of comparison type `n` the same for this project?
    pub fn same_text(&self, n: u32, a: &str, b: &str) -> bool {
        a == b || (self.diff_level(n) != 2 && a.to_lowercase() == b.to_lowercase())
    }
}

impl SyncOptions {
    /// Is this board row generated (ECO Generation, its source comparison type, letter case)?
    pub fn eco_allowed(&self, k: &ChangeKind, board: &Board) -> bool {
        let l = &self.project.levels;
        l.ignored(k, board).is_none() && !l.case_only(k)
    }
    /// Comments compared exactly (Comparator level 2 of Different Comments); else case and blanks are ignored.
    pub fn comment_exact(&self) -> bool {
        self.project.levels.diff_level(16) == 2
    }
    /// Show Manual Matching Dialog of nets: for unmatched objects.
    pub fn show_net_match(&self) -> bool {
        self.project
            .criteria_of("Net")
            .is_some_and(|c| c.show_match)
    }
}

/// Modification type of a sheet row (`no_model`: a footprint row of a part without a model adds one).
pub fn sheet_eco_ordinal(p: SheetProp, no_model: bool) -> u32 {
    match p {
        SheetProp::Designator | SheetProp::BoardDesignator => 11,
        SheetProp::Comment => 10,
        SheetProp::Footprint if no_model => 47,
        SheetProp::Footprint => 9,
        // Q-134: the net-label way of a pin swap is gated by the same type (OUR rule – no own type is listed)
        SheetProp::SwapPins | SheetProp::SwapLabels => 53,
        SheetProp::SubPart => 63,
        // Q-117: Change Parameter Values, as the board rows (OUR choice – UNVERIFIED for the way back)
        SheetProp::Parameters => 40,
    }
}
