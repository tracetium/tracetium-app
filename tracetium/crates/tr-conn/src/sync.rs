//! Schematic → PCB synchronisation (QUEUE Q-044): compare the compiled design ([`crate::Netlist`]) with a board and
//! list the changes that would bring the board in line – the rows of the Engineering Change Order dialog.
//!
//! Pure: no file access, no UI. [`diff`] only reads; [`validate`] checks the enabled rows against the board as it
//! would be after the enabled rows before them; [`execute`] applies them to a [`tr_model::BoardBuilder`].
//!
//! Matching (clean room – from the public documentation of the reference tool, the file facts noted in
//! `tr_model::SourceLink` and our own rules where the documentation leaves a choice):
//! * components: (1) by link – the board component's source unique id equals one of the design component's unique id
//!   paths; (2) by the last segment of the link (the part's own id – its sheet symbol path changed); (3) leftovers on
//!   both sides by designator – an "Update Component Link" row instead of remove + add; (4) what is left is added /
//!   removed. A board component without link that has no pads or is Mechanical / Graphical is never removed.
//! * nets: by members first (pins of matched components; best overlap first, accepted from
//!   [`SyncOptions::net_match`] up), then by name. A matched pair with different names is renamed – routed copper
//!   keeps its net.
//!
//! Classes and differential pairs (QUEUE Q-054, [`crate::classes`]): a class the schematic NAMES is matched by name
//! and brought in line member by member; a pair is matched by its two nets, then by name. Whatever the schematic
//! does not name – board-made classes and pairs, the classes the reference tool keeps itself – is never touched and
//! never proposed for removal (a pair goes only together with a net the list removes).
//!
//! Rules and rooms (QUEUE Q-173, N-056 measured in RefEDA on one sheet): a rule a Parameter Set directive carries
//! ([`crate::Netlist::rules`]) becomes a board rule – the kind's factory record ([`tr_model::rule_factory`]) with the
//! directive's keys, `SCOPE1EXPRESSION=InNet('<net>')`, `PRIORITY=1` (the other rules of the kind move down one),
//! `UNIQUEID` = the rule parameter's UniqueID, `DEFINEDBYLOGICALDOCUMENT=TRUE`; it is matched on the board by that
//! UNIQUEID. A sheet with Generate Rooms gets a room named like its component class, `InComponentClass('<class>')`,
//! a fixed 2000×1000 mil rectangle at the origin (as measured – it does not enclose the parts); a room with that
//! scope on the board is kept. Board rules and rooms are never changed or removed ([`crate::compare`] lists them).
//! QUEUE Q-303 (measured): every added rule and room goes to priority 1 of its kind, so the last one added is first;
//! a directive on a bus is one rule scoped to the bus's net class; the later of two rules of one name gets `_1`.
//! UNVERIFIED: which of the two keeps the plain name (here: the first in compile order); a third one (here: `_2`).
//!
//! Licence: MIT OR Apache-2.0.

use crate::{natural, CompiledComponent, Netlist};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tr_model::{Board, ComponentId, ComponentKind, Coord, DiffPairId, NetId, Point};

/// Options of the comparison.
#[derive(Debug, Clone)]
pub struct SyncOptions {
    /// Smallest share of common members (common / all, 0–1) at which a board net and a design net with different
    /// names are taken for the same net. Our own default (0.5) unless the project file names one (Q-104:
    /// `[Comparison Options]` Kind=Net MinPercent).
    pub net_match: f64,
    /// Share of the board's linked components above which proposed removals open disabled (mass-removal guard).
    pub mass_removal: f64,
    /// Smallest number of common members of a net pair matched by members (Q-104, MinMatch; default 1).
    pub min_members: usize,
    /// Nets left over after member matching are matched by name (Q-104, Use Name Matching; default on).
    pub use_name: bool,
    /// Net pairs (design name, board name) the user matched by hand (Q-104 Match Nets window) – matched first.
    pub net_pairs: Vec<(String, String)>,
    /// Comparator / ECO Generation levels and the other options of the project file (Q-104).
    pub project: crate::options::ProjectSyncOptions,
    /// Leave out the rows whose modification type the ECO Generation tab ignores (off for the Differences window,
    /// which shows the differences whatever becomes of them).
    pub eco_filter: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions {
            net_match: 0.5,
            mass_removal: 0.5,
            min_members: 1,
            use_name: true,
            net_pairs: Vec::new(),
            project: crate::options::ProjectSyncOptions::default(),
            eco_filter: true,
        }
    }
}

impl SyncOptions {
    /// The options a project file sets (Q-104); a project without `[Comparison Options]` keeps the defaults of
    /// net matching.
    pub fn from_prjpcb(text: &str) -> SyncOptions {
        let project = crate::options::ProjectSyncOptions::from_prjpcb(text);
        let mut o = SyncOptions::default();
        if let Some(c) = project.criteria_of("Net") {
            o.net_match = (c.min_percent.min(100) as f64) / 100.0;
            o.min_members = c.min_match.max(1) as usize;
            o.use_name = c.use_name;
        }
        o.project = project;
        o
    }
    /// Is this board row generated (ECO Generation and its source comparison type)?
    pub fn eco_allowed(&self, k: &ChangeKind) -> bool {
        crate::options::eco_ordinal(k).is_none_or(|n| self.project.levels.eco_on(n))
    }
    /// Comments compared exactly (Comparator level 2 of Different Comments); else case and blanks are ignored.
    pub fn comment_exact(&self) -> bool {
        self.project.levels.diff_level(15) == 2
    }
    /// Show Manual Matching Dialog of nets: for unmatched objects.
    pub fn show_net_match(&self) -> bool {
        self.project
            .criteria_of("Net")
            .is_some_and(|c| c.show_match)
    }
}

/// A component pin: (physical designator, pin / pad designator).
pub type Pin = (String, String);

/// Which class list a class row works on (QUEUE Q-054).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClassKind {
    Component,
    Net,
    DiffPair,
}

impl ClassKind {
    pub fn title(self) -> &'static str {
        match self {
            ClassKind::Component => "Component Class",
            ClassKind::Net => "Net Class",
            ClassKind::DiffPair => "Differential Pair Class",
        }
    }
}

/// What a change does. Board objects are named by id (they exist when the list is made); objects the list itself
/// creates are named by designator / net name.
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeKind {
    /// Place the footprint of design component `component` (index into `Netlist::components`).
    AddComponent {
        component: usize,
        designator: String,
        footprint: String,
    },
    RemoveComponent {
        board: ComponentId,
        designator: String,
    },
    ChangeFootprint {
        board: ComponentId,
        component: usize,
        designator: String,
        from: String,
        to: String,
    },
    ChangeDesignator {
        board: ComponentId,
        from: String,
        to: String,
    },
    ChangeComment {
        board: ComponentId,
        designator: String,
        from: String,
        to: String,
    },
    /// The board component's own parameter list becomes `set` (QUEUE Q-054 phase 6; [`crate::params`]): board order
    /// and spelling kept, new names at the end. `summary` = what changes, for the row's text.
    ChangeParameters {
        board: ComponentId,
        designator: String,
        set: Vec<(String, String)>,
        summary: String,
    },
    /// Give the board component the link of design component `component`.
    UpdateLink {
        board: ComponentId,
        component: usize,
        designator: String,
        uid_path: String,
    },
    AddNet {
        name: String,
    },
    /// `free` = tracks, arcs, vias, fills, regions and polygons outside components that lose their net.
    RemoveNet {
        board: NetId,
        name: String,
        free: usize,
    },
    ChangeNetName {
        board: NetId,
        from: String,
        to: String,
    },
    /// Every pad named `pin.1` of component `pin.0` gets net `net` (the net's name AFTER the list's renames).
    /// `board` = the component when it is on the board already (`None`: the list adds it).
    AddPinToNet {
        pin: Pin,
        net: String,
        board: Option<ComponentId>,
    },
    /// Every pad named `pin.1` of board component `board` that is on board net `net_id` loses it (`net` = that net's
    /// name on the board as it is).
    RemovePinFromNet {
        pin: Pin,
        net: String,
        board: ComponentId,
        net_id: NetId,
    },
    /// A class the schematic names and the board does not have (QUEUE Q-054).
    AddClass {
        kind: ClassKind,
        name: String,
    },
    /// `member` = designator / net name / pair name as it is AFTER the list's renames.
    AddClassMember {
        kind: ClassKind,
        class: String,
        member: String,
    },
    RemoveClassMember {
        kind: ClassKind,
        class: String,
        member: String,
    },
    /// Net names AFTER the list's renames.
    AddDiffPair {
        name: String,
        positive: String,
        negative: String,
    },
    /// The board pair `name` gets these nets.
    ChangeDiffPair {
        board: DiffPairId,
        name: String,
        positive: String,
        negative: String,
    },
    /// A pair that loses a net to a Remove Net row of the list.
    RemoveDiffPair {
        board: DiffPairId,
        name: String,
    },
    /// A room for the sheet component class `class` (QUEUE Q-173).
    AddRoom {
        class: String,
    },
    /// A rule a directive carries (QUEUE Q-173): `rule` = index into [`crate::Netlist::rules`]; `net` = its net as
    /// named AFTER the list's renames, empty when the rule is for the net class `net_class` of a bus (QUEUE Q-303).
    /// `name` = the name on the sheet; a second rule of that name is written as `<name>_1`.
    AddRule {
        rule: usize,
        name: String,
        kind: String,
        net: String,
        net_class: Option<String>,
    },
}

/// Group of a change – the order of the groups is the order of execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    AddComponents,
    UpdateLinks,
    ChangeFootprints,
    ChangeDesignators,
    ChangeComments,
    ChangeParameters,
    AddNets,
    ChangeNetNames,
    RemovePins,
    AddPins,
    AddComponentClasses,
    AddComponentClassMembers,
    RemoveComponentClassMembers,
    AddNetClasses,
    AddNetClassMembers,
    RemoveNetClassMembers,
    AddDiffPairs,
    ChangeDiffPairs,
    AddDiffPairClasses,
    AddDiffPairClassMembers,
    RemoveDiffPairClassMembers,
    RemoveDiffPairs,
    AddRooms,
    AddRules,
    RemoveNets,
    RemoveComponents,
}

impl Group {
    pub const ALL: [Group; 26] = [
        Group::AddComponents,
        Group::UpdateLinks,
        Group::ChangeFootprints,
        Group::ChangeDesignators,
        Group::ChangeComments,
        Group::ChangeParameters,
        Group::AddNets,
        Group::ChangeNetNames,
        Group::RemovePins,
        Group::AddPins,
        Group::AddComponentClasses,
        Group::AddComponentClassMembers,
        Group::RemoveComponentClassMembers,
        Group::AddNetClasses,
        Group::AddNetClassMembers,
        Group::RemoveNetClassMembers,
        Group::AddDiffPairs,
        Group::ChangeDiffPairs,
        Group::AddDiffPairClasses,
        Group::AddDiffPairClassMembers,
        Group::RemoveDiffPairClassMembers,
        Group::RemoveDiffPairs,
        Group::AddRooms,
        Group::AddRules,
        Group::RemoveNets,
        Group::RemoveComponents,
    ];
    /// Heading of the group in the change list.
    pub fn title(self) -> &'static str {
        match self {
            Group::AddComponents => "Add Components",
            Group::UpdateLinks => "Update Component Links",
            Group::ChangeFootprints => "Change Component Footprints",
            Group::ChangeDesignators => "Change Component Designators",
            Group::ChangeComments => "Change Component Comments",
            Group::ChangeParameters => "Change Component Parameters",
            Group::AddNets => "Add Nets",
            Group::ChangeNetNames => "Change Net Names",
            Group::RemovePins => "Remove Pins From Nets",
            Group::AddPins => "Add Pins To Nets",
            Group::AddComponentClasses => "Add Component Classes",
            Group::AddComponentClassMembers => "Add Component Class Members",
            Group::RemoveComponentClassMembers => "Remove Component Class Members",
            Group::AddNetClasses => "Add Net Classes",
            Group::AddNetClassMembers => "Add Net Class Members",
            Group::RemoveNetClassMembers => "Remove Net Class Members",
            Group::AddDiffPairs => "Add Differential Pairs",
            Group::ChangeDiffPairs => "Change Differential Pairs",
            Group::AddDiffPairClasses => "Add Differential Pair Classes",
            Group::AddDiffPairClassMembers => "Add Differential Pair Class Members",
            Group::RemoveDiffPairClassMembers => "Remove Differential Pair Class Members",
            Group::RemoveDiffPairs => "Remove Differential Pairs",
            Group::AddRooms => "Add Rooms",
            Group::AddRules => "Add Rules",
            Group::RemoveNets => "Remove Nets",
            Group::RemoveComponents => "Remove Components",
        }
    }
}

impl ChangeKind {
    pub fn group(&self) -> Group {
        match self {
            ChangeKind::AddComponent { .. } => Group::AddComponents,
            ChangeKind::UpdateLink { .. } => Group::UpdateLinks,
            ChangeKind::ChangeFootprint { .. } => Group::ChangeFootprints,
            ChangeKind::ChangeDesignator { .. } => Group::ChangeDesignators,
            ChangeKind::ChangeComment { .. } => Group::ChangeComments,
            ChangeKind::ChangeParameters { .. } => Group::ChangeParameters,
            ChangeKind::AddNet { .. } => Group::AddNets,
            ChangeKind::ChangeNetName { .. } => Group::ChangeNetNames,
            ChangeKind::RemovePinFromNet { .. } => Group::RemovePins,
            ChangeKind::AddPinToNet { .. } => Group::AddPins,
            ChangeKind::RemoveNet { .. } => Group::RemoveNets,
            ChangeKind::RemoveComponent { .. } => Group::RemoveComponents,
            ChangeKind::AddClass { kind, .. } => match kind {
                ClassKind::Component => Group::AddComponentClasses,
                ClassKind::Net => Group::AddNetClasses,
                ClassKind::DiffPair => Group::AddDiffPairClasses,
            },
            ChangeKind::AddClassMember { kind, .. } => match kind {
                ClassKind::Component => Group::AddComponentClassMembers,
                ClassKind::Net => Group::AddNetClassMembers,
                ClassKind::DiffPair => Group::AddDiffPairClassMembers,
            },
            ChangeKind::RemoveClassMember { kind, .. } => match kind {
                ClassKind::Component => Group::RemoveComponentClassMembers,
                ClassKind::Net => Group::RemoveNetClassMembers,
                ClassKind::DiffPair => Group::RemoveDiffPairClassMembers,
            },
            ChangeKind::AddDiffPair { .. } => Group::AddDiffPairs,
            ChangeKind::ChangeDiffPair { .. } => Group::ChangeDiffPairs,
            ChangeKind::RemoveDiffPair { .. } => Group::RemoveDiffPairs,
            ChangeKind::AddRoom { .. } => Group::AddRooms,
            ChangeKind::AddRule { .. } => Group::AddRules,
        }
    }
    /// The "Action" column.
    pub fn action(&self) -> &'static str {
        match self {
            ChangeKind::AddComponent { .. } => "Add",
            ChangeKind::RemoveComponent { .. } | ChangeKind::RemoveNet { .. } => "Remove",
            ChangeKind::AddNet { .. } => "Add",
            ChangeKind::AddPinToNet { .. } => "Add",
            ChangeKind::RemovePinFromNet { .. } => "Remove",
            ChangeKind::AddClass { .. }
            | ChangeKind::AddClassMember { .. }
            | ChangeKind::AddDiffPair { .. }
            | ChangeKind::AddRoom { .. }
            | ChangeKind::AddRule { .. } => "Add",
            ChangeKind::RemoveClassMember { .. } | ChangeKind::RemoveDiffPair { .. } => "Remove",
            _ => "Modify",
        }
    }
    /// The "Affected Object" column.
    pub fn object(&self) -> String {
        match self {
            ChangeKind::AddComponent {
                designator,
                footprint,
                ..
            } => format!("{designator} ({footprint})"),
            ChangeKind::RemoveComponent { designator, .. } => designator.clone(),
            ChangeKind::ChangeFootprint {
                designator,
                from,
                to,
                ..
            } => format!("{designator}: {from} -> {to}"),
            ChangeKind::ChangeDesignator { from, to, .. } => format!("{from} -> {to}"),
            ChangeKind::ChangeComment {
                designator,
                from,
                to,
                ..
            } => format!("{designator}: {from} -> {to}"),
            ChangeKind::ChangeParameters {
                designator,
                summary,
                ..
            } => format!("{designator}: {summary}"),
            ChangeKind::UpdateLink { designator, .. } => designator.clone(),
            ChangeKind::AddNet { name } => name.clone(),
            ChangeKind::RemoveNet { name, free, .. } => match free {
                0 => name.clone(),
                1 => format!("{name} (1 free primitive loses its net)"),
                n => format!("{name} ({n} free primitives lose their net)"),
            },
            ChangeKind::ChangeNetName { from, to, .. } => format!("{from} -> {to}"),
            ChangeKind::AddPinToNet { pin, net, .. } => format!("{}-{} to {net}", pin.0, pin.1),
            ChangeKind::RemovePinFromNet { pin, net, .. } => {
                format!("{}-{} from {net}", pin.0, pin.1)
            }
            ChangeKind::AddClass { name, .. } => name.clone(),
            ChangeKind::AddClassMember { class, member, .. } => format!("{member} to {class}"),
            ChangeKind::RemoveClassMember { class, member, .. } => {
                format!("{member} from {class}")
            }
            ChangeKind::AddDiffPair {
                name,
                positive,
                negative,
            } => format!("{name} ({positive}, {negative})"),
            ChangeKind::ChangeDiffPair {
                name,
                positive,
                negative,
                ..
            } => format!("{name}: nets {positive}, {negative}"),
            ChangeKind::RemoveDiffPair { name, .. } => name.clone(),
            ChangeKind::AddRoom { class } => {
                format!("Room {class} (Scope=InComponentClass('{class}'))")
            }
            ChangeKind::AddRule {
                name,
                net,
                net_class,
                ..
            } => format!(
                "{name} (Scope={})",
                crate::classes::rule_scope(net, net_class.as_deref())
            ),
        }
    }
}

/// Where a double-click on a row takes the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// Objects of a sheet document.
    Sheet(String, Vec<tr_model::sch::SchId>),
    BoardComponent(ComponentId),
    BoardNet(NetId),
}

/// One row of the change list.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Stable number of the row (1-based, order of the list).
    pub id: u32,
    pub kind: ChangeKind,
    pub enabled: bool,
    /// Rows that must have been executed before this one can be.
    pub depends_on: Vec<u32>,
    /// Result of the last Validate (`None` = not validated yet).
    pub check: Option<Result<(), String>>,
    /// Result of Execute (`None` = not executed).
    pub done: Option<Result<(), String>>,
    pub probe: Option<Probe>,
}

/// The changes that bring a board in line with the design, in order of execution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeList {
    pub changes: Vec<Change>,
    /// Mass-removal guard: `Some((design components, proposed removals))` when the removals opened disabled.
    pub mass_removal: Option<(usize, usize)>,
    /// Board component ↔ design component (index into `Netlist::components`) as matched.
    pub matched: Vec<(ComponentId, usize)>,
    /// Net names of the design the board does not get, as ECO Generation ignores their rows, and the sentence why.
    pub left_out: BTreeMap<String, String>,
}

impl ChangeList {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
    pub fn get(&self, id: u32) -> Option<&Change> {
        self.changes.iter().find(|c| c.id == id)
    }
    /// Rows per group, in execution order (groups without rows left out).
    pub fn groups(&self) -> Vec<(Group, Vec<&Change>)> {
        Group::ALL
            .iter()
            .filter_map(|g| {
                let v: Vec<&Change> = self
                    .changes
                    .iter()
                    .filter(|c| c.kind.group() == *g)
                    .collect();
                (!v.is_empty()).then_some((*g, v))
            })
            .collect()
    }
    /// A row that will not be executed although it is enabled: the first disabled (or itself blocked) row it needs.
    pub fn blocked_by(&self, id: u32) -> Option<u32> {
        let mut seen = HashSet::new();
        self.blocked_by_inner(id, &mut seen)
    }
    fn blocked_by_inner(&self, id: u32, seen: &mut HashSet<u32>) -> Option<u32> {
        if !seen.insert(id) {
            return None;
        }
        let c = self.get(id)?;
        for d in &c.depends_on {
            match self.get(*d) {
                Some(x) if !x.enabled => return Some(*d),
                Some(_) if self.blocked_by_inner(*d, seen).is_some() => return Some(*d),
                _ => {}
            }
        }
        None
    }
    /// Will the row be executed (enabled and nothing it needs is disabled)?
    pub fn active(&self, id: u32) -> bool {
        self.get(id).is_some_and(|c| c.enabled) && self.blocked_by(id).is_none()
    }
    pub fn set_enabled(&mut self, id: u32, on: bool) {
        if let Some(c) = self.changes.iter_mut().find(|c| c.id == id) {
            if c.enabled != on {
                c.enabled = on;
                // a changed selection makes earlier results stale
                for x in &mut self.changes {
                    x.check = None;
                }
            }
        }
    }
}

/// Sheet designator of a board component: the kept `SourceDesignator` or the board designator.
fn board_source_designator(c: &tr_model::Component) -> &str {
    c.parameters
        .get("SourceDesignator")
        .map(String::as_str)
        .unwrap_or(&c.designator)
}

fn last_segment(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Free primitives of a net: copper outside components.
fn free_copper(board: &Board, net: NetId) -> usize {
    let n = Some(net);
    board
        .tracks()
        .iter()
        .filter(|o| o.net == n && o.component.is_none())
        .count()
        + board
            .arcs()
            .iter()
            .filter(|o| o.net == n && o.component.is_none())
            .count()
        + board.vias().iter().filter(|o| o.net == n).count()
        + board
            .fills()
            .iter()
            .filter(|o| o.net == n && o.component.is_none())
            .count()
        + board
            .regions()
            .iter()
            .filter(|o| o.net == n && o.component.is_none())
            .count()
        + board.polygons().iter().filter(|o| o.net == n).count()
}

/// The board components that stand for components of the design, as Update PCB and the comparison match them: by link,
/// by the part's own id, then by designator. Pairs of (board component, index in [`Netlist::components`]).
pub fn component_pairs(design: &Netlist, board: &Board) -> Vec<(ComponentId, usize)> {
    match_components(&design.components, board).0
}

/// Match board components with design components: (pairs, pairs that need a new link).
fn match_components(
    design: &[CompiledComponent],
    board: &Board,
) -> (Vec<(ComponentId, usize)>, HashSet<ComponentId>) {
    let mut pairs: Vec<(ComponentId, usize)> = Vec::new();
    let mut relink: HashSet<ComponentId> = HashSet::new();
    let mut d_used: Vec<bool> = vec![false; design.len()];
    let mut b_used: HashSet<ComponentId> = HashSet::new();
    // 1. by link. A path whose last segment is empty – a schematic part without a unique id of its own (placed by
    // a tool that gives none) – identifies nothing: such parts are matched by designator (step 3)
    let mut by_uid: HashMap<&str, usize> = HashMap::new();
    for (i, c) in design.iter().enumerate() {
        for u in &c.uid_paths {
            if !last_segment(u).is_empty() {
                by_uid.entry(u.as_str()).or_insert(i);
            }
        }
    }
    for c in board.components().iter() {
        let Some(uid) = c
            .source
            .as_ref()
            .map(|s| s.unique_id.as_str())
            .filter(|u| !last_segment(u).is_empty())
        else {
            continue;
        };
        if let Some(&i) = by_uid.get(uid) {
            if !d_used[i] {
                d_used[i] = true;
                b_used.insert(c.id);
                pairs.push((c.id, i));
            }
        }
    }
    // 2. by the part's own id (last segment), when it names exactly one free design component
    let mut by_last: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, c) in design.iter().enumerate() {
        if d_used[i] {
            continue;
        }
        for u in &c.uid_paths {
            let l = last_segment(u);
            if !l.is_empty() {
                let v = by_last.entry(l).or_default();
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
    }
    for c in board.components().iter() {
        if b_used.contains(&c.id) {
            continue;
        }
        let Some(uid) = c
            .source
            .as_ref()
            .map(|s| s.unique_id.as_str())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(v) = by_last.get(last_segment(uid)) {
            if let [i] = v[..] {
                if !d_used[i] {
                    d_used[i] = true;
                    b_used.insert(c.id);
                    pairs.push((c.id, i));
                    relink.insert(c.id);
                }
            }
        }
    }
    // 3. leftovers by designator (board designator, else the sheet designator the board component keeps)
    let mut by_des: HashMap<&str, usize> = HashMap::new();
    for (i, c) in design.iter().enumerate() {
        if !d_used[i] {
            by_des.entry(c.designator.as_str()).or_insert(i);
        }
    }
    for c in board.components().iter() {
        if b_used.contains(&c.id) || c.designator.is_empty() {
            continue;
        }
        let hit = by_des
            .get(c.designator.as_str())
            .or_else(|| by_des.get(board_source_designator(c)))
            .copied();
        if let Some(i) = hit {
            if !d_used[i] {
                d_used[i] = true;
                b_used.insert(c.id);
                pairs.push((c.id, i));
                // the link is updated unless the board component carries exactly this one already (parts without
                // a unique id: the same id-less path on both sides – nothing to update, and the row would come
                // back at every comparison)
                let same = c
                    .source
                    .as_ref()
                    .is_some_and(|s| s.unique_id == design[i].uid_path);
                if !same {
                    relink.insert(c.id);
                }
            }
        }
    }
    (pairs, relink)
}

/// Compare the design with the board.
pub fn diff(design: &Netlist, board: &Board, opts: &SyncOptions) -> ChangeList {
    let dc = &design.components;
    let (pairs, relink) = match_components(dc, board);
    let d_of: HashMap<ComponentId, usize> = pairs.iter().copied().collect();
    let b_of: HashMap<usize, ComponentId> = pairs.iter().map(|(b, d)| (*d, *b)).collect();

    let mut kinds: Vec<(ChangeKind, Option<Probe>)> = Vec::new();
    let sheet_probe = |i: usize| -> Option<Probe> {
        let c = &dc[i];
        Some(Probe::Sheet(
            c.doc.clone(),
            c.objects
                .iter()
                .filter(|(d, _)| *d == c.doc)
                .map(|(_, o)| *o)
                .collect(),
        ))
    };

    // --- components ---------------------------------------------------------------------------------------------
    for (i, c) in dc.iter().enumerate() {
        if !b_of.contains_key(&i) {
            kinds.push((
                ChangeKind::AddComponent {
                    component: i,
                    designator: c.designator.clone(),
                    footprint: c.footprint.clone(),
                },
                sheet_probe(i),
            ));
        }
    }
    let mut removed: HashSet<ComponentId> = HashSet::new();
    let mut linked = 0usize;
    for c in board.components().iter() {
        let has_link = c.source.as_ref().is_some_and(|s| !s.unique_id.is_empty());
        if has_link {
            linked += 1;
        }
        match d_of.get(&c.id) {
            Some(&i) => {
                let d = &dc[i];
                if relink.contains(&c.id) {
                    kinds.push((
                        ChangeKind::UpdateLink {
                            board: c.id,
                            component: i,
                            designator: d.designator.clone(),
                            uid_path: d.uid_path.clone(),
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
                if !d.footprint.is_empty() && d.footprint != c.footprint {
                    kinds.push((
                        ChangeKind::ChangeFootprint {
                            board: c.id,
                            component: i,
                            designator: d.designator.clone(),
                            from: c.footprint.clone(),
                            to: d.footprint.clone(),
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
                if d.designator != c.designator {
                    kinds.push((
                        ChangeKind::ChangeDesignator {
                            board: c.id,
                            from: c.designator.clone(),
                            to: d.designator.clone(),
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
                // comments compare without regard to case: 21 of the 24 comment differences between the corpus
                // boards and their schematics are of case only (UNVERIFIED that the reference tool ignores case –
                // it is what keeps those long-lived projects free of rows)
                // … and without regard to blanks around them: a part without a comment is placed with a one-blank
                // comment string (a board file keeps no empty string as a component's comment)
                let differs = if opts.comment_exact() {
                    d.comment != c.comment
                } else {
                    d.comment.trim().to_lowercase() != c.comment.trim().to_lowercase()
                };
                if differs {
                    kinds.push((
                        ChangeKind::ChangeComment {
                            board: c.id,
                            designator: d.designator.clone(),
                            from: c.comment.clone(),
                            to: d.comment.clone(),
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
                // parameters (Q-054 phase 6): only where the board keeps a list for the component
                if let Some(ch) = c
                    .user_parameters
                    .as_ref()
                    .and_then(|list| crate::params::compare(&d.parameters, list))
                {
                    kinds.push((
                        ChangeKind::ChangeParameters {
                            board: c.id,
                            designator: d.designator.clone(),
                            summary: ch.summary(),
                            set: ch.set,
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
            }
            None => {
                let no_pads = board.pads_of(c.id).next().is_none();
                let art = matches!(c.kind, ComponentKind::Mechanical | ComponentKind::Graphical);
                if !has_link && (no_pads || art) {
                    continue; // title blocks, logos, fiducial art: never proposed
                }
                removed.insert(c.id);
                // its pins leave their nets first (own rows, like every other pin change)
                let mut on: BTreeSet<(String, NetId)> = BTreeSet::new();
                for p in board.pads_of(c.id) {
                    if let Some(n) = p.net {
                        on.insert((p.name.clone(), n));
                    }
                }
                for (pad, n) in on {
                    kinds.push((
                        ChangeKind::RemovePinFromNet {
                            pin: (c.designator.clone(), pad),
                            net: board.net(n).map(|x| x.name.clone()).unwrap_or_default(),
                            board: c.id,
                            net_id: n,
                        },
                        Some(Probe::BoardComponent(c.id)),
                    ));
                }
                kinds.push((
                    ChangeKind::RemoveComponent {
                        board: c.id,
                        designator: c.designator.clone(),
                    },
                    Some(Probe::BoardComponent(c.id)),
                ));
            }
        }
    }

    // --- nets ---------------------------------------------------------------------------------------------------
    // members by (design component index, pin): board side from the pads of matched components
    type Member = (usize, String);
    let mut board_members: BTreeMap<NetId, BTreeSet<Member>> = BTreeMap::new();
    // every pad's (member, net) of matched components, pads by name
    let mut pad_nets: BTreeMap<Member, Vec<Option<NetId>>> = BTreeMap::new();
    for (b, i) in &pairs {
        for p in board.pads_of(*b) {
            pad_nets
                .entry((*i, p.name.clone()))
                .or_default()
                .push(p.net);
            if let Some(n) = p.net {
                board_members
                    .entry(n)
                    .or_default()
                    .insert((*i, p.name.clone()));
            }
        }
    }
    let mut design_members: BTreeMap<&str, BTreeSet<Member>> = BTreeMap::new();
    let mut design_nets: BTreeSet<&str> = BTreeSet::new();
    for (i, c) in dc.iter().enumerate() {
        for (pin, net) in &c.pins {
            if let Some(n) = net {
                design_nets.insert(n.as_str());
                if b_of.contains_key(&i) {
                    design_members
                        .entry(n.as_str())
                        .or_default()
                        .insert((i, pin.clone()));
                }
            }
        }
    }
    // candidates by overlap
    let mut net_of_member: HashMap<&Member, &str> = HashMap::new();
    for (n, ms) in &design_members {
        for m in ms {
            net_of_member.insert(m, n);
        }
    }
    let mut cands: Vec<(f64, bool, NetId, &str)> = Vec::new();
    for (bn, ms) in &board_members {
        let mut common: BTreeMap<&str, usize> = BTreeMap::new();
        for m in ms {
            if let Some(dn) = net_of_member.get(m) {
                *common.entry(dn).or_default() += 1;
            }
        }
        let bname = board.net(*bn).map(|n| n.name.as_str()).unwrap_or("");
        for (dn, k) in common {
            let all = ms.len() + design_members[dn].len() - k;
            let j = k as f64 / all as f64;
            if j >= opts.net_match && k >= opts.min_members {
                cands.push((j, dn == bname, *bn, dn));
            }
        }
    }
    cands.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(b.3))
    });
    let mut pair_b: BTreeMap<NetId, &str> = BTreeMap::new();
    let mut pair_d: BTreeMap<&str, NetId> = BTreeMap::new();
    // pairs matched by hand (Q-104 Match Nets window) come first
    for (dn, bname) in &opts.net_pairs {
        let Some(dn) = design_nets.get(dn.as_str()).copied() else {
            continue;
        };
        let Some(bn) = board.nets().iter().find(|n| n.name == *bname).map(|n| n.id) else {
            continue;
        };
        if !pair_b.contains_key(&bn) && !pair_d.contains_key(dn) {
            pair_b.insert(bn, dn);
            pair_d.insert(dn, bn);
        }
    }
    let by_hand: BTreeSet<NetId> = pair_b.keys().copied().collect();
    for (_, _, bn, dn) in cands {
        if !pair_b.contains_key(&bn) && !pair_d.contains_key(dn) {
            pair_b.insert(bn, dn);
            pair_d.insert(dn, bn);
        }
    }
    // two nets that exchange their names only because pins of one component were swapped keep them
    let renames = opts
        .project
        .levels
        .eco_on(crate::options::ECO_CHANGE_NET_NAME);
    let swapped = crate::net_renames::pin_swaps(
        board,
        &pair_b,
        &by_hand,
        &board_members,
        &design_members,
        renames,
        !opts.eco_filter,
    );
    for (a, b) in swapped {
        for x in [a, b] {
            if let Some(dn) = pair_b.remove(&x) {
                pair_d.remove(dn);
            }
        }
        for x in [a, b] {
            if let Some(dn) = board.net(x).and_then(|n| design_nets.get(n.name.as_str())) {
                pair_b.insert(x, dn);
                pair_d.insert(dn, x);
            }
        }
    }
    // leftovers by name (unless Use Name Matching is Never)
    for n in board.nets().iter() {
        if !opts.use_name || pair_b.contains_key(&n.id) {
            continue;
        }
        if let Some(dn) = design_nets.get(n.name.as_str()) {
            if !pair_d.contains_key(dn) {
                pair_b.insert(n.id, dn);
                pair_d.insert(dn, n.id);
            }
        }
    }
    for dn in &design_nets {
        if !pair_d.contains_key(dn) {
            kinds.push((
                ChangeKind::AddNet {
                    name: dn.to_string(),
                },
                None,
            ));
        }
    }
    for (bn, dn) in &pair_b {
        let from = board.net(*bn).map(|n| n.name.clone()).unwrap_or_default();
        if from != *dn {
            kinds.push((
                ChangeKind::ChangeNetName {
                    board: *bn,
                    from,
                    to: dn.to_string(),
                },
                Some(Probe::BoardNet(*bn)),
            ));
        }
    }
    // pins: what every pad name of a matched component should carry
    let mut pins_left: BTreeMap<NetId, usize> = BTreeMap::new();
    for p in board.pads().iter() {
        if let Some(n) = p.net {
            if !p.component.is_some_and(|c| removed.contains(&c)) {
                *pins_left.entry(n).or_default() += 1;
            }
        }
    }
    for (i, c) in dc.iter().enumerate() {
        let on_board = b_of.contains_key(&i);
        let mut seen: HashSet<&str> = HashSet::new();
        for (pin, want) in &c.pins {
            if !seen.insert(pin.as_str()) {
                continue;
            }
            let key = (i, pin.clone());
            let have: &[Option<NetId>] = pad_nets.get(&key).map(Vec::as_slice).unwrap_or(&[]);
            // board nets on the pads of that name which are not the wanted one
            let mut wrong: Vec<NetId> = Vec::new();
            let mut missing = !on_board || have.is_empty();
            for h in have {
                match (h, want) {
                    (Some(bn), Some(w)) if pair_b.get(bn).copied() == Some(w.as_str()) => {}
                    (Some(bn), _) => {
                        if !wrong.contains(bn) {
                            wrong.push(*bn);
                        }
                        missing = true;
                    }
                    (None, _) => missing = true,
                }
            }
            for bn in wrong {
                let Some(b) = b_of.get(&i) else { continue };
                let k = have.iter().filter(|h| **h == Some(bn)).count();
                let left = pins_left.entry(bn).or_default();
                *left = left.saturating_sub(k);
                kinds.push((
                    ChangeKind::RemovePinFromNet {
                        pin: (c.designator.clone(), pin.clone()),
                        net: board.net(bn).map(|n| n.name.clone()).unwrap_or_default(),
                        board: *b,
                        net_id: bn,
                    },
                    Some(Probe::BoardComponent(*b)),
                ));
            }
            if let (true, Some(w)) = (missing, want) {
                kinds.push((
                    ChangeKind::AddPinToNet {
                        pin: (c.designator.clone(), pin.clone()),
                        net: w.clone(),
                        board: b_of.get(&i).copied(),
                    },
                    sheet_probe(i),
                ));
            }
        }
        // pads the design has no pin for keep no net
        if let Some(b) = b_of.get(&i) {
            let mut extra: BTreeMap<(String, NetId), usize> = BTreeMap::new();
            for p in board.pads_of(*b) {
                if let Some(n) = p.net {
                    if !c.pins.iter().any(|(pin, _)| *pin == p.name) {
                        *extra.entry((p.name.clone(), n)).or_default() += 1;
                    }
                }
            }
            for ((pad, bn), k) in extra {
                let left = pins_left.entry(bn).or_default();
                *left = left.saturating_sub(k);
                kinds.push((
                    ChangeKind::RemovePinFromNet {
                        pin: (c.designator.clone(), pad),
                        net: board.net(bn).map(|n| n.name.clone()).unwrap_or_default(),
                        board: *b,
                        net_id: bn,
                    },
                    Some(Probe::BoardComponent(*b)),
                ));
            }
        }
    }
    // board nets the design does not know and that keep no pin
    for n in board.nets().iter() {
        if pair_b.contains_key(&n.id) {
            continue;
        }
        if pins_left.get(&n.id).copied().unwrap_or(0) == 0 {
            kinds.push((
                ChangeKind::RemoveNet {
                    board: n.id,
                    name: n.name.clone(),
                    free: free_copper(board, n.id),
                },
                Some(Probe::BoardNet(n.id)),
            ));
        }
    }

    // --- classes and differential pairs (Q-054) -----------------------------------------------------------------
    class_rows(design, board, &mut kinds);
    rule_rows(design, board, &mut kinds);
    // ECO Generation (Q-104): ignored modification types never reach the list
    let left_out = if opts.eco_filter {
        crate::net_renames::leave_out(&mut kinds, opts)
    } else {
        BTreeMap::new()
    };

    // --- order, ids, dependencies -------------------------------------------------------------------------------
    kinds.sort_by(|a, b| {
        a.0.group()
            .cmp(&b.0.group())
            .then_with(|| match (&a.0, &b.0) {
                // equally named rules stay in compile order: the later one gets the `_1` (Q-303, measured)
                (
                    ChangeKind::AddRule {
                        rule: x, name: n, ..
                    },
                    ChangeKind::AddRule {
                        rule: y, name: m, ..
                    },
                ) => natural(n, m).then_with(|| n.cmp(m)).then(x.cmp(y)),
                _ => natural(&a.0.object(), &b.0.object()),
            })
    });
    let mut list = ChangeList {
        changes: kinds
            .into_iter()
            .enumerate()
            .map(|(i, (kind, probe))| Change {
                id: i as u32 + 1,
                kind,
                enabled: true,
                depends_on: Vec::new(),
                check: None,
                done: None,
                probe,
            })
            .collect(),
        mass_removal: None,
        matched: pairs,
        left_out,
    };
    let mut add_comp: HashMap<String, u32> = HashMap::new();
    let mut add_net: HashMap<String, u32> = HashMap::new();
    let mut rename_to: HashMap<String, u32> = HashMap::new();
    let mut remove_pin: HashMap<NetId, Vec<u32>> = HashMap::new();
    let mut footprint_of: HashMap<String, u32> = HashMap::new();
    let mut rename_des: HashMap<String, u32> = HashMap::new();
    let mut add_class: HashMap<(ClassKind, String), u32> = HashMap::new();
    let mut add_pair: HashMap<String, u32> = HashMap::new();
    let mut remove_pair: HashMap<DiffPairId, u32> = HashMap::new();
    for c in &list.changes {
        match &c.kind {
            ChangeKind::ChangeDesignator { to, .. } => {
                rename_des.insert(to.clone(), c.id);
            }
            ChangeKind::AddClass { kind, name } => {
                add_class.insert((*kind, name.clone()), c.id);
            }
            ChangeKind::AddDiffPair { name, .. } => {
                add_pair.insert(name.clone(), c.id);
            }
            ChangeKind::RemoveDiffPair { board, .. } => {
                remove_pair.insert(*board, c.id);
            }
            ChangeKind::AddComponent { designator, .. } => {
                add_comp.insert(designator.clone(), c.id);
            }
            ChangeKind::ChangeFootprint { designator, .. } => {
                footprint_of.insert(designator.clone(), c.id);
            }
            ChangeKind::AddNet { name } => {
                add_net.insert(name.clone(), c.id);
            }
            ChangeKind::ChangeNetName { to, .. } => {
                rename_to.insert(to.clone(), c.id);
            }
            ChangeKind::RemovePinFromNet { net_id, .. } => {
                remove_pin.entry(*net_id).or_default().push(c.id);
            }
            _ => {}
        }
    }
    let board_pad_names: HashMap<usize, HashSet<&str>> = b_of
        .iter()
        .map(|(i, b)| (*i, board.pads_of(*b).map(|p| p.name.as_str()).collect()))
        .collect();
    let des_index: HashMap<&str, usize> = dc
        .iter()
        .enumerate()
        .map(|(i, c)| (c.designator.as_str(), i))
        .collect();
    for c in &mut list.changes {
        match &c.kind {
            ChangeKind::AddPinToNet { pin, net, .. } => {
                if let Some(id) = add_comp.get(&pin.0) {
                    c.depends_on.push(*id);
                }
                if let Some(id) = add_net.get(net).or_else(|| rename_to.get(net)) {
                    c.depends_on.push(*id);
                }
                // a pad that only the new footprint has
                if let Some(id) = footprint_of.get(&pin.0) {
                    let has = des_index
                        .get(pin.0.as_str())
                        .and_then(|i| board_pad_names.get(i))
                        .is_some_and(|s| s.contains(pin.1.as_str()));
                    if !has {
                        c.depends_on.push(*id);
                    }
                }
            }
            ChangeKind::RemoveNet { board: n, .. } => {
                if let Some(v) = remove_pin.get(n) {
                    c.depends_on.extend(v.iter().copied());
                }
                for p in board
                    .diff_pairs()
                    .iter()
                    .filter(|p| p.positive == *n || p.negative == *n)
                {
                    if let Some(id) = remove_pair.get(&p.id) {
                        c.depends_on.push(*id);
                    }
                }
            }
            ChangeKind::AddClassMember {
                kind,
                class,
                member,
            } => {
                if let Some(id) = add_class.get(&(*kind, class.clone())) {
                    c.depends_on.push(*id);
                }
                let dep = match kind {
                    ClassKind::Component => add_comp.get(member).or_else(|| rename_des.get(member)),
                    ClassKind::Net => add_net.get(member).or_else(|| rename_to.get(member)),
                    ClassKind::DiffPair => add_pair.get(member),
                };
                if let Some(id) = dep {
                    c.depends_on.push(*id);
                }
            }
            // the member is named as after its rename: without it another net could have that name
            ChangeKind::RemoveClassMember {
                kind: ClassKind::Net,
                member,
                ..
            } => c.depends_on.extend(rename_to.get(member)),
            ChangeKind::AddDiffPair {
                positive, negative, ..
            }
            | ChangeKind::ChangeDiffPair {
                positive, negative, ..
            } => {
                for n in [positive, negative] {
                    if let Some(id) = add_net.get(n).or_else(|| rename_to.get(n)) {
                        c.depends_on.push(*id);
                    }
                }
            }
            ChangeKind::AddRule { net, net_class, .. } => {
                let dep = match net_class {
                    Some(class) => add_class.get(&(ClassKind::Net, class.clone())),
                    None => add_net.get(net).or_else(|| rename_to.get(net)),
                };
                if let Some(id) = dep {
                    c.depends_on.push(*id);
                }
            }
            ChangeKind::AddRoom { class } => {
                if let Some(id) = add_class.get(&(ClassKind::Component, class.clone())) {
                    c.depends_on.push(*id);
                }
            }
            _ => {}
        }
    }
    let removals: Vec<u32> = list
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::RemoveComponent { .. }))
        .map(|c| c.id)
        .collect();
    // mass-removal guard
    if (!removals.is_empty()
        && (dc.is_empty() || removals.len() as f64 > opts.mass_removal * linked.max(1) as f64))
        || (dc.is_empty() && !list.changes.is_empty())
    {
        for c in &mut list.changes {
            // an empty design proposes to strip the whole board: its net removals open disabled too
            let net_removal = dc.is_empty()
                && matches!(
                    c.kind,
                    ChangeKind::RemoveNet { .. } | ChangeKind::RemovePinFromNet { .. }
                );
            if removals.contains(&c.id) || net_removal {
                c.enabled = false;
            }
        }
        list.mass_removal = Some((dc.len(), removals.len()));
    }
    list
}

/// `UNIQUEID` (upper case) of a board rule that a schematic defined (`DEFINEDBYLOGICALDOCUMENT=TRUE`).
pub(crate) fn schematic_uid(r: &tr_model::Rule) -> Option<String> {
    let defined = !r.is_derived()
        && r.param("DEFINEDBYLOGICALDOCUMENT")
            .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
    (defined && !r.unique_id.is_empty()).then(|| r.unique_id.to_ascii_uppercase())
}

/// The [`schematic_uid`]s of the board.
fn board_directive_uids(board: &Board) -> HashSet<String> {
    board.rules().iter().filter_map(schematic_uid).collect()
}

/// Scope text of a room for component class `class`.
pub(crate) fn room_scope(class: &str) -> String {
    format!("InComponentClass('{class}')")
}

/// Is the rule a room?
pub(crate) fn is_room(r: &tr_model::Rule) -> bool {
    !r.is_derived()
        && r.param("RULEKIND")
            .is_some_and(|k| k.eq_ignore_ascii_case("RoomDefinition"))
}

/// Does the board have a room with this scope?
fn board_has_room(board: &Board, class: &str) -> bool {
    let want = room_scope(class);
    board.rules().iter().any(|r| {
        is_room(r)
            && r.param("SCOPE1EXPRESSION")
                .is_some_and(|s| s.trim().eq_ignore_ascii_case(&want))
    })
}

/// Rows for the rules the directives carry and the rooms the project asks for (QUEUE Q-173).
fn rule_rows(design: &Netlist, board: &Board, kinds: &mut Vec<(ChangeKind, Option<Probe>)>) {
    let uids = board_directive_uids(board);
    for (i, r) in design.rules.iter().enumerate() {
        if !r.unique_id.is_empty() && uids.contains(&r.unique_id.to_ascii_uppercase()) {
            continue;
        }
        kinds.push((
            ChangeKind::AddRule {
                rule: i,
                name: r.name().to_string(),
                kind: r.kind().to_string(),
                net: r.net.clone(),
                net_class: r.net_class.clone(),
            },
            Some(Probe::Sheet(r.doc.clone(), vec![r.directive])),
        ));
    }
    for class in &design.rooms {
        if !board_has_room(board, class) {
            kinds.push((
                ChangeKind::AddRoom {
                    class: class.clone(),
                },
                None,
            ));
        }
    }
}

/// Key / value pairs of a factory record text.
fn record_pairs(text: &str) -> Vec<(String, String)> {
    text.split('|')
        .filter(|kv| !kv.is_empty())
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

/// The factory record and file ordinal of a rule kind (`RULEKIND` spelling).
fn factory_of(kind: &str) -> Result<(Vec<(String, String)>, u16), String> {
    let ty = tr_model::rule_types::RuleType::from_kind(kind);
    let info = ty
        .info()
        .ok_or_else(|| format!("rule kind {kind:?} is not known"))?;
    let text = tr_model::rule_factory::factory_record(info.ordinal)
        .filter(|t| tr_model::rule_factory::factory_kind(t) == info.kind)
        .ok_or_else(|| format!("rule kind {kind:?} has no measured record"))?;
    Ok((record_pairs(text), info.ordinal as u16))
}

/// Board record of a directive rule (QUEUE Q-173, N-056): the kind's factory record, the directive's own keys
/// (each must be a key of that record – D-106), scope `InNet('<net>')` or the net class of its bus, priority 1, its
/// UniqueID, defined by the schematic. `UNIT` (editor unit) stays out, as in the measured board record.
pub fn directive_rule_record(
    r: &crate::classes::DirectiveRule,
    net: &str,
) -> Result<(Vec<(String, String)>, u16), String> {
    use tr_model::rule_record::set_key;
    let (mut rec, ordinal) = factory_of(r.kind())?;
    for (k, v) in &r.keys {
        if k.eq_ignore_ascii_case("UNIT") || k.eq_ignore_ascii_case("RULEKIND") {
            continue;
        }
        if !rec.iter().any(|(x, _)| x.eq_ignore_ascii_case(k)) {
            return Err(format!(
                "key {k} of the directive's {} rule is not a key the board record has",
                r.kind()
            ));
        }
        set_key(&mut rec, k, v);
    }
    if r.name().trim().is_empty() {
        return Err("the directive's rule has no name".into());
    }
    let scope = crate::classes::rule_scope(net, r.net_class.as_deref());
    set_key(&mut rec, "SCOPE1EXPRESSION", &scope);
    set_key(&mut rec, "PRIORITY", "1");
    set_key(&mut rec, "UNIQUEID", &r.unique_id);
    set_key(&mut rec, "DEFINEDBYLOGICALDOCUMENT", "TRUE");
    Ok((rec, ordinal))
}

/// Board record of a sheet room (QUEUE Q-173, N-056): named like the class, `InComponentClass('<class>')`, priority
/// 1, a 2000×1000 mil rectangle at the origin (5 vertices, the last = the first) – as measured.
pub fn room_record(class: &str, unique_id: &str) -> Result<(Vec<(String, String)>, u16), String> {
    use tr_model::rule_record::set_key;
    // the catalogue lists Room Definition without a file spelling; its factory record is ordinal 22
    let text = tr_model::rule_factory::factory_record(22)
        .filter(|t| tr_model::rule_factory::factory_kind(t) == Some("RoomDefinition"))
        .ok_or("the room record is not measured")?;
    let (mut rec, ordinal) = (record_pairs(text), 22u16);
    set_key(&mut rec, "SCOPE1EXPRESSION", &room_scope(class));
    set_key(&mut rec, "SCOPE2EXPRESSION", "All");
    set_key(&mut rec, "NAME", class);
    set_key(&mut rec, "PRIORITY", "1");
    set_key(&mut rec, "UNIQUEID", unique_id);
    let corners = [(0, 0), (2000, 0), (2000, 1000), (0, 1000), (0, 0)];
    for (i, (x, y)) in corners.iter().enumerate() {
        let (kx, ky) = (format!("VX{i}"), format!("VY{i}"));
        if !rec.iter().any(|(k, _)| *k == kx) || !rec.iter().any(|(k, _)| *k == ky) {
            return Err(format!("the room record has no vertex {i}"));
        }
        set_key(&mut rec, &kx, &format!("{x}mil"));
        set_key(&mut rec, &ky, &format!("{y}mil"));
    }
    Ok((rec, ordinal))
}

/// A `UNIQUEID` no rule of the board has: 8 capital letters derived from `seed` (deterministic – the sync is pure).
fn free_rule_uid(board: &Board, seed: &str) -> String {
    let taken: HashSet<String> = board
        .rules()
        .iter()
        .map(|r| r.unique_id.to_ascii_uppercase())
        .collect();
    let mut x: u64 = 0xCBF2_9CE4_8422_2325;
    for b in seed.bytes() {
        x = (x ^ b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    loop {
        x |= 1;
        let uid: String = (0..8)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (b'A' + (x % 26) as u8) as char
            })
            .collect();
        if !taken.contains(&uid) {
            return uid;
        }
    }
}

/// The name a directive's rule gets on the board (QUEUE Q-303): its own, or – when another rule of a directive has it –
/// the first free `<name>_<n>`. The other rule may be one whose directive is gone (Update PCB removes no rule).
/// `Err`: the name belongs to a rule no schematic defined.
fn free_rule_name(board: &Board, r: &crate::classes::DirectiveRule) -> Result<String, String> {
    let holder = |name: &str| {
        board
            .rules()
            .iter()
            .find(|x| !x.is_derived() && x.name == name)
    };
    let name = r.name();
    let Some(h) = holder(name) else {
        return Ok(name.to_string());
    };
    if r.unique_id.is_empty() || schematic_uid(h).is_none() {
        return Err(format!("a rule named {name} exists already"));
    }
    let mut n = 1usize;
    while holder(&format!("{name}_{n}")).is_some() {
        n += 1;
    }
    Ok(format!("{name}_{n}"))
}

/// Add a rule record at priority 1 of its kind; the kind's other rules keep their order below it.
fn add_first_rule(b: &mut tr_model::BoardBuilder, rec: Vec<(String, String)>, ordinal: u16) {
    let id = b.add_rule_record(Some(ordinal), rec);
    let Some(ty) = b.board().rules().get(id).map(|r| r.rule_type()) else {
        return;
    };
    let mut order: Vec<tr_model::RuleId> = b
        .board()
        .rules_of_type(&ty)
        .iter()
        .map(|r| r.id)
        .filter(|x| *x != id)
        .collect();
    order.insert(0, id);
    b.set_rule_priorities(&order);
}

/// A class of the board the editor may change: not one the reference tool keeps itself.
fn user_class_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('<') && !name.starts_with("All ")
}

/// Rows that bring the board's classes and differential pairs in line with [`Netlist::classes`] (QUEUE Q-054).
/// `kinds` holds the component and net rows already: members are compared as they will be named after them.
fn class_rows(design: &Netlist, board: &Board, kinds: &mut Vec<(ChangeKind, Option<Probe>)>) {
    let dcl = &design.classes;
    if dcl.is_empty() {
        return;
    }
    // names after the rows already in the list
    let mut des_to: HashMap<ComponentId, String> = HashMap::new();
    let mut net_to: HashMap<NetId, String> = HashMap::new();
    let mut net_gone: HashSet<NetId> = HashSet::new();
    for (k, _) in kinds.iter() {
        match k {
            ChangeKind::ChangeDesignator { board, to, .. } => {
                des_to.insert(*board, to.clone());
            }
            ChangeKind::ChangeNetName { board, to, .. } => {
                net_to.insert(*board, to.clone());
            }
            ChangeKind::RemoveNet { board, .. } => {
                net_gone.insert(*board);
            }
            _ => {}
        }
    }
    let des_after: HashMap<&str, &str> = board
        .components()
        .iter()
        .filter_map(|c| {
            des_to
                .get(&c.id)
                .map(|t| (c.designator.as_str(), t.as_str()))
        })
        .collect();
    // designators of the board's components as they will be
    let des_live: HashSet<&str> = board
        .components()
        .iter()
        .map(|c| {
            des_to
                .get(&c.id)
                .map(String::as_str)
                .unwrap_or(c.designator.as_str())
        })
        .collect();
    let net_name = |n: NetId| -> Option<String> {
        net_to
            .get(&n)
            .cloned()
            .or_else(|| board.net(n).map(|x| x.name.clone()))
    };
    let probe = |sources: &[(String, tr_model::sch::SchId)]| -> Option<Probe> {
        let (doc, _) = sources.first()?;
        Some(Probe::Sheet(
            doc.clone(),
            sources
                .iter()
                .filter(|(d, _)| d == doc)
                .map(|(_, o)| *o)
                .collect(),
        ))
    };
    // `have` = the members the board's class lists; `live` = which of them name an object of the board. A member
    // that names nothing (on the corpus boards 5 designators in sheet classes belong to no component) is not a
    // difference: there is nothing on the board to take out of the class.
    let members = |kind: ClassKind,
                   c: &crate::classes::DesignClass,
                   have: Option<Vec<String>>,
                   live: &dyn Fn(&str) -> bool,
                   kinds: &mut Vec<(ChangeKind, Option<Probe>)>| {
        if have.is_none() {
            kinds.push((
                ChangeKind::AddClass {
                    kind,
                    name: c.name.clone(),
                },
                probe(&c.sources),
            ));
        }
        let have = have.unwrap_or_default();
        for m in c.members.iter().filter(|m| !have.contains(m)) {
            kinds.push((
                ChangeKind::AddClassMember {
                    kind,
                    class: c.name.clone(),
                    member: m.clone(),
                },
                probe(&c.sources),
            ));
        }
        for m in have.iter().filter(|m| !c.members.contains(m) && live(m)) {
            kinds.push((
                ChangeKind::RemoveClassMember {
                    kind,
                    class: c.name.clone(),
                    member: m.clone(),
                },
                probe(&c.sources),
            ));
        }
    };
    // component classes
    for c in dcl
        .component_classes
        .iter()
        .filter(|c| user_class_name(&c.name))
    {
        let on_board = board.component_classes().iter().find(|b| b.name == c.name);
        if on_board.is_some_and(|b| b.auto) {
            continue;
        }
        let have = on_board.map(|b| {
            b.members
                .iter()
                .map(|m| des_after.get(m.as_str()).copied().unwrap_or(m).to_string())
                .collect()
        });
        members(
            ClassKind::Component,
            c,
            have,
            &|m| des_live.contains(m),
            kinds,
        );
    }
    // net classes
    for c in dcl.net_classes.iter().filter(|c| user_class_name(&c.name)) {
        let have = board
            .net_classes()
            .iter()
            .find(|b| b.name == c.name)
            .map(|b| {
                b.nets
                    .iter()
                    .filter(|n| !net_gone.contains(n))
                    .filter_map(|n| net_name(*n))
                    .collect()
            });
        members(ClassKind::Net, c, have, &|_| true, kinds);
    }
    // differential pairs: by nets, then by name
    let mut pair_name: HashMap<&str, String> = HashMap::new(); // design pair → its name on the board
    let mut taken: HashSet<DiffPairId> = HashSet::new();
    for p in &dcl.diff_pairs {
        let same_nets = board.diff_pairs().iter().find(|b| {
            !taken.contains(&b.id)
                && net_name(b.positive).as_deref() == Some(p.positive.as_str())
                && net_name(b.negative).as_deref() == Some(p.negative.as_str())
        });
        if let Some(b) = same_nets {
            taken.insert(b.id);
            pair_name.insert(&p.name, b.name.clone());
            continue;
        }
        match board
            .diff_pairs()
            .iter()
            .find(|b| !taken.contains(&b.id) && b.name == p.name)
        {
            Some(b) => {
                taken.insert(b.id);
                kinds.push((
                    ChangeKind::ChangeDiffPair {
                        board: b.id,
                        name: p.name.clone(),
                        positive: p.positive.clone(),
                        negative: p.negative.clone(),
                    },
                    probe(&p.sources),
                ));
            }
            None => kinds.push((
                ChangeKind::AddDiffPair {
                    name: p.name.clone(),
                    positive: p.positive.clone(),
                    negative: p.negative.clone(),
                },
                probe(&p.sources),
            )),
        }
        pair_name.insert(&p.name, p.name.clone());
    }
    // a board pair that loses a net goes before the net
    let mut gone_pairs: HashSet<&str> = HashSet::new();
    for b in board.diff_pairs().iter() {
        if !taken.contains(&b.id)
            && (net_gone.contains(&b.positive) || net_gone.contains(&b.negative))
        {
            gone_pairs.insert(b.name.as_str());
            kinds.push((
                ChangeKind::RemoveDiffPair {
                    board: b.id,
                    name: b.name.clone(),
                },
                None,
            ));
        }
    }
    // differential pair classes (members = pair names as the board has them)
    for c in dcl
        .diff_pair_classes
        .iter()
        .filter(|c| user_class_name(&c.name))
    {
        let on_board = board.diff_pair_classes().iter().find(|b| b.name == c.name);
        if on_board.is_some_and(|b| b.auto) {
            continue;
        }
        let mut mapped = c.clone();
        mapped.members = c
            .members
            .iter()
            .map(|m| {
                pair_name
                    .get(m.as_str())
                    .cloned()
                    .unwrap_or_else(|| m.clone())
            })
            .collect();
        let have = on_board.map(|b| {
            b.members
                .iter()
                .filter(|m| !gone_pairs.contains(m.as_str()))
                .cloned()
                .collect()
        });
        members(
            ClassKind::DiffPair,
            &mapped,
            have,
            &|m| board.diff_pairs().iter().any(|p| p.name == m),
            kinds,
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Validate and Execute
// ---------------------------------------------------------------------------------------------------------------

/// A footprint ready to be placed: a component at the origin (top side, rotation 0) and its primitives.
#[derive(Debug, Clone)]
pub struct Footprint {
    pub component: tr_model::Component,
    pub parts: tr_model::ComponentParts,
    /// The library footprint's file records (`None`: taken from a component of the board) – kept with the placed
    /// component so the board's file writer can store it (`tr_model::FootprintRecords`).
    pub records: Option<std::sync::Arc<tr_model::FootprintRecords>>,
    /// The footprint brings its designator and comment strings itself (`TextRole::Designator` / `Comment` among
    /// `parts.texts`: a KiCad footprint's reference and value texts, whose place, layer and size belong to the
    /// library footprint) – the change order sets their texts and adds no strings of its own.
    pub own_texts: bool,
}

impl Footprint {
    /// [`Footprint::from_board`] that keeps the component's designator and comment strings as parts of the
    /// footprint ([`Footprint::own_texts`]).
    pub fn from_board_with_texts(board: &Board, c: ComponentId) -> Option<Footprint> {
        Footprint::taken(board, c, true)
    }

    /// Take a footprint from a component that is on a board already: its primitives turned back to rotation 0 on
    /// the top side at the origin (the source of last resort – a board whose libraries are gone still takes a
    /// second part of a footprint it holds).
    pub fn from_board(board: &Board, c: ComponentId) -> Option<Footprint> {
        Footprint::taken(board, c, false)
    }

    fn taken(board: &Board, c: ComponentId, own_texts: bool) -> Option<Footprint> {
        let comp = board.component(c)?.clone();
        let mut b = tr_model::BoardBuilder::from_board(board.clone());
        if comp.side == tr_model::Side::Bottom {
            b.flip_component(c, comp.position.x);
        }
        let rot = b.board().component(c)?.rotation;
        if rot != 0.0 {
            b.rotate_component(c, comp.position, -rot);
        }
        b.translate(c, Point::new(-comp.position.x, -comp.position.y));
        let nb = b.build();
        let mut parts = nb.component_parts(c);
        // turned back from an angle that is no multiple of 90°, coordinates fall between the units a board file
        // stores: rounded, as a file writer rounds a turned component
        // (a footprint with its own strings comes from a format with another grid – it stays as it was read)
        if !own_texts {
            on_file_units(&mut parts);
        }
        // the designator / comment strings belong to the placed component, not to the footprint
        if !own_texts {
            parts
                .texts
                .retain(|t| t.role == tr_model::TextRole::Free || t.text.starts_with('.'));
        }
        for p in &mut parts.pads {
            p.net = None;
        }
        for t in &mut parts.tracks {
            t.net = None;
        }
        for a in &mut parts.arcs {
            a.net = None;
        }
        for f in &mut parts.fills {
            f.net = None;
        }
        for r in &mut parts.regions {
            r.net = None;
        }
        for v in &mut parts.vias {
            v.net = None;
        }
        let mut component = nb.component(c)?.clone();
        component.source = None;
        component.parameters.remove("SourceDesignator");
        component.locked = false;
        Some(Footprint {
            component,
            parts,
            // a component placed from a library earlier in this session passes its records on
            records: board.footprint_records(c).cloned(),
            own_texts,
        })
    }
    /// Box around the footprint's pads, tracks and arcs (what the placement packs by).
    pub fn bbox(&self) -> tr_model::Rect {
        let mut r = tr_model::Rect::EMPTY;
        for p in &self.parts.pads {
            r = r.union(p.bbox());
        }
        for t in &self.parts.tracks {
            r = r.union(t.bbox());
        }
        for a in &self.parts.arcs {
            r = r.union(a.bbox());
        }
        for v in &self.parts.vias {
            r = r.union(v.bbox());
        }
        if r.is_empty() {
            r = tr_model::Rect::new(Point::ORIGIN, Point::ORIGIN);
        }
        r
    }
}

/// A length rounded to the unit the board file stores ([`tr_model::units::file_len`]: 1e-4 mil for a PcbDoc, 1 nm for
/// a KiCad board).
fn file_unit(v: Coord) -> Coord {
    tr_model::units::file_len(v)
}

/// Every coordinate of `p` rounded to the unit board files store.
fn on_file_units(p: &mut tr_model::ComponentParts) {
    let g = |q: Point| Point::new(file_unit(q.x), file_unit(q.y));
    let gc = |k: &mut tr_model::shape::Contour| {
        for v in &mut k.vertices {
            v.p = g(v.p);
            if let Some(a) = v.arc.as_mut() {
                a.center = g(a.center);
            }
        }
    };
    for x in &mut p.pads {
        x.position = g(x.position);
    }
    for x in &mut p.tracks {
        (x.start, x.end) = (g(x.start), g(x.end));
    }
    for x in &mut p.arcs {
        x.center = g(x.center);
    }
    for x in &mut p.fills {
        (x.corner1, x.corner2) = (g(x.corner1), g(x.corner2));
    }
    for x in &mut p.regions {
        gc(&mut x.shape.outer);
        for h in &mut x.shape.holes {
            gc(h);
        }
    }
    for x in &mut p.texts {
        x.position = g(x.position);
    }
    for x in &mut p.bodies {
        x.position = g(x.position);
        gc(&mut x.outline);
    }
    for x in &mut p.vias {
        x.position = g(x.position);
    }
}

/// Where footprints come from and what the board's file can take.
pub trait FootprintSource {
    /// Footprint `name`; `library` = the library the schematic model names (may be empty). `Err` = a sentence that
    /// names the footprint and where it was looked for.
    fn find(&self, name: &str, library: &str) -> Result<Footprint, String>;
    /// [`FootprintSource::find`] for a footprint that will carry `designator` and `comment`: a source whose
    /// footprints bring their own strings ([`Footprint::own_texts`]) and place a string by what it says hands the
    /// footprint out with these strings in place. The default asks [`FootprintSource::find`].
    fn find_for(
        &self,
        name: &str,
        library: &str,
        _designator: &str,
        _comment: &str,
    ) -> Result<Footprint, String> {
        self.find(name, library)
    }
    /// Can this change be saved into the board's file by this version? `Err` = the reason; the row then fails
    /// Validate instead of the later save.
    fn can_save(&self, _kind: &ChangeKind) -> Result<(), String> {
        Ok(())
    }
}

/// How added components are laid out beside the board.
#[derive(Debug, Clone)]
pub struct Placement {
    /// Sheet documents in project order – added components are grouped by their sheet in this order (sheets not
    /// listed follow in name order).
    pub sheet_order: Vec<String>,
    /// Gap between the board outline and the first column, and between rows of different sheets.
    pub gap: Coord,
    /// Space between two footprints.
    pub spacing: Coord,
    /// Placement grid.
    pub grid: Coord,
    /// Height and line width of the designator / comment strings of an added component.
    pub text_height: Coord,
    pub text_width: Coord,
    /// The board's file keeps a parameter list per component (QUEUE Q-054 phase 6): a component the list adds gets
    /// the list of its sheet component also when no board component has one yet (the first transfer to an empty
    /// board). `false`: only on a board where a component already has a list.
    pub parameter_lists: bool,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            sheet_order: Vec::new(),
            gap: tr_model::mm(5.0),
            spacing: tr_model::mm(2.0),
            grid: tr_model::mm(0.1),
            text_height: tr_model::mil(60.0),
            text_width: tr_model::mil(10.0),
            parameter_lists: false,
        }
    }
}

struct Cursor {
    x0: Coord,
    x: Coord,
    y: Coord,
    row_h: Coord,
    max_w: Coord,
    sheet: Option<String>,
}

impl Cursor {
    fn new(board: &Board, pl: &Placement) -> Cursor {
        let bb = board.outline().bbox();
        let (x0, y, w) = if bb.is_empty() {
            (0, 0, tr_model::mm(100.0))
        } else {
            (
                bb.max.x + pl.gap,
                bb.max.y,
                (bb.max.x - bb.min.x).max(tr_model::mm(60.0)),
            )
        };
        Cursor {
            x0,
            x: x0,
            y,
            row_h: 0,
            max_w: w,
            sheet: None,
        }
    }
    /// Reference point for a footprint with box `bb` (relative to its reference point) of sheet `sheet`.
    fn next(&mut self, bb: tr_model::Rect, sheet: &str, pl: &Placement) -> Point {
        let (w, h) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
        let new_sheet = self.sheet.as_deref().is_some_and(|s| s != sheet);
        if new_sheet || (self.x > self.x0 && self.x + w > self.x0 + self.max_w) {
            self.y -= self.row_h + if new_sheet { pl.gap } else { pl.spacing };
            self.x = self.x0;
            self.row_h = 0;
        }
        self.sheet = Some(sheet.to_string());
        let snap = |v: Coord| {
            if pl.grid > 0 {
                (v as f64 / pl.grid as f64).round() as Coord * pl.grid
            } else {
                v
            }
        };
        // the box's top left corner goes to (x, y); a board file stores whole units of 1e-4 mil, so the grid point
        // is rounded to them (0.1 mm is not a whole number of those units)
        let p = Point::new(
            file_unit(snap(self.x - bb.min.x)),
            file_unit(snap(self.y - bb.max.y)),
        );
        self.x += w + pl.spacing;
        self.row_h = self.row_h.max(h);
        p
    }
}

/// The board component a row means now (a footprint change replaces the component object).
fn now(remap: &HashMap<ComponentId, ComponentId>, c: ComponentId) -> ComponentId {
    remap.get(&c).copied().unwrap_or(c)
}

fn set_designator(b: &mut tr_model::BoardBuilder, c: ComponentId, text: &str, sheet: &str) {
    let ids: Vec<tr_model::TextId> = b
        .board()
        .texts()
        .iter()
        .filter(|t| {
            t.component == Some(c)
                && t.role == tr_model::TextRole::Designator
                && !t.text.starts_with('.')
        })
        .map(|t| t.id)
        .collect();
    for id in ids {
        if let Some(t) = b.text_mut(id) {
            t.text = text.to_string();
        }
    }
    if let Some(cm) = b.component_mut(c) {
        cm.designator = text.to_string();
        if sheet != text {
            cm.parameters
                .insert("SourceDesignator".into(), sheet.to_string());
        } else {
            cm.parameters.remove("SourceDesignator");
        }
    }
}

fn set_comment(b: &mut tr_model::BoardBuilder, c: ComponentId, text: &str) {
    let ids: Vec<tr_model::TextId> = b
        .board()
        .texts()
        .iter()
        .filter(|t| {
            t.component == Some(c)
                && t.role == tr_model::TextRole::Comment
                && !t.text.starts_with('.')
        })
        .map(|t| t.id)
        .collect();
    for id in ids {
        if let Some(t) = b.text_mut(id) {
            t.text = text.to_string();
        }
    }
    if let Some(cm) = b.component_mut(c) {
        cm.comment = text.to_string();
    }
}

/// Give the board component the design component's unique id path. Only the link changes: the library names,
/// library reference and description of the record stay as the board has them (they belong to the footprint and to
/// the BOM, not to the link).
fn set_link(b: &mut tr_model::BoardBuilder, c: ComponentId, d: &CompiledComponent) {
    if let Some(cm) = b.component_mut(c) {
        let mut s = cm.source.clone().unwrap_or_default();
        s.unique_id = d.uid_path.clone();
        cm.source = Some(s);
    }
}

/// Place footprint `fp` as design component `d` with its reference point at `at`; designator and comment strings
/// above the footprint (the comment hidden, as the reference tool places a part).
fn place(
    b: &mut tr_model::BoardBuilder,
    fp: &Footprint,
    d: &CompiledComponent,
    at: Point,
    pl: &Placement,
) -> ComponentId {
    let mut comp = fp.component.clone();
    comp.designator = d.designator.clone();
    // a board file keeps a component's comment as its comment string, and an empty string there means "no
    // comment string": a part without a comment gets one blank
    comp.comment = if d.comment.is_empty() && !fp.own_texts {
        " ".into()
    } else {
        d.comment.clone()
    };
    comp.footprint = d.footprint.clone();
    comp.library = d.footprint_library.clone();
    comp.kind = d.kind;
    comp.position = Point::ORIGIN;
    comp.rotation = 0.0;
    comp.side = tr_model::Side::Top;
    comp.locked = false;
    comp.parameters.remove("SourceDesignator");
    // Q-054 phase 6: on a board that keeps parameter lists the new component gets the list of its sheet component
    // (a footprint copied from another component of the board would carry that component's parameters)
    comp.user_parameters = (pl.parameter_lists
        || b.board()
            .components()
            .iter()
            .any(|c| c.user_parameters.is_some()))
    .then(|| crate::params::transferred(&d.parameters));
    if !d.description.is_empty() {
        comp.parameters
            .insert("Description".into(), d.description.clone());
    }
    if !d.lib_reference.is_empty() {
        comp.parameters
            .insert("LibReference".into(), d.lib_reference.clone());
    }
    if d.source_designator != d.designator {
        comp.parameters
            .insert("SourceDesignator".into(), d.source_designator.clone());
    }
    comp.source = None;
    let id = b.add_component_copy(&comp, &fp.parts);
    if let Some(r) = &fp.records {
        b.set_footprint_records(id, r.clone());
    }
    if let Some(cm) = b.component_mut(id) {
        cm.library = d.footprint_library.clone();
        cm.source = Some(tr_model::SourceLink {
            unique_id: d.uid_path.clone(),
            hierarchical_path: String::new(),
            footprint_library: d.footprint_library.clone(),
            component_library: String::new(),
            lib_reference: d.lib_reference.clone(),
            description: d.description.clone(),
        });
    }
    if fp.own_texts {
        set_own_texts(b, id, &d.designator, &d.comment);
        b.translate(id, at);
        return id;
    }
    let bb = fp.bbox();
    let layer = tr_model::Layer::Overlay(tr_model::Side::Top);
    for (role, text, hidden, dy) in [
        (
            tr_model::TextRole::Designator,
            d.designator.as_str(),
            false,
            pl.text_height / 2,
        ),
        (
            tr_model::TextRole::Comment,
            d.comment.as_str(),
            true,
            pl.text_height * 2,
        ),
    ] {
        // on the file's length grid: the box of a footprint ends half a line width beside its outermost track,
        // which is between two file units for most widths – a board file cannot hold such a string position
        // (Q-148: 553 of 708 library footprints of the local corpus could not be saved after their transfer)
        let t = b.add_text(
            layer,
            Point::new(file_unit(bb.min.x), file_unit(bb.max.y + dy)),
            pl.text_height,
            if text.is_empty() { " " } else { text },
        );
        if let Some(x) = b.text_mut(t) {
            x.stroke_width = pl.text_width;
            x.component = Some(id);
            x.role = role;
            x.hidden = hidden;
        }
    }
    b.translate(id, at);
    id
}

/// The designator and comment strings a footprint brought itself ([`Footprint::own_texts`]) := the component's.
fn set_own_texts(b: &mut tr_model::BoardBuilder, id: ComponentId, designator: &str, comment: &str) {
    let texts: Vec<(tr_model::TextId, tr_model::TextRole)> = b
        .board()
        .texts()
        .iter()
        .filter(|t| t.component == Some(id))
        .map(|t| (t.id, t.role))
        .collect();
    for (t, role) in texts {
        let new = match role {
            tr_model::TextRole::Designator => designator,
            tr_model::TextRole::Comment => comment,
            _ => continue,
        };
        if let Some(x) = b.text_mut(t) {
            x.text = new.to_string();
        }
    }
}

/// Replace the footprint of board component `c` by `fp`: same place, turn, side, designator and comment strings (the
/// old strings move to the new component); pads take the nets of the old pads of the same name.
fn swap_footprint(
    b: &mut tr_model::BoardBuilder,
    c: ComponentId,
    fp: &Footprint,
    name: &str,
    library: &str,
) -> Option<ComponentId> {
    let old = b.board().component(c)?.clone();
    let nets: HashMap<String, Option<NetId>> = b
        .board()
        .pads_of(c)
        .map(|p| (p.name.clone(), p.net))
        .collect();
    let mut comp = fp.component.clone();
    comp.designator = old.designator.clone();
    comp.comment = old.comment.clone();
    comp.footprint = name.to_string();
    comp.library = library.to_string();
    comp.kind = old.kind;
    comp.locked = old.locked;
    comp.parameters = old.parameters.clone();
    comp.user_parameters = old.user_parameters.clone();
    comp.position = Point::ORIGIN;
    comp.rotation = 0.0;
    comp.side = tr_model::Side::Top;
    comp.source = None;
    let id = b.add_component_copy(&comp, &fp.parts);
    if let Some(r) = &fp.records {
        b.set_footprint_records(id, r.clone());
    }
    if let Some(cm) = b.component_mut(id) {
        cm.source = old.source.clone();
        if let Some(s) = &mut cm.source {
            s.footprint_library = library.to_string();
        }
    }
    b.translate(id, old.position);
    if old.side == tr_model::Side::Bottom {
        b.flip_component(id, old.position.x);
    }
    let rot = b.board().component(id).map(|x| x.rotation).unwrap_or(0.0);
    let turn = (old.rotation - rot).rem_euclid(360.0);
    if turn != 0.0 {
        b.rotate_component(id, old.position, turn);
    }
    let pads: Vec<(tr_model::PadId, String)> = b
        .board()
        .pads_of(id)
        .map(|p| (p.id, p.name.clone()))
        .collect();
    for (pid, pname) in pads {
        if let Some(n) = nets.get(&pname).copied().flatten() {
            if let Some(p) = b.pad_mut(pid) {
                p.net = Some(n);
            }
        }
    }
    if fp.own_texts {
        // the new footprint's own strings say what the old ones said; the old ones go with the old footprint
        set_own_texts(b, id, &old.designator, &old.comment);
        b.remove(c);
        return Some(id);
    }
    // the placed strings move over
    let keep: Vec<tr_model::TextId> = b
        .board()
        .texts()
        .iter()
        .filter(|t| {
            t.component == Some(c) && t.role != tr_model::TextRole::Free && !t.text.starts_with('.')
        })
        .map(|t| t.id)
        .collect();
    for t in keep {
        if let Some(x) = b.text_mut(t) {
            x.component = Some(id);
        }
    }
    b.remove(c);
    Some(id)
}

/// Run the active rows in order on `b`. `gate(row)` says whether a row may run (Validate: every active row;
/// Execute: active rows whose check passed); the result of every row that ran is returned by id.
fn run(
    list: &ChangeList,
    design: &Netlist,
    b: &mut tr_model::BoardBuilder,
    lib: &dyn FootprintSource,
    pl: &Placement,
    gate: &dyn Fn(&Change) -> bool,
) -> BTreeMap<u32, Result<(), String>> {
    let before = b.board().clone();
    let mut out: BTreeMap<u32, Result<(), String>> = BTreeMap::new();
    let mut remap: HashMap<ComponentId, ComponentId> = HashMap::new();
    let mut added: HashMap<String, ComponentId> = HashMap::new();
    let mut cursor = Cursor::new(b.board(), pl);
    // added components in placement order: sheet (project order), then designator
    let sheet_rank = |doc: &str| {
        pl.sheet_order
            .iter()
            .position(|s| s.eq_ignore_ascii_case(doc))
            .unwrap_or(usize::MAX)
    };
    let mut order: Vec<&Change> = list.changes.iter().collect();
    order.sort_by(|x, y| {
        let key = |c: &Change| match &c.kind {
            ChangeKind::AddComponent { component, .. } => {
                let d = &design.components[*component];
                (sheet_rank(&d.doc), d.doc.clone())
            }
            _ => (0, String::new()),
        };
        x.kind
            .group()
            .cmp(&y.kind.group())
            .then_with(|| key(x).cmp(&key(y)))
            .then(x.id.cmp(&y.id))
    });
    // a board knows a net by its name only: pins of several sheet nets of one name would be joined there. No pin goes to
    // such a net, and a pin that should go there keeps the net it has; so does one for a name the board does not get.
    let several: HashMap<&str, String> = crate::same_name::nets_of_one_name(&design.nets)
        .into_iter()
        .map(|(name, nets)| (name, crate::same_name::text(name, &nets)))
        .collect();
    let kept: HashMap<(&Pin, Option<ComponentId>), &String> = list
        .changes
        .iter()
        .filter_map(|c| match &c.kind {
            ChangeKind::AddPinToNet { pin, net, board } => {
                let why = several.get(net.as_str());
                Some(((pin, *board), why.or_else(|| list.left_out.get(net))?))
            }
            _ => None,
        })
        .collect();
    // component classes list designators: they follow the renamed components, all at once (R1 <-> R2 may swap)
    let mut des_renames: Vec<(String, String)> = Vec::new();
    let mut renames_applied = false;
    let savable = |c: &Change| {
        lib.can_save(&c.kind).is_ok()
            && crate::net_renames::without_net(&c.kind, &list.left_out).is_none()
    };
    // nets get their names all at once: one may take the name another gives up, or two exchange them
    let refused = crate::net_renames::apply(
        b,
        (list.changes.iter()).filter(|c| list.active(c.id) && gate(c) && savable(c)),
    );
    let mut pairs: Option<HashMap<u32, String>> = None;
    for c in order {
        if !renames_applied && c.kind.group() > Group::ChangeDesignators {
            apply_class_renames(b, &des_renames);
            renames_applied = true;
        }
        if pairs.is_none() && c.kind.group() >= Group::AddDiffPairs {
            // so do the pairs with their nets
            let ready = |c: &&Change| {
                let done = |d: &u32| matches!(out.get(d), Some(Ok(())));
                list.active(c.id) && gate(c) && c.depends_on.iter().all(done) && savable(c)
            };
            pairs = Some(crate::pair_changes::apply(
                b,
                list.changes.iter().filter(ready),
            ));
        }
        if !list.active(c.id) || !gate(c) {
            continue;
        }
        if let Some(d) = c
            .depends_on
            .iter()
            .find(|d| !matches!(out.get(d), Some(Ok(()))))
        {
            out.insert(c.id, Err(format!("needs change #{d}")));
            continue;
        }
        let r: Result<(), String> = (|| {
            lib.can_save(&c.kind)
                .map_err(|e| format!("cannot be saved in this version: {e}"))?;
            let pin = match &c.kind {
                ChangeKind::AddPinToNet { pin, board, .. } => Some((pin, *board)),
                ChangeKind::RemovePinFromNet { pin, board, .. } => Some((pin, Some(*board))),
                _ => None,
            };
            if let Some(why) = pin.and_then(|p| kept.get(&p)) {
                return Err((*why).clone());
            }
            if let Some(why) = crate::net_renames::without_net(&c.kind, &list.left_out) {
                return Err(why);
            }
            match &c.kind {
                ChangeKind::AddComponent { component, .. } => {
                    let d = design
                        .components
                        .get(*component)
                        .ok_or("design component missing")?;
                    if d.footprint.is_empty() {
                        return Err(format!("{} has no footprint model", d.designator));
                    }
                    let fp = lib.find_for(
                        &d.footprint,
                        &d.footprint_library,
                        &d.designator,
                        &d.comment,
                    )?;
                    let at = cursor.next(fp.bbox(), &d.doc, pl);
                    let id = place(b, &fp, d, at, pl);
                    added.insert(d.designator.clone(), id);
                    Ok(())
                }
                ChangeKind::RemoveComponent { board, .. } => {
                    let id = now(&remap, *board);
                    let des = b
                        .board()
                        .component(id)
                        .map(|c| c.designator.clone())
                        .unwrap_or_default();
                    b.remove(id).ok_or("component is gone")?;
                    let classes: Vec<String> = b
                        .board()
                        .component_classes()
                        .iter()
                        .filter(|c| !c.auto && c.members.contains(&des))
                        .map(|c| c.name.clone())
                        .collect();
                    for name in classes {
                        b.remove_from_component_class(&name, &des);
                    }
                    Ok(())
                }
                ChangeKind::ChangeFootprint {
                    board,
                    component,
                    to,
                    ..
                } => {
                    let d = design
                        .components
                        .get(*component)
                        .ok_or("design component missing")?;
                    let (old_designator, old_comment) = b
                        .board()
                        .component(now(&remap, *board))
                        .map(|c| (c.designator.clone(), c.comment.clone()))
                        .unwrap_or_default();
                    let fp =
                        lib.find_for(to, &d.footprint_library, &old_designator, &old_comment)?;
                    let have: HashSet<&str> =
                        fp.parts.pads.iter().map(|p| p.name.as_str()).collect();
                    let missing: Vec<&str> = d
                        .pins
                        .iter()
                        .filter(|(p, n)| n.is_some() && !have.contains(p.as_str()))
                        .map(|(p, _)| p.as_str())
                        .collect();
                    if !missing.is_empty() {
                        return Err(format!(
                            "pads missing in {to}: {} ({})",
                            missing.len(),
                            missing.join(", ")
                        ));
                    }
                    let id = now(&remap, *board);
                    let n = swap_footprint(b, id, &fp, to, &d.footprint_library)
                        .ok_or("component is gone")?;
                    remap.insert(*board, n);
                    Ok(())
                }
                ChangeKind::ChangeDesignator { board, to, .. } => {
                    let id = now(&remap, *board);
                    if to.trim().is_empty() {
                        return Err("empty designator".into());
                    }
                    let sheet = list
                        .matched
                        .iter()
                        .find(|(bc, _)| bc == board)
                        .and_then(|(_, i)| design.components.get(*i))
                        .map(|d| d.source_designator.clone())
                        .unwrap_or_else(|| to.clone());
                    let old = b
                        .board()
                        .component(id)
                        .ok_or("component is gone")?
                        .designator
                        .clone();
                    set_designator(b, id, to, &sheet);
                    des_renames.push((old, to.clone()));
                    Ok(())
                }
                ChangeKind::ChangeComment { board, to, .. } => {
                    let id = now(&remap, *board);
                    b.board().component(id).ok_or("component is gone")?;
                    set_comment(b, id, to);
                    Ok(())
                }
                ChangeKind::ChangeParameters { board, set, .. } => {
                    let id = now(&remap, *board);
                    let cm = b.board().component(id).ok_or("component is gone")?;
                    if cm.user_parameters.is_none() {
                        return Err("the board keeps no parameter list for this component".into());
                    }
                    let mut names: HashSet<String> = HashSet::new();
                    for (name, _) in set {
                        if name.trim().is_empty() {
                            return Err("a parameter without a name".into());
                        }
                        if !names.insert(name.trim().to_lowercase()) {
                            return Err(format!("parameter {name} is listed twice"));
                        }
                    }
                    if let Some(cm) = b.component_mut(id) {
                        cm.user_parameters = Some(set.clone());
                    }
                    Ok(())
                }
                ChangeKind::UpdateLink {
                    board, component, ..
                } => {
                    let id = now(&remap, *board);
                    let d = design
                        .components
                        .get(*component)
                        .ok_or("design component missing")?;
                    b.board().component(id).ok_or("component is gone")?;
                    set_link(b, id, d);
                    Ok(())
                }
                ChangeKind::AddNet { name } => {
                    if name.is_empty() {
                        return Err("empty net name".into());
                    }
                    if b.board().net_by_name(name).is_some() {
                        return Err(format!("net {name} exists already"));
                    }
                    b.net(name);
                    Ok(())
                }
                ChangeKind::ChangeNetName { board, to, .. } => {
                    if to.is_empty() {
                        return Err("empty net name".into());
                    }
                    if let Some(why) = refused.get(&c.id) {
                        return Err(why.clone());
                    }
                    let n = b.net_mut(*board).ok_or("net is gone")?;
                    n.name = to.clone();
                    Ok(())
                }
                ChangeKind::RemovePinFromNet {
                    pin, board, net_id, ..
                } => {
                    let id = now(&remap, *board);
                    let pads: Vec<tr_model::PadId> = b
                        .board()
                        .pads_of(id)
                        .filter(|p| p.name == pin.1 && p.net == Some(*net_id))
                        .map(|p| p.id)
                        .collect();
                    // a footprint change earlier in the list may have dropped the pad: nothing left to remove
                    for p in pads {
                        if let Some(x) = b.pad_mut(p) {
                            x.net = None;
                        }
                    }
                    Ok(())
                }
                ChangeKind::AddPinToNet { pin, net, board } => {
                    let id = match board {
                        Some(c) => now(&remap, *c),
                        None => *added
                            .get(&pin.0)
                            .ok_or_else(|| format!("component {} is not on the board", pin.0))?,
                    };
                    let n = b
                        .board()
                        .net_by_name(net)
                        .map(|n| n.id)
                        .ok_or_else(|| format!("unknown net {net}"))?;
                    let pads: Vec<tr_model::PadId> = b
                        .board()
                        .pads_of(id)
                        .filter(|p| p.name == pin.1)
                        .map(|p| p.id)
                        .collect();
                    if pads.is_empty() {
                        let fp = b
                            .board()
                            .component(id)
                            .map(|c| c.footprint.clone())
                            .unwrap_or_default();
                        return Err(format!(
                            "unknown pin: footprint {fp} of {} has no pad {}",
                            pin.0, pin.1
                        ));
                    }
                    for p in pads {
                        if let Some(x) = b.pad_mut(p) {
                            x.net = Some(n);
                        }
                    }
                    Ok(())
                }
                ChangeKind::RemoveNet { board, .. } => {
                    if b.board().pads().iter().any(|p| p.net == Some(*board)) {
                        return Err("the net still has pins".into());
                    }
                    b.remove(*board).map(|_| ()).ok_or("net is gone".into())
                }
                ChangeKind::AddRule {
                    rule,
                    net,
                    net_class,
                    ..
                } => {
                    let r = design.rules.get(*rule).ok_or("the rule is gone")?;
                    let (mut rec, ordinal) = directive_rule_record(r, net)?;
                    match net_class {
                        Some(class) => {
                            if !b.board().net_classes().iter().any(|c| c.name == *class) {
                                return Err(format!("net class {class} is not on the board"));
                            }
                        }
                        None => {
                            if !b.board().nets().iter().any(|n| n.name == *net) {
                                return Err(format!("net {net} is not on the board"));
                            }
                        }
                    }
                    if !r.unique_id.is_empty()
                        && board_directive_uids(b.board())
                            .contains(&r.unique_id.to_ascii_uppercase())
                    {
                        return Err(format!("the board has the rule {} already", r.unique_id));
                    }
                    let name = free_rule_name(b.board(), r)?;
                    tr_model::rule_record::set_key(&mut rec, "NAME", &name);
                    add_first_rule(b, rec, ordinal);
                    Ok(())
                }
                ChangeKind::AddRoom { class } => {
                    if board_has_room(b.board(), class) {
                        return Err(format!("the board has a room for {class} already"));
                    }
                    if !b
                        .board()
                        .component_classes()
                        .iter()
                        .any(|c| c.name == *class)
                    {
                        return Err(format!("component class {class} is not on the board"));
                    }
                    let uid = free_rule_uid(b.board(), class);
                    let (rec, ordinal) = room_record(class, &uid)?;
                    add_first_rule(b, rec, ordinal);
                    Ok(())
                }
                ChangeKind::AddClass { kind, name } => {
                    if !user_class_name(name) {
                        return Err(format!("{name:?} is not a name a class can have"));
                    }
                    match kind {
                        ClassKind::Component => {
                            if !b.add_empty_component_class(name) {
                                return Err(format!("component class {name} exists already"));
                            }
                        }
                        ClassKind::Net => {
                            if b.board().net_classes().iter().any(|c| c.name == *name) {
                                return Err(format!("net class {name} exists already"));
                            }
                            b.add_net_class(name, Vec::new());
                        }
                        ClassKind::DiffPair => {
                            if !b.add_to_diff_pair_class(name, "") {
                                return Err(format!(
                                    "differential pair class {name} exists already"
                                ));
                            }
                        }
                    }
                    Ok(())
                }
                ChangeKind::AddClassMember {
                    kind,
                    class,
                    member,
                } => match kind {
                    ClassKind::Component => {
                        let cl = b
                            .board()
                            .component_classes()
                            .iter()
                            .find(|c| c.name == *class)
                            .ok_or_else(|| format!("unknown component class {class}"))?;
                        if cl.auto {
                            return Err(format!("class {class} is kept by the board itself"));
                        }
                        if !b
                            .board()
                            .components()
                            .iter()
                            .any(|c| c.designator == *member)
                        {
                            return Err(format!("component {member} is not on the board"));
                        }
                        b.add_to_component_class(class, member);
                        Ok(())
                    }
                    ClassKind::Net => {
                        let n = b
                            .board()
                            .net_by_name(member)
                            .map(|n| n.id)
                            .ok_or_else(|| format!("unknown net {member}"))?;
                        let id = b
                            .board()
                            .net_classes()
                            .iter()
                            .find(|c| c.name == *class)
                            .map(|c| c.id)
                            .ok_or_else(|| format!("unknown net class {class}"))?;
                        if let Some(c) = b.net_class_mut(id) {
                            if !c.nets.contains(&n) {
                                c.nets.push(n);
                            }
                        }
                        Ok(())
                    }
                    ClassKind::DiffPair => {
                        let cl = b
                            .board()
                            .diff_pair_classes()
                            .iter()
                            .find(|c| c.name == *class)
                            .ok_or_else(|| format!("unknown differential pair class {class}"))?;
                        if cl.auto {
                            return Err(format!("class {class} is kept by the board itself"));
                        }
                        if !b.board().diff_pairs().iter().any(|p| p.name == *member) {
                            return Err(format!("unknown differential pair {member}"));
                        }
                        b.add_to_diff_pair_class(class, member);
                        Ok(())
                    }
                },
                ChangeKind::RemoveClassMember {
                    kind,
                    class,
                    member,
                } => {
                    // a member that is gone already (its net or pair was removed) leaves nothing to do
                    match kind {
                        ClassKind::Component => {
                            b.remove_from_component_class(class, member);
                        }
                        ClassKind::Net => {
                            let n = b.board().net_by_name(member).map(|n| n.id);
                            let id = b
                                .board()
                                .net_classes()
                                .iter()
                                .find(|c| c.name == *class)
                                .map(|c| c.id);
                            if let (Some(n), Some(c)) = (n, id.and_then(|id| b.net_class_mut(id))) {
                                c.nets.retain(|x| *x != n);
                            }
                        }
                        ClassKind::DiffPair => {
                            b.remove_from_diff_pair_class(class, member);
                        }
                    }
                    Ok(())
                }
                ChangeKind::AddDiffPair {
                    name,
                    positive,
                    negative,
                } => {
                    if name.is_empty() {
                        return Err("empty pair name".into());
                    }
                    if b.board().diff_pairs().iter().any(|p| p.name == *name) {
                        return Err(format!("differential pair {name} exists already"));
                    }
                    let (p, n) = crate::pair_changes::free_nets(b.board(), positive, negative)?;
                    b.add_diff_pair(name, p, n);
                    Ok(())
                }
                ChangeKind::ChangeDiffPair { board, .. } => {
                    if let Some(why) = pairs.as_ref().and_then(|p| p.get(&c.id)) {
                        return Err(why.clone());
                    }
                    b.diff_pair_mut(*board)
                        .map(|_| ())
                        .ok_or("pair is gone".into())
                }
                ChangeKind::RemoveDiffPair { board, name } => {
                    b.remove(*board).ok_or("pair is gone")?;
                    let classes: Vec<String> = b
                        .board()
                        .diff_pair_classes()
                        .iter()
                        .filter(|c| !c.auto && c.members.contains(name))
                        .map(|c| c.name.clone())
                        .collect();
                    for c in classes {
                        b.remove_from_diff_pair_class(&c, name);
                    }
                    Ok(())
                }
            }
        })();
        out.insert(c.id, r);
    }
    if !renames_applied {
        apply_class_renames(b, &des_renames);
    }
    // designators must be unique on the board as it ends up
    let mut by_des: BTreeMap<&str, Vec<ComponentId>> = BTreeMap::new();
    for c in b.board().components().iter() {
        if !c.designator.is_empty() {
            by_des.entry(c.designator.as_str()).or_default().push(c.id);
        }
    }
    let dup: HashSet<String> = by_des
        .iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(d, _)| d.to_string())
        .collect();
    if !dup.is_empty() {
        for c in &list.changes {
            let d = match &c.kind {
                ChangeKind::AddComponent { designator, .. } => designator,
                ChangeKind::ChangeDesignator { to, .. } => to,
                _ => continue,
            };
            if dup.contains(d) && matches!(out.get(&c.id), Some(Ok(()))) {
                out.insert(
                    c.id,
                    Err(format!("designator {d} would be on the board twice")),
                );
            }
        }
    }
    via_nets_follow_pads(&before, b);
    out
}

/// Component classes follow renamed components – every rename at once, so two components may swap designators.
fn apply_class_renames(b: &mut tr_model::BoardBuilder, renames: &[(String, String)]) {
    for (i, (from, _)) in renames.iter().enumerate() {
        b.rename_component_class_member(from, &format!("\u{1}{i}"));
    }
    for (i, (_, to)) in renames.iter().enumerate() {
        b.rename_component_class_member(&format!("\u{1}{i}"), to);
    }
}

/// A via of a footprint that sits on a pad of its component is copper of that pad's net (QUEUE Q-096 phase 5: a
/// library footprint's via comes without a net – it has no pin to take one from). After the rows ran, every
/// component via whose centre is inside the bounding box of a pad of the same component follows that pad: a via
/// that had the pad's net of `before` (or no net, on a pad `before` did not have) gets the pad's net of now. A via
/// with another net than its pad had is left alone – somebody gave it that net.
fn via_nets_follow_pads(before: &Board, b: &mut tr_model::BoardBuilder) {
    let now = b.board().clone();
    for v in now.vias().iter() {
        let Some(c) = v.component else { continue };
        let Some(p) = now.pads_of(c).find(|p| p.bbox().contains(v.position)) else {
            continue;
        };
        let followed = match before.pad(p.id) {
            Some(o) => v.net == o.net,
            None => v.net.is_none(),
        };
        if followed && v.net != p.net {
            if let Some(x) = b.via_mut(v.id) {
                x.net = p.net;
            }
        }
    }
}

/// Validate Changes: check every row that would be executed against the board as it will be after the rows before
/// it (so a pin of a component the same list adds is known). The board is not changed. Rows that will not be
/// executed (disabled, or needing a disabled row) get no result.
pub fn validate(
    list: &mut ChangeList,
    design: &Netlist,
    board: &Board,
    lib: &dyn FootprintSource,
    pl: &Placement,
) {
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    let res = run(list, design, &mut b, lib, pl, &|_| true);
    for c in &mut list.changes {
        c.check = res.get(&c.id).cloned();
    }
}

/// Execute Changes on `b`: validates first, then runs the rows whose check passed and whose needed rows succeeded.
/// Every row that ran gets its `done` result. Returns the number of rows done.
pub fn execute(
    list: &mut ChangeList,
    design: &Netlist,
    b: &mut tr_model::BoardBuilder,
    lib: &dyn FootprintSource,
    pl: &Placement,
) -> usize {
    let snapshot = b.board().clone();
    validate(list, design, &snapshot, lib, pl);
    let ok: HashSet<u32> = list
        .changes
        .iter()
        .filter(|c| matches!(c.check, Some(Ok(()))))
        .map(|c| c.id)
        .collect();
    let res = run(list, design, b, lib, pl, &|c| ok.contains(&c.id));
    let mut n = 0;
    for c in &mut list.changes {
        c.done = res.get(&c.id).cloned();
        if matches!(c.done, Some(Ok(()))) {
            n += 1;
        }
    }
    n
}

/// Rows that a fresh comparison after Execute proposes AGAIN although they were done – a change that does not hold
/// (the "never converges" guard): (row text, reason).
pub fn not_holding(done: &ChangeList, again: &ChangeList) -> Vec<String> {
    let executed: HashSet<(Group, String)> = done
        .changes
        .iter()
        .filter(|c| matches!(c.done, Some(Ok(()))))
        .map(|c| (c.kind.group(), c.kind.object()))
        .collect();
    again
        .changes
        .iter()
        .filter(|c| executed.contains(&(c.kind.group(), c.kind.object())))
        .map(|c| format!("{} {}", c.kind.group().title(), c.kind.object()))
        .collect()
}
